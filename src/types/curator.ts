import type { InstallRule, SquadPackManifest } from "./manifest";
import type { NexusModFile, NexusRateLimits } from "./nexus";
import type { Ue4ssCompatibilityReport } from "./sync";

export interface CuratorDraft {
  base_pack_version: string;
  base_manifest: SquadPackManifest;
  manifest: SquadPackManifest;
  updated_mod_ids: string[];
  added_mod_ids: string[];
  exported_pack_version?: string | null;
}

export type ModUpdateStatus =
  | "up_to_date"
  | "update_available"
  | "skipped"
  | "error";

export interface ModUpdateResult {
  mod_id: string;
  mod_name: string;
  pinned_version: string;
  pinned_file_id?: number;
  latest_version?: string;
  latest_file_id?: number;
  latest_file_name?: string;
  nexus_url?: string;
  status: ModUpdateStatus;
  message?: string;
  candidate_files?: NexusModFile[];
}

export interface RecentDownloadFile {
  name: string;
  path: string;
  size_bytes: number;
  modified_epoch_ms: number;
}

export interface InstallRuleMismatch {
  missing_from: string[];
  archive_top_level: string[];
}

export interface ArchiveInspection {
  sha256: string;
  top_level_entries: string[];
  suggested_install_rules: InstallRule[];
  suggested_ue4ss_requirement?: string | null;
  warnings: string[];
}

export type ApplyModUpdateOutcome =
  | { status: "applied"; draft: CuratorDraft }
  | { status: "layout_mismatch"; mismatch: InstallRuleMismatch };

export type ArmedCuratorDropTarget =
  | {
      kind: "update_row";
      mod_id: string;
      mod_name: string;
      target_file_id: number;
      target_version: string;
    }
  | {
      kind: "add_mod";
    };

export interface CuratorUpdateReport {
  total_mods: number;
  updates_available: number;
  up_to_date: number;
  skipped: number;
  errors: number;
  halted_by_rate_limit: boolean;
  rate_limits?: NexusRateLimits | null;
  results: ModUpdateResult[];
}

export interface ExportSquadPackRequest {
  export_dir: string;
  pack_version: string;
  tested_steam_build_id: string;
}

export interface ExportedConfigFile {
  mod_id: string;
  repo_path: string;
  target_rel_path: string;
  sha256: string;
}

export interface ExportSquadPackReport {
  export_dir: string;
  manifest_path: string;
  pack_version: string;
  tested_steam_build_id: string;
  exported_configs: ExportedConfigFile[];
  missing_local_configs: string[];
  fingerprinted_mods?: number;
  ue4ss_compatibility?: Ue4ssCompatibilityReport;
}

export interface PublishSquadPackRequest {
  pack_version: string;
  tested_steam_build_id: string;
  commit_message?: string | null;
}

export interface PublishSquadPackReport {
  owner: string;
  repo: string;
  branch: string;
  commit_sha: string;
  commit_url: string;
  pack_version: string;
  tested_steam_build_id: string;
  exported_configs: ExportedConfigFile[];
  missing_local_configs: string[];
  fingerprinted_mods: number;
  ue4ss_compatibility: Ue4ssCompatibilityReport;
}
