// The program itself: version, online update and the update setting.
import { attempt } from "../actions";
import { api, events, toApiError } from "../api";
import { confirmDialog } from "../components/dialog";
import { failProgress, hasEnded, renderProgress, resetProgress, setProgress } from "../components/progress";
import { toast } from "../components/toast";
import { button, h, icon } from "../dom";
import { errorText, formatDate, formatSize, t } from "../i18n";
import { state, update, whileBusy } from "../store";
import type { UpdateInfo } from "../types";

const SETTING = "updateCheck";
const PROGRESS_ID = "update-progress";

/** Result of the last check started by hand, for the message under the button. */
let lastCheck: "current" | "failed" | null = null;

/** Whether the app looks for updates at start (default: yes). */
export function updateCheckEnabled(): boolean {
  try {
    return localStorage.getItem(SETTING) !== "off";
  } catch {
    return true;
  }
}

function setUpdateCheck(enabled: boolean): void {
  try {
    localStorage.setItem(SETTING, enabled ? "on" : "off");
  } catch {
    // Without storage the default applies again at the next start.
  }
}

/** Looks for a newer release; `silent` (at start) shows no error. */
export async function checkForUpdates(silent: boolean): Promise<void> {
  try {
    const found = await whileBusy("update-check", () => api.checkUpdate());
    lastCheck = found ? null : "current";
    update({ update: found });
  } catch (error) {
    if (silent) return;
    lastCheck = "failed";
    toast(errorText(error), "error");
    update({});
  }
}

/** Shows the download progress of an update; called once at start-up. */
export function listenToUpdateProgress(): void {
  void events.onUpdateProgress(({ downloaded, total }) =>
    setProgress(PROGRESS_ID, {
      fraction: total ? downloaded / total : null,
      detail: total ? t("progressBytes", { done: formatSize(downloaded), total: formatSize(total) }) : formatSize(downloaded),
    }),
  );
}

async function install(info: UpdateInfo): Promise<void> {
  const confirmed = await confirmDialog({
    title: t("updateConfirmTitle", { version: info.version }),
    text: t("updateConfirmText"),
    confirmLabel: t("updateInstall"),
  });
  if (!confirmed) return;
  resetProgress(PROGRESS_ID, t("updateDownloading", { version: info.version }));
  try {
    // On success the app restarts; this call does not return.
    await whileBusy("update", () => api.installUpdate());
  } catch (error) {
    failProgress(PROGRESS_ID);
    toast(errorText(toApiError(error)), "error");
    update({});
  }
}

/**
 * Release notes from the changelog: headings and list items become elements, everything else
 * stays text. Built from text nodes only, so nothing in the notes is interpreted as HTML.
 */
export function renderNotes(markdown: string): HTMLElement {
  const root = h("div", { class: "release-notes small" });
  let list: HTMLUListElement | null = null;
  for (const raw of markdown.split("\n")) {
    const line = raw.trimEnd();
    const item = /^\s*[-*] (.*)$/.exec(line);
    if (item) {
      if (!list) {
        list = h("ul", {});
        root.append(list);
      }
      list.append(h("li", {}, item[1] ?? ""));
      continue;
    }
    // A continued list item is indented.
    if (list && /^\s{2,}\S/.test(line)) {
      list.lastElementChild?.append(` ${line.trim()}`);
      continue;
    }
    list = null;
    const heading = /^#{1,6} (.*)$/.exec(line);
    if (heading) root.append(h("h3", {}, heading[1] ?? ""));
    else if (line.trim()) root.append(h("p", {}, line.trim()));
  }
  return root;
}

function available(info: UpdateInfo): HTMLElement {
  const busy = state.busy.has("update");
  return h(
    "div",
    { class: "stack" },
    h(
      "p",
      { class: "status ok" },
      icon("download"),
      h(
        "span",
        {},
        t("updateAvailable", { version: info.version, current: info.current }),
        info.date ? ` · ${formatDate(info.date)}` : "",
      ),
    ),
    info.notes ? renderNotes(info.notes) : null,
    info.canInstall
      ? h(
          "div",
          { class: "row" },
          button(t("updateInstall"), () => void install(info), { variant: "primary", iconName: "download", disabled: busy }),
        )
      : h(
          "div",
          {},
          h("p", { class: "muted small" }, t("updateManualHint")),
          h(
            "div",
            { class: "row" },
            button(t("updateDownload"), () => void attempt(() => api.openReleasePage(info.version)), {
              variant: "primary",
              iconName: "externalLink",
            }),
          ),
        ),
    busy || hasEnded(PROGRESS_ID) ? renderProgress(PROGRESS_ID) : null,
  );
}

export function renderApp(): HTMLElement {
  const checking = state.busy.has("update-check");
  const info = state.update;
  const result =
    info !== null
      ? available(info)
      : lastCheck === "current"
        ? h("p", { class: "status ok" }, icon("circleCheck"), h("span", {}, t("updateCurrent")))
        : null;

  return h(
    "div",
    { class: "stack" },
    h(
      "header",
      { class: "page-header" },
      h("div", {}, h("h1", {}, icon("info"), t("appTitle")), h("p", { class: "muted" }, t("appVersion", { version: state.version }))),
    ),
    h(
      "section",
      { class: "card" },
      h("h2", {}, icon("refresh"), t("updateTitle")),
      result,
      h(
        "div",
        { class: "row" },
        button(checking ? t("updateChecking") : t("updateCheck"), () => void checkForUpdates(false), {
          iconName: "refresh",
          disabled: checking || state.busy.has("update"),
        }),
      ),
      h(
        "label",
        { class: "choice" },
        h("input", {
          type: "checkbox",
          checked: updateCheckEnabled(),
          onchange: (event: Event) => setUpdateCheck((event.target as HTMLInputElement).checked),
        }),
        h("span", {}, h("strong", {}, t("updateAtStart")), h("span", { class: "muted" }, ` ${t("updateAtStartHint")}`)),
      ),
    ),
  );
}
