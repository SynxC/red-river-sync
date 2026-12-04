import type { ConfigPolicy } from "./manifest";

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

export interface SyncReport {
  pack_name: string;
  pack_version: string;
  vanilla_mode: boolean;
  missing_mods: MissingMod[];
  outdated_mods: OutdatedMod[];
  synced_mod_ids: string[];
  config_drifts: ConfigDrift[];
  merge_required: boolean;
  build_mismatch: BuildMismatch | null;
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
