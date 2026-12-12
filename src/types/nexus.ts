export const NXM_LINK_RECEIVED_EVENT = "nxm-link-received" as const;

export interface NexusRateLimits {
  daily_limit: number | null;
  daily_remaining: number | null;
  daily_reset: string | null;
  hourly_limit: number | null;
  hourly_remaining: number | null;
  hourly_reset: string | null;
}

export interface NexusUserValidation {
  user_id: number;
  key: string;
  name: string;
  is_premium: boolean;
  is_supporter: boolean;
  email?: string;
  profile_url?: string;
  rate_limits: NexusRateLimits;
}

export interface NexusDownloadLink {
  name: string;
  short_name: string;
  uri: string;
}

export interface NexusDownloadLinksResponse {
  links: NexusDownloadLink[];
  rate_limits: NexusRateLimits;
}

export interface NexusModFile {
  file_id: number;
  name: string;
  file_name: string;
  version: string;
  category_name?: string | null;
  uploaded_timestamp: number;
  size_kb: number;
}

export interface NexusModInfo {
  mod_id: number;
  game_domain: string;
  name: string;
  author: string;
  version: string;
  rate_limits: NexusRateLimits;
}

export interface NexusModLookupResult {
  info: NexusModInfo;
  files: NexusModFile[];
  rate_limits?: NexusRateLimits | null;
}

export interface NxmLink {
  game_domain: string;
  mod_id: number;
  file_id: number;
  key: string;
  expires: number;
  user_id: number;
}

export interface NxmHandlerSnapshot {
  default_description?: string;
  url_protocol?: string;
  command: string;
}

export interface NxmRegistrationState {
  enabled: boolean;
  previous_handler?: NxmHandlerSnapshot;
}

export type NxmProtocolStatus =
  | { state: "registered_to_self"; command: string }
  | { state: "registered_to_other"; command: string }
  | { state: "unregistered" };

export interface IntakeResult {
  mod_id: string;
  mod_name: string;
  version: string;
  sha256: string;
  archive_path: string;
  staged_dir: string;
  deployed_files: string[];
}
