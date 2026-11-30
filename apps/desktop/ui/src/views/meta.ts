// Titles, descriptions and preview images (`project/site.meta.json`). Each field is saved on
// its own when it is left; the website shows the change after a rebuild.
import { api, toApiError } from "../api";
import { toast } from "../components/toast";
import { button, h, icon } from "../dom";
import { errorText, t } from "../i18n";
import { navigate } from "../router";
import { state, update } from "../store";
import type { MetaEntry, MetaField, Overview, SiteMeta } from "../types";
import { rebuild } from "./edit";

/** Lengths search engines show; longer texts are allowed but cut off there. */
export const TITLE_HINT = 60;
export const DESCRIPTION_HINT = 160;
const TITLE_MAX = 120;
const DESCRIPTION_MAX = 400;

/** Loaded per website and version, so a new or restored version is read again. */
const loaded = new Map<string, SiteMeta | null>();
const failed = new Map<string, string>();

function key(project: Overview): string {
  return `${project.name}@${project.current.id}`;
}

/** "12 / 60" with a warning class when the recommended length is exceeded. */
export function counterText(length: number, hint: number): { text: string; over: boolean } {
  return { text: `${length} / ${hint}`, over: length > hint };
}

function markUnbuilt(name: string): void {
  const unbuilt = new Set(state.metaUnbuilt);
  unbuilt.add(name);
  // Only the banner depends on it; it is updated in place so focus stays in the form.
  state.metaUnbuilt = unbuilt;
  const banner = document.getElementById("meta-unbuilt");
  if (banner) banner.hidden = false;
}

async function save(project: Overview, entry: MetaEntry, field: MetaField, value: string, status: HTMLElement): Promise<boolean> {
  status.textContent = t("metaSaving");
  status.className = "field-status muted";
  try {
    const meta = await api.setMeta(project.name, [{ page: entry.page, field, value: value.trim() || null }]);
    loaded.set(key(project), meta);
    status.replaceChildren(icon("check"), t("metaSaved"));
    status.className = "field-status ok";
    markUnbuilt(project.name);
    return true;
  } catch (error) {
    const message = errorText(toApiError(error));
    status.textContent = message;
    status.className = "field-status error";
    toast(message, "error");
    return false;
  }
}

function textField(
  project: Overview,
  entry: MetaEntry,
  field: "title" | "description",
  id: string,
): HTMLElement {
  const multiline = field === "description";
  const hint = multiline ? DESCRIPTION_HINT : TITLE_HINT;
  const counter = h("span", { class: "counter small" });
  const status = h("span", { class: "field-status", "aria-live": "polite" });
  let saved = entry[field] ?? "";
  const showCount = (value: string) => {
    const { text, over } = counterText([...value].length, hint);
    counter.textContent = text;
    counter.classList.toggle("over", over);
    counter.title = over ? t("metaTooLongHint", { count: hint }) : "";
  };
  const input = h(multiline ? "textarea" : "input", {
    id,
    class: "meta-input",
    value: saved,
    maxlength: String(multiline ? DESCRIPTION_MAX : TITLE_MAX),
    rows: multiline ? "3" : false,
    type: multiline ? false : "text",
    oninput: (event: Event) => showCount((event.target as HTMLInputElement).value),
    onchange: (event: Event) => {
      const target = event.target as HTMLInputElement;
      if (target.value.trim() === saved.trim()) return;
      void save(project, entry, field, target.value, status).then((ok) => {
        if (ok) saved = target.value;
      });
    },
  }) as HTMLInputElement | HTMLTextAreaElement;
  // happy-dom and some engines ignore `value` as attribute on textarea.
  input.value = saved;
  showCount(saved);
  return h(
    "div",
    { class: "meta-field" },
    h("div", { class: "meta-label" }, h("label", { for: id }, t(field === "title" ? "metaTitle" : "metaDescription")), counter),
    input,
    status,
  );
}

function imageField(project: Overview, entry: MetaEntry, images: string[], id: string): HTMLElement {
  const status = h("span", { class: "field-status", "aria-live": "polite" });
  const current = entry.image ?? "";
  // A value that is not (or no longer) an image of the website stays visible.
  const options = current && !images.includes(current) ? [current, ...images] : images;
  const select = h(
    "select",
    {
      id,
      onchange: (event: Event) => void save(project, entry, "image", (event.target as HTMLSelectElement).value, status),
    },
    h("option", { value: "", selected: !current }, t("metaNoImage")),
    options.map((image) => h("option", { value: image, selected: image === current }, image)),
  );
  return h(
    "div",
    { class: "meta-field" },
    h("div", { class: "meta-label" }, h("label", { for: id }, t("metaImage"))),
    select,
    images.length ? null : h("p", { class: "muted small" }, t("metaNoImages")),
    status,
  );
}

function entryCard(project: Overview, entry: MetaEntry, images: string[], index: number): HTMLElement {
  const id = (field: string) => `meta-${index}-${field}`;
  const fields = h(
    "div",
    { class: "meta-fields" },
    textField(project, entry, "title", id("title")),
    textField(project, entry, "description", id("description")),
    imageField(project, entry, images, id("image")),
  );
  if (entry.page === null) {
    return h(
      "section",
      { class: "card" },
      h("h2", {}, icon("world"), t("metaSite")),
      h("p", { class: "muted small" }, t("metaSiteHint")),
      fields,
    );
  }
  return h(
    "details",
    { class: "card meta-page", open: index <= 3 },
    h("summary", {}, h("strong", {}, entry.label), " ", h("span", { class: "muted small" }, entry.page)),
    fields,
  );
}

export function renderMeta(project: Overview): HTMLElement {
  const name = project.name;
  const id = key(project);
  if (!loaded.has(id) && !failed.has(id)) {
    void api
      .readMeta(name)
      .then((meta) => loaded.set(id, meta))
      .catch((error) => failed.set(id, errorText(toApiError(error))))
      .finally(() => update({}));
    return h("p", { class: "muted" }, t("working"));
  }
  const error = failed.get(id);
  if (error) {
    return h("div", { class: "banner warn" }, icon("alert"), h("div", {}, h("strong", {}, t("metaUnreadable")), h("p", {}, error)));
  }
  const meta = loaded.get(id);
  if (!meta) return h("p", { class: "muted" }, t("metaNone"));

  const banner = h(
    "div",
    { class: "banner info", id: "meta-unbuilt", hidden: !state.metaUnbuilt.has(name) },
    icon("info"),
    h("div", {}, h("p", {}, t("metaUnbuilt"))),
    project.canBuild
      ? button(
          t("metaBuildNow"),
          () => {
            navigate({ kind: "site", name, section: "edit" });
            void rebuild(project);
          },
          { variant: "primary", iconName: "hammer", disabled: state.busy.has("build") },
        )
      : null,
  );

  return h(
    "div",
    { class: "stack" },
    h("p", { class: "muted" }, t("metaIntro")),
    banner,
    meta.entries.map((entry, index) => entryCard(project, entry, meta.images, index)),
  );
}
