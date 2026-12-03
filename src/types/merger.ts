export const IRR_MOD_MERGER_MOD_ID = "irr-mod-merger" as const;
export const MERGED_PAK_BASENAME = "pakchunk999-irrmm_P" as const;

export type DotnetDetectionSource =
  | "dotnet_cli"
  | "runtime_dir"
  | "windows"
  | "mock";

export interface DotnetRuntimeStatus {
  installed: boolean;
  detected_versions: string[];
  source?: DotnetDetectionSource;
}

export interface MergeRunReport {
  output_files: string[];
  merge_fingerprint: string | null;
  exit_code: number | null;
}
