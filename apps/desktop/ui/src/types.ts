// Data exchanged with the Rust commands (see apps/desktop/src-tauri/src/*.rs, camelCase via serde).

export interface VersionInfo {
  id: string;
  version: string;
  created: string;
  changelog: string[];
  current: boolean;
}

export interface ProjectSettings {
  protocol?: string | null;
  host?: string | null;
  user?: string | null;
  port?: number | null;
  remoteRoot?: string | null;
  domain?: string | null;
  mappings?: string | null;
}

export interface MappingInfo {
  source: string;
  target: string;
  mode: "sync" | "copy" | "seed";
  protect: string[];
}

export interface Detected {
  protocol: "sftp" | "ftps";
  host: string;
  user: string;
  port: number;
  root: string;
  mappings: MappingInfo[];
  hostKeyPinned: boolean;
}

export interface LastUpload {
  version: string;
  created: string;
  uploadedAt: string;
  target: "server" | "folder";
  destination: string;
}

export interface Overview {
  name: string;
  publisher: string;
  current: VersionInfo;
  versions: VersionInfo[];
  settings: ProjectSettings;
  detected: Detected | null;
  deployError: string | null;
  storedCredentials: boolean;
  packageHasCredentials: boolean;
  hasCompliance: boolean;
  hasSources: boolean;
  canBuild: boolean;
  /** The website has editable metadata (`project/site.meta.json`). */
  hasMeta: boolean;
  lastUpload: LastUpload | null;
}

export interface OpenResult {
  overview: Overview;
  firstUse: boolean;
  previousVersion: string | null;
  locallyChanged: string[];
  /** Metadata fields where the customer's previous values differ from the new package. */
  metaDifferences: MetaDifference[];
}

export interface ProjectListItem {
  name: string;
  version: string;
}

export type UploadTarget =
  | { kind: "server"; password: string | null }
  | { kind: "localFolder"; folder: string };

export interface UploadRequest {
  target: UploadTarget;
  dryRun: boolean;
  allowOlder: boolean;
  acceptUnverifiedHost: boolean;
}

export interface UploadResult {
  dryRun: boolean;
  done: number;
  total: number;
  skippedSeed: number;
  uploadedCount: number;
  deletedCount: number;
  uploaded: string[];
  deleted: string[];
  website: string | null;
}

export interface FileEntry {
  path: string;
  size: number;
}

export interface ServerStatus {
  preview: string | null;
  dev: string | null;
}

/** rclone statistics of the mapping being uploaded (`TransferStats` in Rust). */
export interface TransferStats {
  bytes: number;
  totalBytes: number;
  transfers: number;
  totalTransfers: number;
  checks: number;
  totalChecks: number;
  /** Seconds left, null while unknown. */
  eta: number | null;
  speed: number;
  errors: number;
}

/** Event `upload-progress`. */
export interface UploadProgress {
  /** 1-based number of the mapping being uploaded. */
  mapping: number;
  mappings: number;
  dryRun: boolean;
  stats: TransferStats;
}

export type BuildStep = "node-download" | "node-extract" | "dependencies" | "build" | "dev-start";

/** Event `build-progress`; `current`/`total` are bytes while Node.js is downloaded. */
export interface BuildProgress {
  step: BuildStep;
  current: number | null;
  total: number | null;
}

export type MetaField = "title" | "description" | "image";

/** Values of the whole site (`page` null) or of one page. */
export interface MetaEntry {
  page: string | null;
  label: string;
  title: string | null;
  description: string | null;
  image: string | null;
}

/** `project/site.meta.json` for the form. */
export interface SiteMeta {
  entries: MetaEntry[];
  /** Images in project/public that can be chosen as preview image. */
  images: string[];
}

/** One field to change; `value` null or empty removes it. */
export interface MetaChange {
  page: string | null;
  field: MetaField;
  value: string | null;
}

export interface MetaDifference {
  page: string | null;
  label: string;
  field: MetaField;
  mine: string | null;
  theirs: string | null;
}

/** A newer release (`UpdateInfo` in Rust). */
export interface UpdateInfo {
  version: string;
  current: string;
  notes: string;
  date: string | null;
  /** This installation can update itself; otherwise it is downloaded by hand. */
  canInstall: boolean;
  page: string;
}

/** Event `update-progress`. */
export interface UpdateDownload {
  downloaded: number;
  total: number | null;
}

/** Error as sent by the commands (`CommandError` in Rust). */
export interface CommandError {
  code: string | null;
  detail: string;
}
