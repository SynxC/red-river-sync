export type LaunchWarningKind =
  | "missing_mods"
  | "outdated_mods"
  | "required_mods_disabled"
  | "config_drift"
  | "merge_required"
  | "build_mismatch"
  | "ue4ss_missing"
  | "ue4ss_outdated"
  | "ue4ss_incompatible";

export interface LaunchWarning {
  kind: LaunchWarningKind;
  title: string;
  detail: string;
}

export interface LaunchPreflightReport {
  can_launch_cleanly: boolean;
  vanilla_mode: boolean;
  launch_url: string;
  warnings: LaunchWarning[];
}

export interface LaunchGameResult {
  launch_url: string;
  simulated: boolean;
  message: string;
}
