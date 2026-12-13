import type { SquadPackManifest } from "./manifest";
import type { NxmProtocolStatus, NxmRegistrationState } from "./nexus";
import type { SyncReport } from "./sync";

export const SETTINGS_SCHEMA_VERSION = 1 as const;

export interface PlatformInfo {
  os: string;
  is_mock_sandbox: boolean;
}

export interface AppSettings {
  schema_version: number;
  game_path_override?: string | null;
  nexus_api_key?: string | null;
  squad_pack_url?: string | null;
  github_pat?: string | null;
  irr_mod_merger_path?: string | null;
  downloads_dir_override?: string | null;
  curator_mode: boolean;
  nxm_registration: NxmRegistrationState;
}

export interface GameInstall {
  game_root: string;
  project_dir: string;
  paks_dir: string;
  mods_dir: string;
  logic_mods_dir: string;
  ue4ss_dir: string;
  steam_build_id: string | null;
}

export interface DeployedMod {
  version: string;
  sha256: string;
}

export interface SquadPackSyncSnapshot {
  manifest: SquadPackManifest;
  report: SyncReport;
  installed_mods: Record<string, DeployedMod>;
  locally_disabled_mods: string[];
  expected_merge_fingerprint: string | null;
}

export interface ConfigSyncReport {
  synced_paths: string[];
  skipped_paths: string[];
  report: SyncReport;
}

export interface QuarantineReport {
  backup_dir: string;
  quarantined_files: string[];
}

export type KnownDirectoryTarget =
  | "game_root"
  | "paks"
  | "paks_mods"
  | "ue4ss_mods"
  | "quarantine";

export interface DirectoryStatus {
  game_root: string | null;
  game_root_exists: boolean;
  paks_dir: string | null;
  paks_dir_exists: boolean;
  mods_dir: string | null;
  mods_dir_exists: boolean;
  ue4ss_mods_dir: string | null;
  ue4ss_mods_dir_exists: boolean;
  quarantine_dir: string;
  quarantine_dir_exists: boolean;
  quarantined_files: string[];
}

export interface VanillaReport {
  vanilla_mode: boolean;
  files_affected: string[];
}

export interface ClearArchiveCacheReport {
  removed_files: number;
  freed_bytes: number;
}

export interface ResetModTrackingReport {
  removed_ledger: boolean;
  removed_staged_files: number;
  freed_bytes: number;
}

export interface NxmRegistrationResult {
  registration: NxmRegistrationState;
  status: NxmProtocolStatus;
}

export type Ue4ssModSource = "mods_txt" | "enabled_txt" | "folder_only";

export interface ModsTxtEntry {
  name: string;
  enabled: boolean;
  source?: Ue4ssModSource;
}

export interface ModsTxtSnapshot {
  path: string;
  entries: ModsTxtEntry[];
}

export type AppUpdateCheckResult =
  | {
      status: "up_to_date";
      current_version: string;
    }
  | {
      status: "update_available";
      current_version: string;
      version: string;
      date: string | null;
      body: string | null;
    }
  | {
      status: "unconfigured";
      current_version: string;
      reason: string;
    };
