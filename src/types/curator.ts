import type { NexusRateLimits } from "./nexus";
import type { Ue4ssCompatibilityReport } from "./sync";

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
}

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
