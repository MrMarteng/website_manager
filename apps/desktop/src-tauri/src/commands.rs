//! Commands the window may call. Tauri hands over arguments by value.
#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use wm_core::credentials::{self, CREDENTIALS_FILE};
use wm_core::meta;
use wm_core::projects::{ProjectSettings, ProjectStore};

use crate::deployment::{self, UploadRequest, UploadResult};
use crate::error::CommandError;
use crate::files::{self, FileEntry};
use crate::overview::{self, Overview};
use crate::update;
use crate::{
    AppState, BUILD_LINE_EVENT, BUILD_PROGRESS_EVENT, UPLOAD_LINE_EVENT, UPLOAD_PROGRESS_EVENT,
    keychain, preview, site,
};

/// File extension of exported credentials.
const CREDENTIALS_EXPORT_EXTENSION: &str = "wmzugang";

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

fn store(app: &AppHandle) -> Result<ProjectStore, String> {
    let dir = data_dir(app)?.join("projects");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(ProjectStore::new(dir))
}

fn trust_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("trust.json"))
}

/// Folder of the current version of a project.
fn current_folder(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let store = store(app)?;
    let record = store.load(name).map_err(|e| e.to_string())?;
    Ok(store.version_dir(name, &record.current))
}

fn overview_of(app: &AppHandle, name: &str) -> Result<Overview, String> {
    overview::build(&store(app)?, &trust_file(app)?, name)
}

