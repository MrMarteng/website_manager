// After opening a newer package: the customer had changed metadata, the agency's package has
// other values. Each differing field is listed; the customer keeps their value or takes the new.
import { button, h } from "../dom";
import { t, type TextKey } from "../i18n";
import type { MetaChange, MetaDifference, MetaField } from "../types";

const FIELD_LABELS: Record<MetaField, TextKey> = {
  title: "metaTitle",
  description: "metaDescription",
  image: "metaImage",
};

/** The changes that restore the customer's values for every field marked "keep". */
export function keptChanges(differences: MetaDifference[], keep: boolean[]): MetaChange[] {
  return differences
    .filter((_, index) => keep[index])
    .map((difference) => ({ page: difference.page, field: difference.field, value: difference.mine }));
}

function shown(value: string | null): string {
  return value && value.trim() ? value : t("metaEmpty");
}

/** Asks per field; resolves to the changes to write (empty: keep the package's values). */
export function chooseMeta(differences: MetaDifference[]): Promise<MetaChange[]> {
  return new Promise((resolve) => {
    // Default: keep what the customer wrote; the agency's values are one click away.
    const keep = differences.map(() => true);
    const titleId = `meta-choice-${Date.now()}`;
    const dialog = h("dialog", { class: "dialog wide", "aria-labelledby": titleId });
    const finish = (changes: MetaChange[]) => {
      dialog.close();
      dialog.remove();
      resolve(changes);
    };
    const rows = differences.map((difference, index) => {
      const name = `meta-choice-${index}`;
      const where = difference.page === null ? t("metaSite") : `${difference.label} (${difference.page})`;
      const option = (mine: boolean) =>
        h(
          "label",
          { class: "choice" },
          h("input", {
            type: "radio",
            name,
            checked: keep[index] === mine,
            onchange: () => {
              keep[index] = mine;
            },
          }),
          h("span", {}, h("strong", {}, t(mine ? "metaKeepMine" : "metaTakeTheirs")), " ", h("span", { class: "muted" }, shown(mine ? difference.mine : difference.theirs))),
        );
      return h(
        "fieldset",
        { class: "choices meta-choice" },
        h("legend", {}, `${where} · ${t(FIELD_LABELS[difference.field])}`),
        option(true),
        option(false),
      );
    });
    dialog.append(
      h("h2", { id: titleId }, t("metaChoiceTitle")),
      h("p", {}, t("metaChoiceText")),
      h("div", { class: "meta-choices" }, rows),
      h(
        "div",
        { class: "dialog-actions" },
        button(t("metaTakeAllTheirs"), () => finish([]), { variant: "ghost" }),
        button(t("metaApplyChoice"), () => finish(keptChanges(differences, keep)), { variant: "primary" }),
      ),
    );
    // Esc keeps the package's values, like "take all new".
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish([]);
    });
    document.body.append(dialog);
    dialog.showModal();
  });
}
