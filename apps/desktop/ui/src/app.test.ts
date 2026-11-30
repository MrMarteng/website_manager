import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

import { ApiError, toApiError } from "./api";
import { de } from "./i18n/de";
import { en } from "./i18n/en";
import { errorText, setLanguage, t } from "./i18n";
import { parseRoute, routeHash } from "./router";
import type { Overview } from "./types";
import { buildTree } from "./views/edit";
import { nextStep } from "./views/overview";
import { renderNotes } from "./views/app";
import { keptChanges } from "./components/metaChoices";
import { counterText } from "./views/meta";
import { buildProgressView, uploadProgressView } from "./progressText";
import { cancelProgress, failProgress, hasEnded, progressView, renderProgress, resetProgress, setProgress } from "./components/progress";
import type { TransferStats } from "./types";

const RUST_SOURCES = join(__dirname, "../../src-tauri/src");

describe("texts", () => {
  it("English has exactly the German keys", () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(de).sort());
  });

  it("every error code used in Rust has a text", () => {
    const codes = new Set<string>();
    for (const file of readdirSync(RUST_SOURCES).filter((name) => name.endsWith(".rs"))) {
      const source = readFileSync(join(RUST_SOURCES, file), "utf8");
      for (const match of source.matchAll(/"code:([a-z-]+)/g)) codes.add(match[1] as string);
    }
    expect(codes.size).toBeGreaterThan(5);
    const missing = [...codes].filter((code) => !(`code:${code}` in de));
    expect(missing).toEqual([]);
  });

  it("fills placeholders and translates error codes", () => {
    setLanguage("de");
    expect(t("restored", { version: "1.2.0" })).toContain("1.2.0");
    expect(errorText(new ApiError({ code: "wrong-password", detail: "" }))).toBe("Das Passwort ist falsch.");
    expect(errorText(new ApiError({ code: null, detail: "Festplatte voll" }))).toContain("Festplatte voll");
    setLanguage("en");
    expect(errorText(new ApiError({ code: "newer-on-server", detail: "1.3.0" }))).toContain("1.3.0");
  });
});

describe("api errors", () => {
  it("normalises command errors and plain values", () => {
    expect(toApiError({ code: "no-credentials", detail: "" }).code).toBe("no-credentials");
    expect(toApiError("boom").detail).toBe("boom");
  });
});

describe("router", () => {
  it("round-trips routes, also with special characters", () => {
    const route = { kind: "site", name: "café glück", section: "publish" } as const;
    expect(parseRoute(routeHash(route))).toEqual(route);
    expect(parseRoute("#/log")).toEqual({ kind: "log" });
    expect(parseRoute(routeHash({ kind: "app" }))).toEqual({ kind: "app" });
    expect(parseRoute("#/site/x/unknown")).toEqual({ kind: "site", name: "x", section: "overview" });
    expect(parseRoute("")).toEqual({ kind: "start" });
  });
});

describe("file tree", () => {
  it("groups paths into folders", () => {
    const tree = buildTree([
      { path: "deploy.conf", size: 1 },
      { path: "dist/index.html", size: 2 },
      { path: "dist/css/a.css", size: 3 },
    ]);
    expect(tree.files.map((file) => file.path)).toEqual(["deploy.conf"]);
    const dist = tree.folders.get("dist");
    expect(dist?.files.map((file) => file.path)).toEqual(["dist/index.html"]);
    expect(dist?.folders.get("css")?.path).toBe("dist/css");
  });
});

describe("next step", () => {
  const base: Overview = {
    name: "cafe",
    publisher: "aa:bb",
    current: { id: "1", version: "1.0", created: "2026-11-27T08:00:00Z", changelog: [], current: true },
    versions: [],
    settings: {},
    detected: { protocol: "sftp", host: "h", user: "u", port: 22, root: "/site", mappings: [], hostKeyPinned: true },
    deployError: null,
    storedCredentials: true,
    packageHasCredentials: false,
    hasCompliance: false,
    hasSources: false,
    canBuild: false,
    hasMeta: false,
    lastUpload: null,
  };

  it("guides from access to publishing to up to date", () => {
    setLanguage("en");
    expect(nextStep({ ...base, storedCredentials: false, packageHasCredentials: true })).toBe(t("nextTakeAccess"));
    expect(nextStep(base)).toBe(t("nextPublish"));
    const online = {
      version: "1.0",
      created: "2026-11-27T08:00:00Z",
      uploadedAt: "2026-11-28T08:00:00Z",
      target: "server" as const,
      destination: "h",
    };
    expect(nextStep({ ...base, lastUpload: online })).toBe(t("nextUpToDate"));
    expect(nextStep({ ...base, lastUpload: { ...online, target: "folder" } })).toBe(t("nextPublish"));
    expect(nextStep({ ...base, detected: null })).toBe(t("nextNoDeploy"));
  });
});

