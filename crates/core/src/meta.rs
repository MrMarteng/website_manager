//! Website metadata (`project/site.meta.json`): titles, descriptions and preview images for the
//! whole site and per page, edited by the customer and read by the website's layout at build time.
//!
//! The agency decides which pages the file lists; the customer only changes values. Writing
//! changes exactly one field and keeps everything else of the file (order, unknown keys). A file
//! that cannot be read is never written. Format: `docs/formats/site-meta.md`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::archive::safe_relative_path;

/// Location of the metadata inside a version folder.
pub const META_FILE: &str = "project/site.meta.json";
/// Folder the preview images are taken from, relative to the version folder.
pub const IMAGE_FOLDER: &str = "project/public";
/// Supported version of the format.
pub const FORMAT_VERSION: u64 = 1;
/// Longest accepted title (search engines show about 60 characters).
pub const TITLE_MAX: usize = 120;
/// Longest accepted description (search engines show about 160 characters).
pub const DESCRIPTION_MAX: usize = 400;
/// File types accepted as preview image.
const IMAGE_TYPES: &[&str] = &["jpg", "jpeg", "png", "webp"];
/// Upper limit for the image list, so a huge `public/` folder cannot stall the window.
const MAX_IMAGES: usize = 500;

/// Errors of reading or changing the metadata.
#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    /// The file is not valid JSON or not in the expected structure; it is left untouched.
    #[error("site.meta.json is invalid: {0}")]
    Invalid(String),
    /// The change names a page the file does not list.
    #[error("site.meta.json has no page {0:?}")]
    UnknownPage(String),
    /// A text is longer than allowed.
    #[error("{field} is longer than {max} characters")]
    TooLong {
        /// Field name.
        field: &'static str,
        /// Allowed number of characters.
        max: usize,
    },
    /// The chosen image does not exist in `project/public` or is no supported image type.
    #[error("image {0:?} is not an image in project/public")]
    ImageMissing(String),
    /// Reading or writing the file failed.
    #[error("site.meta.json: {0}")]
    Io(#[from] std::io::Error),
}

/// An editable field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    /// Title shown in the browser tab and in search results.
    Title,
    /// Short description for search results and link previews.
    Description,
    /// Preview image for link previews (path relative to `project/public`).
    Image,
}

impl Field {
    fn key(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "description",
            Self::Image => "image",
        }
    }
}

/// The values of the whole site (`page` = `None`) or of one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Page path such as `/speisekarte/`; `None` for the whole site.
    pub page: Option<String>,
    /// Name shown in the form (set by the agency, not editable); empty for the site.
    pub label: String,
    /// Current title.
    pub title: Option<String>,
    /// Current description.
    pub description: Option<String>,
    /// Current preview image.
    pub image: Option<String>,
}

impl Entry {
    fn get(&self, field: Field) -> Option<&String> {
        match field {
            Field::Title => self.title.as_ref(),
            Field::Description => self.description.as_ref(),
            Field::Image => self.image.as_ref(),
        }
    }
}

/// Everything the form needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteMeta {
    /// The site first, then the pages in file order.
    pub entries: Vec<Entry>,
    /// Images that can be chosen as preview image.
    pub images: Vec<String>,
}

/// One field to change; `value` `None` (or empty) removes the field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// Page path, `None` for the site.
    pub page: Option<String>,
    /// Field to change.
    pub field: Field,
    /// New value.
    pub value: Option<String>,
}

/// A field whose value differs between the customer's version and a new package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    /// Page path, `None` for the site.
    pub page: Option<String>,
    /// Name of the page as in the new package.
    pub label: String,
    /// Field concerned.
    pub field: Field,
    /// Value the customer had.
    pub mine: Option<String>,
    /// Value in the new package.
    pub theirs: Option<String>,
}

fn meta_path(version_folder: &Path) -> PathBuf {
    version_folder.join(META_FILE)
}

/// Reads the file as JSON object; checks the format version and the basic structure.
fn load(path: &Path) -> Result<Map<String, Value>, MetaError> {
    let text = fs::read_to_string(path)?;
    let Value::Object(root) =
        serde_json::from_str(&text).map_err(|e| MetaError::Invalid(e.to_string()))?
    else {
        return Err(MetaError::Invalid("not a JSON object".into()));
    };
    match root.get("format_version").and_then(Value::as_u64) {
        Some(FORMAT_VERSION) => {}
        other => {
            return Err(MetaError::Invalid(format!(
                "format_version {other:?}, expected {FORMAT_VERSION}"
            )));
        }
    }
    if !root.get("site").is_none_or(Value::is_object) {
        return Err(MetaError::Invalid("\"site\" is not an object".into()));
    }
    match root.get("pages") {
        None => {}
        Some(Value::Object(pages)) if pages.values().all(Value::is_object) => {}
        Some(_) => {
            return Err(MetaError::Invalid(
                "\"pages\" must map paths to objects".into(),
            ));
        }
    }
    Ok(root)
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|value| !value.is_empty())
}

