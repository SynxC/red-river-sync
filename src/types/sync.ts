import type { ConfigPolicy } from "./manifest";
import type { IntakeResult } from "./nexus";

export const MOD_UPDATE_PROGRESS_EVENT = "mod-update-progress" as const;
export const DOWNLOADS_WATCHER_EVENT = "downloads-watcher-event" as const;

export interface DownloadsWatcherStatus {
  active: boolean;
  watched_dir?: string | null;
  error?: string | null;
}

export interface LocalArchiveFailure {
  mod_id: string;
  archive_path: string;
  error: string;
}

export interface LocalArchiveIntakeReport {
  ingested: IntakeResult[];
  failed: LocalArchiveFailure[];
  remaining_mod_ids: string[];
}

export type DownloadsWatcherEvent =
  | {
      kind: "matched_found";
      mod_id: string;
      archive_path: string;
    }
  | {
      kind: "matched_ingested";
      mod_id: string;
      archive_path: string;
      result: IntakeResult;
    }
  | {
      kind: "matched_failed";
      mod_id: string;
      archive_path: string;
      error: string;
    }
  | {
      kind: "watch_dir_unavailable";
      path: string;
      reason: string;
    };

export type ModUpdateStage =
  | "downloading"
  | "verifying"
  | "extracting"
  | "deploying"
  | "done"
  | "failed";

export interface ModUpdateProgress {
  mod_id: string;
  stage: ModUpdateStage;
  downloaded_bytes: number;
  total_bytes?: number | null;
  message?: string | null;
}

export interface MissingMod {
  mod_id: string;
  name: string;
  expected_version: string;
  expected_sha256: string;
}

export interface OutdatedMod {
  mod_id: string;
  name: string;
  installed_version: string | null;
  expected_version: string;
  installed_sha256: string | null;
  expected_sha256: string;
}

export type ConfigDriftReason = "missing" | "hash_mismatch";

export interface ConfigDrift {
  mod_id: string;
  repo_path: string;
  target_rel_path: string;
  policy: ConfigPolicy;
  reason: ConfigDriftReason;
  expected_sha256: string;
  actual_sha256: string | null;
}

export interface BuildMismatch {
  installed_build_id: string | null;
  tested_build_id: string;
}

export type Ue4ssCompatibilityStatus =
  | { status: "compatible" }
  | {
      status: "incompatible";
      requirement: string;
      pinned_ue4ss: string;
    }
  | { status: "undeclared" }
  | { status: "unknown_version" }
  | { status: "invalid_requirement" };

export interface ModUe4ssCompatibility {
  mod_id: string;
  mod_name: string;
  requirement?: string;
  compatibility: Ue4ssCompatibilityStatus;
}

export interface Ue4ssCompatibilityReport {
  pinned_ue4ss_version: string;
  entries: ModUe4ssCompatibility[];
  has_incompatible: boolean;
  has_warnings: boolean;
}

export type Ue4ssStatus =
  | {
      status: "missing";
      expected_version: string;
      expected_sha256: string;
    }
  | {
      status: "outdated";
      installed_version: string;
      expected_version: string;
      installed_sha256: string;
      expected_sha256: string;
    }
  | {
      status: "synced";
      version: string;
      sha256: string;
    };

export interface Ue4ssSyncResult {
  version: string;
  sha256: string;
  staged_dir: string;
  deployed_files: string[];
  settings_override_applied: boolean;
}

export type LocalModToggleStatus =
  | "disabled"
  | "restored_from_staging"
  | "restored_from_archive"
  | "needs_install"
  | "already_in_state";

export interface LocalModToggleReport {
  mod_id: string;
  enabled: boolean;
  status: LocalModToggleStatus;
  files_affected: string[];
  cleared_merge_fingerprint: boolean;
}

export interface CleanDisabledModsReport {
  cleaned_mod_ids: string[];
  removed_files: string[];
  cleared_merge_fingerprint: boolean;
}

export interface SyncReport {
  pack_name: string;
  pack_version: string;
  vanilla_mode: boolean;
  missing_mods: MissingMod[];
  outdated_mods: OutdatedMod[];
  synced_mod_ids: string[];
  locally_disabled_required_mods: string[];
  locally_disabled_optional_mods: string[];
  disabled_mods_to_clean: string[];
  config_drifts: ConfigDrift[];
  merge_required: boolean;
  build_mismatch: BuildMismatch | null;
  ue4ss_status: Ue4ssStatus;
  ue4ss_compatibility: Ue4ssCompatibilityReport;
  is_clean: boolean;
}

export type DetectionConfidence =
  | "verified"
  | "version_mismatch"
  | "heuristic";

export interface DetectedExistingMod {
  mod_id: string;
  mod_name: string;
  expected_version: string;
  confidence: DetectionConfidence;
  matched_files: string[];
  mismatched_files?: string[];
  reason: string;
}

export interface ExistingModsScanReport {
  detected_mods: DetectedExistingMod[];
  remaining_unmanaged_files: string[];
}

export interface AdoptedModSummary {
  mod_id: string;
  mod_name: string;
  version: string;
  confidence: DetectionConfidence;
  files_adopted: number;
}

export interface AdoptModsReport {
  adopted_mods: AdoptedModSummary[];
  total_files_adopted: number;
}