describe("progress", () => {
  const stats: TransferStats = {
    bytes: 512 * 1024,
    totalBytes: 1024 * 1024,
    transfers: 1,
    totalTransfers: 4,
    checks: 10,
    totalChecks: 10,
    eta: 30,
    speed: 1000,
    errors: 0,
  };

  it("numbers build steps and shows download percent", () => {
    setLanguage("en");
    const download = buildProgressView({ step: "node-download", current: 12 * 1024 * 1024, total: 48 * 1024 * 1024 }, "build");
    expect(download.title).toBe("Step 1 of 3 · Downloading Node.js");
    expect(download.fraction).toBe(0.25);
    expect(download.detail).toBe("12.0 MB of 48.0 MB");
    expect(buildProgressView({ step: "node-extract", current: null, total: null }, "build").title).toContain("Step 1 of 3");
    const dependencies = buildProgressView({ step: "dependencies", current: null, total: null }, "dev");
    expect(dependencies.fraction).toBeNull();
    expect(dependencies.detail).toBe(t("stepDependenciesHint"));
    expect(buildProgressView({ step: "dev-start", current: null, total: null }, "dev").title).toBe(
      "Step 3 of 3 · Starting development mode",
    );
  });

  it("shows bytes, files and time for uploads, a running bar for checks", () => {
    setLanguage("en");
    const upload = uploadProgressView({ mapping: 2, mappings: 2, dryRun: false, stats });
    expect(upload.fraction).toBe(0.5);
    expect(upload.title).toBe("Uploading … · Area 2 of 2");
    expect(upload.detail).toBe("512.0 KB of 1.0 MB · Files 1 of 4 · about 30 s left");
    const check = uploadProgressView({ mapping: 1, mappings: 1, dryRun: true, stats });
    expect(check.fraction).toBeNull();
    expect(check.detail).toBe("10 files compared");
    const empty = uploadProgressView({ mapping: 1, mappings: 1, dryRun: false, stats: { ...stats, totalBytes: 0, totalTransfers: 0, eta: null } });
    expect(empty.fraction).toBeNull();
    expect(empty.detail).toBe("");
  });
});

describe("progress display", () => {
  it("keeps the step after cancel or failure and ignores late events", () => {
    setLanguage("en");
    resetProgress("p", "Uploading …");
    setProgress("p", { fraction: 0.4, detail: "1 of 3" });
    cancelProgress("p");
    expect(hasEnded("p")).toBe(true);
    expect(progressView("p").title).toBe("Cancelled at: Uploading …");
    expect(progressView("p").detail).toBe("");
    setProgress("p", { title: "late event" });
    expect(progressView("p").title).toBe("Cancelled at: Uploading …");

    resetProgress("p", "Step 2 of 3 · Installing dependencies");
    expect(hasEnded("p")).toBe(false);
    failProgress("p");
    expect(progressView("p").title).toBe("Failed at: Step 2 of 3 · Installing dependencies");
  });

  it("renders a cancel button only while running and an accessible bar", () => {
    setLanguage("en");
    resetProgress("q", "Building");
    setProgress("q", { fraction: 0.25 });
    const element = renderProgress("q", async () => true);
    const bar = element.querySelector(".progress-bar");
    expect(bar?.getAttribute("role")).toBe("progressbar");
    expect(bar?.getAttribute("aria-valuenow")).toBe("25");
    expect(element.querySelector<HTMLButtonElement>(".progress-cancel")?.hidden).toBe(false);
    failProgress("q");
    expect(renderProgress("q").querySelector(".progress-cancel")).toBeNull();
    expect(renderProgress("q", async () => true).querySelector<HTMLButtonElement>(".progress-cancel")?.hidden).toBe(true);
  });
});

describe("release notes", () => {
  it("renders headings and lists as elements and never as HTML", () => {
    const notes = renderNotes("Short summary.\n\n### Added\n\n- Online update: the app\n  updates itself.\n- <img src=x onerror=alert(1)>\n\n### Fixed\n\n- One fix.");
    expect(notes.querySelector("p")?.textContent).toBe("Short summary.");
    expect([...notes.querySelectorAll("h3")].map((h) => h.textContent)).toEqual(["Added", "Fixed"]);
    const items = [...notes.querySelectorAll("li")].map((li) => li.textContent);
    expect(items).toEqual(["Online update: the app updates itself.", "<img src=x onerror=alert(1)>", "One fix."]);
    expect(notes.querySelector("img")).toBeNull();
  });
});

describe("metadata", () => {
  it("counts characters against the recommended length", () => {
    expect(counterText(12, 60)).toEqual({ text: "12 / 60", over: false });
    expect(counterText(61, 60).over).toBe(true);
  });

  it("restores the customer's values only for fields marked keep", () => {
    const differences = [
      { page: null, label: "", field: "title" as const, mine: "Mein Titel", theirs: "Neu" },
      { page: "/", label: "Start", field: "description" as const, mine: null, theirs: "Neu" },
      { page: "/", label: "Start", field: "image" as const, mine: "a.jpg", theirs: "b.jpg" },
    ];
    expect(keptChanges(differences, [true, true, false])).toEqual([
      { page: null, field: "title", value: "Mein Titel" },
      { page: "/", field: "description", value: null },
    ]);
    expect(keptChanges(differences, [false, false, false])).toEqual([]);
  });
});