fn entries(root: &Map<String, Value>) -> Vec<Entry> {
    let empty = Map::new();
    let entry = |page: Option<String>, object: &Map<String, Value>| Entry {
        label: text(object, "label").unwrap_or_else(|| page.clone().unwrap_or_default()),
        title: text(object, "title"),
        description: text(object, "description"),
        image: text(object, "image"),
        page,
    };
    let site = root
        .get("site")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut list = vec![entry(None, site)];
    if let Some(pages) = root.get("pages").and_then(Value::as_object) {
        for (path, object) in pages {
            if let Some(object) = object.as_object() {
                list.push(entry(Some(path.clone()), object));
            }
        }
    }
    list
}

/// Image files below `project/public`, relative to it, sorted.
fn images(version_folder: &Path) -> Vec<String> {
    let root = version_folder.join(IMAGE_FOLDER);
    let mut found = Vec::new();
    let mut pending = vec![root.clone()];
    while let Some(folder) = pending.pop() {
        if found.len() >= MAX_IMAGES {
            break;
        }
        let Ok(items) = fs::read_dir(&folder) else {
            continue;
        };
        for item in items.filter_map(Result::ok) {
            let path = item.path();
            // Symbolic links are not followed: they could point outside the project.
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && is_image(&path) {
                if let Ok(relative) = path.strip_prefix(&root) {
                    found.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
            if found.len() >= MAX_IMAGES {
                break;
            }
        }
    }
    found.sort();
    found
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| IMAGE_TYPES.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Reads the metadata of a version; `None` if the website has none.
///
/// # Errors
/// [`MetaError::Invalid`] for a file that is not in the expected format, `Io` if it cannot be read.
pub fn read(version_folder: &Path) -> Result<Option<SiteMeta>, MetaError> {
    let path = meta_path(version_folder);
    if !path.is_file() {
        return Ok(None);
    }
    let root = load(&path)?;
    Ok(Some(SiteMeta {
        entries: entries(&root),
        images: images(version_folder),
    }))
}

/// Checks and normalises a value (trimmed; empty means "remove").
fn checked(
    version_folder: &Path,
    field: Field,
    value: Option<&str>,
) -> Result<Option<String>, MetaError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    match field {
        Field::Title if value.chars().count() > TITLE_MAX => Err(MetaError::TooLong {
            field: "title",
            max: TITLE_MAX,
        }),
        Field::Description if value.chars().count() > DESCRIPTION_MAX => Err(MetaError::TooLong {
            field: "description",
            max: DESCRIPTION_MAX,
        }),
        Field::Image => {
            let relative =
                safe_relative_path(value).ok_or_else(|| MetaError::ImageMissing(value.into()))?;
            let file = version_folder.join(IMAGE_FOLDER).join(relative);
            let plain_file = fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file());
            if plain_file && is_image(&file) {
                Ok(Some(value.to_owned()))
            } else {
                Err(MetaError::ImageMissing(value.into()))
            }
        }
        _ => Ok(Some(value.to_owned())),
    }
}

/// Changes one field and writes the file; all other content stays as it was.
///
/// # Errors
/// Fails without writing if the file is invalid, the page is unknown or the value is not allowed.
pub fn set(version_folder: &Path, change: &Change) -> Result<(), MetaError> {
    let path = meta_path(version_folder);
    let mut root = load(&path)?;
    let value = checked(version_folder, change.field, change.value.as_deref())?;
    let object = match &change.page {
        None => root
            .entry("site")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut(),
        Some(page) => root
            .get_mut("pages")
            .and_then(Value::as_object_mut)
            .and_then(|pages| pages.get_mut(page))
            .and_then(Value::as_object_mut),
    }
    .ok_or_else(|| MetaError::UnknownPage(change.page.clone().unwrap_or_default()))?;
    match value {
        Some(value) => {
            object.insert(change.field.key().to_owned(), Value::String(value));
        }
        None => {
            object.shift_remove(change.field.key());
        }
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| MetaError::Invalid(e.to_string()))?;
    text.push('\n');
    // Write next to it and rename, so an interrupted write never leaves half a file.
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, &path)?;
    Ok(())
}

/// Applies several changes one after another.
///
/// # Errors
/// Stops at the first change that fails; earlier ones are written.
pub fn apply(version_folder: &Path, changes: &[Change]) -> Result<(), MetaError> {
    changes
        .iter()
        .try_for_each(|change| set(version_folder, change))
}

