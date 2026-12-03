export type LaunchWarningKind =
  | "missing_mods"
  | "outdated_mods"
  | "config_drift"
  | "merge_required"
  | "build_mismatch";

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