/// Records in `project.json` whether credentials are in the keychain.
fn mark_credentials(app: &AppHandle, name: &str, stored: bool) -> Result<(), String> {
    let store = store(app)?;
    let mut record = store.load(name).map_err(|e| e.to_string())?;
    if record.credentials_stored != stored {
        record.credentials_stored = stored;
        store.save(&record).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Records the last successful upload in `project.json` (shown as "online" in the overview).
fn remember_upload(
    app: &AppHandle,
    name: &str,
    target: &str,
    destination: &str,
) -> Result<(), String> {
    let store = store(app)?;
    let mut record = store.load(name).map_err(|e| e.to_string())?;
    let manifest = store
        .manifest(name, &record.current)
        .map_err(|e| e.to_string())?;
    record.last_upload = Some(wm_core::projects::LastUpload {
        version: manifest.version,
        created: manifest.created,
        uploaded_at: wm_core::time::now_rfc3339(),
        target: target.to_owned(),
        destination: destination.to_owned(),
    });
    store.save(&record).map_err(|e| e.to_string())
}

/// Running preview and development server, sent to the window after every change.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub preview: Option<String>,
    pub dev: Option<String>,
}

fn current_status(state: &AppState) -> ServerStatus {
    let preview = state.preview.lock().ok().and_then(|mut slot| {
        let running = slot.as_mut()?;
        running.is_running().then(|| running.url.clone())
    });
    let dev = state.dev.lock().ok().and_then(|mut slot| {
        let running = slot.as_mut()?;
        running.is_running().then(|| running.url.clone())
    });
    ServerStatus { preview, dev }
}

fn emit_status(app: &AppHandle, state: &AppState) {
    let _ = app.emit(crate::STATUS_EVENT, current_status(state));
}

/// Preview and development server state (also sent as event `server-status`).
#[tauri::command]
pub fn server_status(state: State<'_, AppState>) -> ServerStatus {
    current_status(&state)
}

fn decrypt_error(error: wm_core::CoreError) -> String {
    match error {
        wm_core::CoreError::WrongPassword => "code:wrong-password".to_owned(),
        other => other.to_string(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectListItem {
    pub name: String,
    pub version: String,
}

/// Projects opened before, for the start screen.
#[tauri::command]
pub fn list_projects(app: AppHandle) -> Result<Vec<ProjectListItem>, CommandError> {
    let store = store(&app)?;
    Ok(store
        .list()
        .into_iter()
        .filter_map(|name| {
            let record = store.load(&name).ok()?;
            let manifest = store.manifest(&name, &record.current).ok()?;
            Some(ProjectListItem {
                name,
                version: manifest.version,
            })
        })
        .collect())
}

/// Result of opening a package.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    pub overview: Overview,
    pub first_use: bool,
    pub previous_version: Option<String>,
    /// Files of the previous version the customer had changed; the previous version is kept.
    pub locally_changed: Vec<String>,
    /// Metadata fields that differ from the customer's changes in the previous version; the
    /// window asks which value applies.
    pub meta_differences: Vec<meta::Difference>,
}

fn open_path(app: &AppHandle, state: &AppState, path: &Path) -> Result<OpenResult, String> {
    state.log(format!("open package {}", path.display()));
    let store = store(app)?;
    let imported = match store.import(path, &trust_file(app)?) {
        Ok(imported) => imported,
        Err(error) => {
            state.log(format!("package rejected: {error}"));
            return Err(error.to_string());
        }
    };
    for outdated in &imported.outdated {
        if let Err(error) = trash::delete(outdated) {
            state.log(format!(
                "old version not moved to trash ({}): {error}",
                outdated.display()
            ));
        }
    }
    let name = imported.package.manifest.name.clone();
    state.log(format!(
        "package ok: {name} {} ({:?})",
        imported.package.manifest.version, imported.decision
    ));
    // The customer had edited the metadata of the previous version: compare with the new one.
    let meta_differences = match &imported.previous {
        Some(previous)
            if imported
                .locally_changed
                .iter()
                .any(|file| file == meta::META_FILE) =>
        {
            meta::differences(&store.version_dir(&name, previous), &imported.folder).unwrap_or_else(
                |error| {
                    state.log(format!("metadata not compared: {error}"));
                    Vec::new()
                },
            )
        }
        _ => Vec::new(),
    };
    Ok(OpenResult {
        overview: overview_of(app, &name)?,
        first_use: imported.decision == wm_core::trust::TrustDecision::FirstUse,
        previous_version: imported.previous,
        locally_changed: imported.locally_changed,
        meta_differences,
    })
}

/// Shows the file dialog and opens the chosen package.
#[tauri::command]
pub async fn pick_package(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<OpenResult>, CommandError> {
    let Some(choice) = app
        .dialog()
        .file()
        .add_filter("Website-Paket", &["tsweb"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = choice.into_path().map_err(|e| e.to_string())?;
    open_path(&app, &state, &path)
        .map(Some)
        .map_err(CommandError::from)
}

/// Opens the next package handed over by double-click or drag and drop.
#[tauri::command]
pub async fn take_pending_open(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<OpenResult>, CommandError> {
    let next = state
        .pending_open
        .lock()
        .ok()
        .and_then(|mut pending| (!pending.is_empty()).then(|| pending.remove(0)));
    match next {
        Some(path) => open_path(&app, &state, &path)
            .map(Some)
            .map_err(CommandError::from),
        None => Ok(None),
    }
}

/// Opens a package by path.
#[tauri::command]
pub async fn open_package(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<OpenResult, CommandError> {
    open_path(&app, &state, &PathBuf::from(path)).map_err(CommandError::from)
}

#[tauri::command]
pub fn project_overview(app: AppHandle, name: String) -> Result<Overview, CommandError> {
    overview_of(&app, &name).map_err(CommandError::from)
}

/// Decrypts the credentials shipped in the current version and stores them in the keychain.
#[tauri::command]
pub async fn import_package_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    password: String,
) -> Result<Overview, CommandError> {
    let file = current_folder(&app, &name)?.join(CREDENTIALS_FILE);
    let content = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let decrypted = credentials::decrypt(&content, &password).map_err(decrypt_error)?;
    keychain::store(&name, &decrypted)?;
    mark_credentials(&app, &name, true)?;
    state.log(format!("credentials for {name} stored in the keychain"));
    overview_of(&app, &name).map_err(CommandError::from)
}

#[tauri::command]
pub fn forget_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<Overview, CommandError> {
    keychain::delete(&name)?;
    mark_credentials(&app, &name, false)?;
    state.log(format!("credentials for {name} removed from the keychain"));
    overview_of(&app, &name).map_err(CommandError::from)
}

/// Saves the stored credentials, encrypted with a new password, to a file for another computer.
#[tauri::command]
pub async fn export_credentials(
    app: AppHandle,
    name: String,
    password: String,
) -> Result<bool, CommandError> {
    let stored = keychain::load(&name)?.ok_or("code:no-credentials")?;
    let content = credentials::encrypt(&stored, &password).map_err(|e| e.to_string())?;
    let Some(choice) = app
        .dialog()
        .file()
        .set_file_name(format!("{name}.{CREDENTIALS_EXPORT_EXTENSION}"))
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = choice.into_path().map_err(|e| e.to_string())?;
    std::fs::write(path, content).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Reads an exported credentials file and stores its content in the keychain.
#[tauri::command]
pub async fn import_credentials_file(
    app: AppHandle,
    name: String,
    password: String,
) -> Result<Option<Overview>, CommandError> {
    let Some(choice) = app
        .dialog()
        .file()
        .add_filter("Zugangsdaten", &[CREDENTIALS_EXPORT_EXTENSION])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = choice.into_path().map_err(|e| e.to_string())?;
    let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let decrypted = credentials::decrypt(&content, &password).map_err(decrypt_error)?;
    keychain::store(&name, &decrypted)?;
    mark_credentials(&app, &name, true)?;
    overview_of(&app, &name)
        .map(Some)
        .map_err(CommandError::from)
}

/// Saves the customer's settings after checking that they produce a valid configuration.
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    settings: ProjectSettings,
) -> Result<Overview, CommandError> {
    let store = store(&app)?;
    let mut record = store.load(&name).map_err(|e| e.to_string())?;
    let folder = store.version_dir(&name, &record.current);
    if folder.join("deploy.conf").is_file() {
        deployment::effective_config(&folder, &settings)?;
    }
    record.settings = settings;
    store.save(&record).map_err(|e| e.to_string())?;
    state.log(format!("settings of {name} saved"));
    overview_of(&app, &name).map_err(CommandError::from)
}

/// Starts the preview of the current version and opens it in the default browser.
#[tauri::command]
pub async fn start_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<String, CommandError> {
    let folder = current_folder(&app, &name)?;
    stop_current(&state);
    let running = preview::start(&folder, &state.log)?;
    let url = running.url.clone();
    state.log(format!("preview running at {url}"));
    if let Ok(mut slot) = state.preview.lock() {
        *slot = Some(running);
    }
    emit_status(&app, &state);
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(url)
}

#[tauri::command]
pub fn stop_preview(app: AppHandle, state: State<'_, AppState>) {
    stop_current(&state);
    emit_status(&app, &state);
}

/// URL of the running preview, if any.
#[tauri::command]
pub fn preview_status(state: State<'_, AppState>) -> Option<String> {
    let mut slot = state.preview.lock().ok()?;
    let running = slot.as_mut()?;
    if running.is_running() {
        Some(running.url.clone())
    } else {
        if let Some(stopped) = slot.take() {
            stopped.stop();
        }
        None
    }
}

/// Uploads the current version (or simulates it); output lines and progress arrive as events.
#[tauri::command]
pub async fn upload(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    request: UploadRequest,
) -> Result<UploadResult, CommandError> {
    let store = store(&app)?;
    let record = store.load(&name).map_err(|e| e.to_string())?;
    let folder = store.version_dir(&name, &record.current);
    state.log(format!(
        "upload {name} {} (dry run: {})",
        record.current, request.dry_run
    ));
    let used_password = match &request.target {
        deployment::UploadTarget::Server { password } => {
            password.as_deref().is_some_and(|p| !p.is_empty())
        }
        deployment::UploadTarget::LocalFolder { .. } => true,
    };
    let dry_run = request.dry_run;
    let (target, destination) = match &request.target {
        deployment::UploadTarget::Server { .. } => (
            "server",
            deployment::effective_config(&folder, &record.settings)
                .map(|(config, _)| config.server.host)
                .unwrap_or_default(),
        ),
        deployment::UploadTarget::LocalFolder { folder } => ("folder", folder.clone()),
    };
    let project_name = name.clone();
    let log = std::sync::Arc::clone(&state.log);
    let emitter = app.clone();
    state.cancel_upload.store(false, Ordering::Relaxed);
    let cancel = Arc::clone(&state.cancel_upload);
    let result = tauri::async_runtime::spawn_blocking(move || {
        deployment::run(
            &folder,
            &name,
            &record.settings,
            request,
            &mut |line| {
                crate::push_log(&log, line);
                let _ = emitter.emit(UPLOAD_LINE_EVENT, line);
            },
            &mut |progress| {
                let _ = emitter.emit(UPLOAD_PROGRESS_EVENT, progress);
            },
            &cancel,
        )
    })
    .await
    .map_err(|e| e.to_string())?;
    match &result {
        Ok(_) => {
            // Projects from before the marker existed: the upload just used stored credentials.
            if !used_password {
                mark_credentials(&app, &project_name, true)?;
            }
            if !dry_run {
                remember_upload(&app, &project_name, target, &destination)?;
            }
        }
        Err(error) => state.log(format!("upload failed: {error}")),
    }
    result.map_err(CommandError::from)
}

/// Makes an earlier version the current one; the window then uploads it.
#[tauri::command]
pub fn restore_version(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<Overview, CommandError> {
    store(&app)?
        .set_current(&name, &id)
        .map_err(|e| e.to_string())?;
    state.log(format!("{name}: version {id} is current again"));
    overview_of(&app, &name).map_err(CommandError::from)
}

/// Moves an earlier version to the trash.
#[tauri::command]
pub fn remove_version(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    id: String,
) -> Result<Overview, CommandError> {
    let folder = store(&app)?
        .remove_version(&name, &id)
        .map_err(|e| e.to_string())?;
    trash::delete(&folder).map_err(|e| e.to_string())?;
    state.log(format!("{name}: version {id} moved to the trash"));
    overview_of(&app, &name).map_err(CommandError::from)
}

#[tauri::command]
pub fn list_files(app: AppHandle, name: String) -> Result<Vec<FileEntry>, CommandError> {
    Ok(files::list(&current_folder(&app, &name)?))
}

/// Opens a file of the current version in the program the system uses for it.
#[tauri::command]
pub fn open_file(app: AppHandle, name: String, path: String) -> Result<(), CommandError> {
    let file = files::resolve(&current_folder(&app, &name)?, &path)?;
    app.opener()
        .open_path(file.to_string_lossy(), None::<&str>)
        .map_err(|e| CommandError::from(e.to_string()))
}

/// Shows the folder of the current version in the file manager.
#[tauri::command]
pub fn reveal_project(app: AppHandle, name: String) -> Result<(), CommandError> {
    let folder = current_folder(&app, &name)?;
    app.opener()
        .reveal_item_in_dir(folder.join("dist"))
        .map_err(|e| CommandError::from(e.to_string()))
}

/// Opens the first compliance report of the current version.
#[tauri::command]
pub fn open_compliance(app: AppHandle, name: String) -> Result<(), CommandError> {
    let folder = current_folder(&app, &name)?;
    let report = files::list(&folder)
        .into_iter()
        .find(|entry| entry.path.starts_with("compliance/"))
        .ok_or("no compliance report")?;
    open_file(app, name, report.path)
}

/// Opens the public website (domain from the settings) in the browser.
#[tauri::command]
pub fn open_website(app: AppHandle, name: String) -> Result<(), CommandError> {
    let record = store(&app)?.load(&name).map_err(|e| e.to_string())?;
    let domain = record.settings.domain.ok_or("no domain set")?;
    let url = if domain.starts_with("https://") || domain.starts_with("http://") {
        domain
    } else {
        format!("https://{domain}")
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CommandError::from(e.to_string()))
}

fn meta_error(error: meta::MetaError) -> CommandError {
    CommandError::from(match error {
        meta::MetaError::TooLong { field, max } => format!("code:meta-too-long {field} {max}"),
        meta::MetaError::ImageMissing(image) => format!("code:meta-image-missing {image}"),
        meta::MetaError::Invalid(detail) => format!("code:meta-invalid {detail}"),
        meta::MetaError::UnknownPage(page) => format!("code:meta-invalid unknown page {page}"),
        meta::MetaError::Io(error) => error.to_string(),
    })
}

/// Metadata of the current version (`None` if the website has none).
#[tauri::command]
pub fn read_meta(app: AppHandle, name: String) -> Result<Option<meta::SiteMeta>, CommandError> {
    let store = store(&app)?;
    let record = store.load(&name).map_err(|e| e.to_string())?;
    meta::read(&store.version_dir(&name, &record.current)).map_err(meta_error)
}

/// Changes metadata fields of the current version (one field each); effective after a rebuild.
#[tauri::command]
pub fn set_meta(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    changes: Vec<meta::Change>,
) -> Result<Option<meta::SiteMeta>, CommandError> {
    let store = store(&app)?;
    let record = store.load(&name).map_err(|e| e.to_string())?;
    let folder = store.version_dir(&name, &record.current);
    meta::apply(&folder, &changes).map_err(meta_error)?;
    for change in &changes {
        state.log(format!(
            "metadata changed: {} {:?}",
            change.page.as_deref().unwrap_or("site"),
            change.field
        ));
    }
    meta::read(&folder).map_err(meta_error)
}

/// Version of the running app.
#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Looks for a newer release on GitHub; `None` if this version is current.
#[tauri::command]
pub async fn check_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<update::UpdateInfo>, CommandError> {
    let current = app.package_info().version.to_string();
    let result = tauri::async_runtime::spawn_blocking(move || update::check(&current))
        .await
        .map_err(|e| e.to_string())?;
    match &result {
        Ok(Some(found)) => state.log(format!("update available: {}", found.version)),
        Ok(None) => state.log("no update available"),
        Err(error) => state.log(format!("update check failed: {error}")),
    }
    result.map_err(CommandError::from)
}

/// Progress of an update download.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownload {
    downloaded: u64,
    total: Option<u64>,
}

/// Downloads, verifies and installs the newest release, then restarts the app. Only where
/// [`update::can_install_here`]; the signature is checked against the key in `tauri.conf.json`.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    use tauri_plugin_updater::UpdaterExt;
    if !update::can_install_here() {
        return Err(CommandError::from("code:update-manual"));
    }
    let failed = |error: tauri_plugin_updater::Error| format!("code:update-failed {error}");
    let found = app
        .updater()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?
        .ok_or("code:update-failed no update found")?;
    state.log(format!("installing update {}", found.version));
    let emitter = app.clone();
    let mut downloaded = 0_u64;
    found
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = emitter.emit(
                    crate::UPDATE_PROGRESS_EVENT,
                    UpdateDownload { downloaded, total },
                );
            },
            || {},
        )
        .await
        .map_err(failed)?;
    state.log("update installed, restarting");
    shutdown(&app);
    app.restart()
}

/// Opens the release page of `version` for downloading by hand.
#[tauri::command]
pub fn open_release_page(app: AppHandle, version: String) -> Result<(), CommandError> {
    let page = update::release_page(&version).ok_or("invalid version")?;
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| CommandError::from(e.to_string()))
}

/// Cancels the running rebuild or development mode start (`build`) or upload (`upload`).
/// The cancelled command then fails with `code:cancelled`.
#[tauri::command]
pub fn cancel_task(state: State<'_, AppState>, task: String) -> Result<(), CommandError> {
    let flag = match task.as_str() {
        "build" => &state.cancel_build,
        "upload" => &state.cancel_upload,
        _ => return Err(CommandError::from(format!("unknown task {task}"))),
    };
    flag.store(true, Ordering::Relaxed);
    state.log(format!("{task} cancelled by the user"));
    Ok(())
}

/// The expert log.
#[tauri::command]
pub fn read_log(state: State<'_, AppState>) -> Vec<String> {
    state
        .log
        .lock()
        .map(|lines| lines.clone())
        .unwrap_or_default()
}

/// Saves the log to a file chosen by the user (for support requests).
#[tauri::command]
pub async fn export_log(app: AppHandle, state: State<'_, AppState>) -> Result<bool, CommandError> {
    let Some(choice) = app
        .dialog()
        .file()
        .set_file_name("website-manager-log.txt")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = choice.into_path().map_err(|e| e.to_string())?;
    let text = state
        .log
        .lock()
        .map(|lines| lines.join("\n"))
        .unwrap_or_default();
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Managed Node.js for the current version (downloaded on first use).
fn node_for(
    app: &AppHandle,
    name: &str,
    progress: &mut dyn FnMut(site::BuildProgress),
    cancel: &AtomicBool,
) -> Result<
    (
        PathBuf,
        wm_core::manifest::Manifest,
        wm_core::runtime::node::NodeRuntime,
    ),
    String,
> {
    let store = store(app)?;
    let record = store.load(name).map_err(|e| e.to_string())?;
    let manifest = store
        .manifest(name, &record.current)
        .map_err(|e| e.to_string())?;
    let version = manifest
        .node_version
        .clone()
        .unwrap_or_else(|| site::DEFAULT_NODE_VERSION.to_owned());
    let runtime = wm_core::runtime::node::ensure_with_progress(
        &version,
        &node_cache(app)?,
        &mut |stage| progress(stage.into()),
        cancel,
    )
    .map_err(|e| match e {
        wm_core::CoreError::Cancelled => site::CANCELLED.to_owned(),
        other => other.to_string(),
    })?;
    Ok((store.version_dir(name, &record.current), manifest, runtime))
}

fn node_cache(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("node"))
}

/// Removes Node.js versions no project needs any more.
fn prune_node_cache(app: &AppHandle, state: &AppState) {
    let Ok(store) = store(app) else { return };
    let keep: Vec<String> = store
        .list()
        .iter()
        .filter_map(|name| {
            let record = store.load(name).ok()?;
            let manifest = store.manifest(name, &record.current).ok()?;
            Some(
                manifest
                    .node_version
                    .unwrap_or_else(|| site::DEFAULT_NODE_VERSION.to_owned()),
            )
        })
        .collect();
    if let Ok(cache) = node_cache(app) {
        match wm_core::runtime::node::prune(&cache, &keep) {
            Ok(removed) => {
                for folder in removed {
                    state.log(format!("unused Node.js removed: {}", folder.display()));
                }
            }
            Err(error) => state.log(format!("Node.js cache not cleaned: {error}")),
        }
    }
}

/// Rebuilds the current version from its sources; output lines arrive as events.
#[tauri::command]
pub async fn build_site(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<Overview, CommandError> {
    state.log(format!("build {name}"));
    let log = std::sync::Arc::clone(&state.log);
    let emitter = app.clone();
    let worker_app = app.clone();
    let project = name.clone();
    state.cancel_build.store(false, Ordering::Relaxed);
    let cancel = Arc::clone(&state.cancel_build);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut emit = |line: &str| {
            crate::push_log(&log, line);
            let _ = emitter.emit(BUILD_LINE_EVENT, line);
        };
        let mut progress = |progress: site::BuildProgress| {
            let _ = emitter.emit(BUILD_PROGRESS_EVENT, progress);
        };
        emit("preparing Node.js …");
        let (folder, manifest, runtime) = node_for(&worker_app, &project, &mut progress, &cancel)?;
        let output = manifest.build_output.as_deref().unwrap_or("dist");
        site::build(&folder, output, &runtime, &mut emit, &mut progress, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Err(error) = &result {
        state.log(format!("build failed: {error}"));
    }
    result?;
    prune_node_cache(&app, &state);
    overview_of(&app, &name).map_err(CommandError::from)
}

/// Starts the development server of the current version and opens it in the browser.
#[tauri::command]
pub async fn start_dev(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<String, CommandError> {
    stop_dev_server(&state);
    let log = std::sync::Arc::clone(&state.log);
    let emitter = app.clone();
    let worker_app = app.clone();
    let project = name.clone();
    state.cancel_build.store(false, Ordering::Relaxed);
    let cancel = Arc::clone(&state.cancel_build);
    let server = tauri::async_runtime::spawn_blocking(move || {
        let progress_emitter = emitter.clone();
        let mut progress = move |progress: site::BuildProgress| {
            let _ = progress_emitter.emit(BUILD_PROGRESS_EVENT, progress);
        };
        let emit = move |line: &str| {
            crate::push_log(&log, line);
            let _ = emitter.emit(BUILD_LINE_EVENT, line);
        };
        emit("preparing Node.js …");
        let (folder, _, runtime) = node_for(&worker_app, &project, &mut progress, &cancel)?;
        site::start_dev(&folder, &project, &runtime, emit, &mut progress, &cancel)
    })
    .await
    .map_err(|e| e.to_string())??;
    let url = server.url.clone();
    state.log(format!("development server running at {url}"));
    if let Ok(mut slot) = state.dev.lock() {
        *slot = Some(server);
    }
    emit_status(&app, &state);
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(url)
}

#[tauri::command]
pub fn stop_dev(app: AppHandle, state: State<'_, AppState>) {
    stop_dev_server(&state);
    emit_status(&app, &state);
}

/// URL of the running development server, if any.
#[tauri::command]
pub fn dev_status(state: State<'_, AppState>) -> Option<String> {
    let mut slot = state.dev.lock().ok()?;
    let running = slot.as_mut()?;
    if running.is_running() {
        Some(running.url.clone())
    } else {
        if let Some(stopped) = slot.take() {
            stopped.stop();
        }
        None
    }
}

fn stop_dev_server(state: &AppState) {
    if let Ok(mut slot) = state.dev.lock()
        && let Some(server) = slot.take()
    {
        state.log(format!("development server stopped ({})", server.project));
        server.stop();
    }
}

fn stop_current(state: &AppState) {
    if let Ok(mut slot) = state.preview.lock()
        && let Some(running) = slot.take()
    {
        state.log(format!("preview stopped ({})", running.folder));
        running.stop();
    }
}

/// Stops background processes when the app quits.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        stop_current(&state);
        stop_dev_server(&state);
    }
}