/// Fields that differ between the customer's version (`mine`) and a new version (`theirs`), for
/// the pages both list.
///
/// # Errors
/// Fails if one of the files is invalid.
pub fn differences(mine: &Path, theirs: &Path) -> Result<Vec<Difference>, MetaError> {
    let (Some(mine), Some(theirs)) = (read(mine)?, read(theirs)?) else {
        return Ok(Vec::new());
    };
    let mut list = Vec::new();
    for new in &theirs.entries {
        let Some(old) = mine.entries.iter().find(|entry| entry.page == new.page) else {
            continue;
        };
        for field in [Field::Title, Field::Description, Field::Image] {
            if old.get(field) != new.get(field) {
                list.push(Difference {
                    page: new.page.clone(),
                    label: new.label.clone(),
                    field,
                    mine: old.get(field).cloned(),
                    theirs: new.get(field).cloned(),
                });
            }
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "format_version": 1,
  "site": { "title": "Café", "description": "Kaffee und Kuchen", "theme": "warm" },
  "pages": {
    "/": { "label": "Startseite", "title": "Willkommen" },
    "/speisekarte/": { "label": "Speisekarte", "description": "Unsere Karte" }
  }
}
"#;

    fn version(content: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("project/public/img")).unwrap();
        fs::write(dir.path().join(META_FILE), content).unwrap();
        fs::write(dir.path().join("project/public/img/og.jpg"), "jpg").unwrap();
        fs::write(dir.path().join("project/public/notes.txt"), "txt").unwrap();
        dir
    }

    fn change(page: Option<&str>, field: Field, value: Option<&str>) -> Change {
        Change {
            page: page.map(str::to_owned),
            field,
            value: value.map(str::to_owned),
        }
    }

    #[test]
    fn reads_entries_and_images() {
        let dir = version(SAMPLE);
        let meta = read(dir.path()).unwrap().unwrap();
        assert_eq!(meta.entries.len(), 3);
        assert_eq!(meta.entries[0].page, None);
        assert_eq!(meta.entries[0].title.as_deref(), Some("Café"));
        assert_eq!(meta.entries[1].label, "Startseite");
        assert_eq!(meta.entries[2].page.as_deref(), Some("/speisekarte/"));
        assert_eq!(meta.images, vec!["img/og.jpg"]);
        assert!(read(tempfile::tempdir().unwrap().path()).unwrap().is_none());
    }

    #[test]
    fn writes_one_field_and_keeps_the_rest() {
        let dir = version(SAMPLE);
        set(
            dir.path(),
            &change(Some("/"), Field::Description, Some("  Frisch gebrüht  ")),
        )
        .unwrap();
        set(dir.path(), &change(None, Field::Image, Some("img/og.jpg"))).unwrap();
        set(dir.path(), &change(None, Field::Description, Some(""))).unwrap();
        let text = fs::read_to_string(dir.path().join(META_FILE)).unwrap();
        // Unknown keys and the order of the file stay.
        assert!(text.contains("\"theme\": \"warm\""));
        assert!(text.find("\"site\"").unwrap() < text.find("\"pages\"").unwrap());
        assert!(
            !text.contains("Kaffee und Kuchen"),
            "empty value removes the field"
        );
        let meta = read(dir.path()).unwrap().unwrap();
        assert_eq!(
            meta.entries[1].description.as_deref(),
            Some("Frisch gebrüht")
        );
        assert_eq!(meta.entries[0].image.as_deref(), Some("img/og.jpg"));
    }

    #[test]
    fn refuses_bad_values_and_leaves_the_file_alone() {
        let dir = version(SAMPLE);
        let long = "x".repeat(TITLE_MAX + 1);
        let cases = [
            change(None, Field::Title, Some(&long)),
            change(None, Field::Image, Some("notes.txt")),
            change(None, Field::Image, Some("../../etc/passwd")),
            change(None, Field::Image, Some("img/missing.jpg")),
            change(Some("/unbekannt/"), Field::Title, Some("x")),
        ];
        for case in &cases {
            assert!(set(dir.path(), case).is_err(), "{case:?}");
        }
        assert_eq!(
            fs::read_to_string(dir.path().join(META_FILE)).unwrap(),
            SAMPLE
        );

        let broken = version("{ not json");
        assert!(matches!(read(broken.path()), Err(MetaError::Invalid(_))));
        assert!(set(broken.path(), &change(None, Field::Title, Some("x"))).is_err());
        assert_eq!(
            fs::read_to_string(broken.path().join(META_FILE)).unwrap(),
            "{ not json"
        );
        let future = version(r#"{"format_version": 2}"#);
        assert!(matches!(read(future.path()), Err(MetaError::Invalid(_))));
    }

    #[test]
    fn differences_cover_shared_pages_only() {
        let mine = version(SAMPLE);
        set(mine.path(), &change(Some("/"), Field::Title, Some("Hallo"))).unwrap();
        let theirs = version(
            r#"{"format_version": 1,
                "site": {"title": "Café", "description": "Neu"},
                "pages": {"/": {"label": "Start", "title": "Willkommen"}, "/neu/": {"title": "Neu"}}}"#,
        );
        let list = differences(mine.path(), theirs.path()).unwrap();
        let summary: Vec<_> = list
            .iter()
            .map(|d| {
                (
                    d.page.as_deref(),
                    d.field,
                    d.mine.as_deref(),
                    d.theirs.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    None,
                    Field::Description,
                    Some("Kaffee und Kuchen"),
                    Some("Neu")
                ),
                (Some("/"), Field::Title, Some("Hallo"), Some("Willkommen")),
            ]
        );
        assert_eq!(list[1].label, "Start");

        apply(
            theirs.path(),
            &[change(Some("/"), Field::Title, Some("Hallo"))],
        )
        .unwrap();
        assert_eq!(
            read(theirs.path()).unwrap().unwrap().entries[1]
                .title
                .as_deref(),
            Some("Hallo")
        );
    }
}
