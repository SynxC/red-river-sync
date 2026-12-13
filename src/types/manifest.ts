export const MANIFEST_SCHEMA_VERSION = 1 as const;

export type PakTarget = "paks_mods" | "logic_mods";

export type InstallTarget = PakTarget | "ue4ss_mods";

export type ConfigPolicy = "always_sync" | "seed_once";

export interface NexusSource {
  type: "nexus";
  game_domain: string;
  mod_id: number;
  file_id: number;
}

export interface DirectSource {
  type: "direct";
  url: string;
}

export type ModSource = NexusSource | DirectSource;

export interface Ue4ssSpec {
  version: string;
  source: DirectSource;
  sha256: string;
  settings_override?: string;
}

export interface IrrModMergerSpec {
  required: boolean;
  nexus_mod_id: number;
  nexus_file_id: number;
  version: string;
}

export interface InstallRule {
  from: string;
  to: InstallTarget;
  enable_in_mods_txt?: boolean;
}

export interface SyncedConfig {
  repo_path: string;
  target_rel_path: string;
  policy: ConfigPolicy;
  sha256: string;
}

export interface ExpectedFile {
  rel_path: string;
  sha256: string;
}

export interface ModEntry {
  id: string;
  name: string;
  author: string;
  version: string;
  enabled: boolean;
  optional?: boolean;
  load_order: number;
  requires_merge: boolean;
  source: ModSource;
  sha256: string;
  install_rules: InstallRule[];
  configs: SyncedConfig[];
  expected_files?: ExpectedFile[];
  ue4ss_requirement?: string;
}

export interface SquadPackManifest {
  schema_version: typeof MANIFEST_SCHEMA_VERSION;
  pack_name: string;
  pack_version: string;
  tested_steam_build_id: string;
  ue4ss: Ue4ssSpec;
  irr_mod_merger: IrrModMergerSpec;
  mods: ModEntry[];
}
