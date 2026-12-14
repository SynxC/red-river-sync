import type { CuratorDraft } from "../types/curator";
import type { SquadPackManifest } from "../types/manifest";

/**
 * Resolves the active Squad Pack manifest for the application store.
 * When Curator Mode is enabled and a Curator Draft exists, the draft's manifest
 * is active across every command (sync diff, configs, merger, Downloads watcher,
 * launch pre-flight). Otherwise, the remote manifest is used.
 */
export function resolveActiveManifest(
  curatorMode: boolean,
  remoteManifest: SquadPackManifest | null,
  draft: CuratorDraft | null,
): SquadPackManifest | null {
  if (curatorMode && draft) {
    return draft.manifest;
  }
  return remoteManifest;
}

/**
 * Creates a fresh Curator Draft lazily from the current remote Squad Pack manifest.
 */
export function createCuratorDraft(
  remoteManifest: SquadPackManifest,
): CuratorDraft {
  const cloned = structuredClone(remoteManifest);
  return {
    base_pack_version: remoteManifest.pack_version,
    base_manifest: structuredClone(remoteManifest),
    manifest: cloned,
    updated_mod_ids: [],
    added_mod_ids: [],
  };
}

function canonicalize(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(canonicalize);
  }
  if (value !== null && typeof value === "object") {
    const obj = value as Record<string, unknown>;
    const sorted: Record<string, unknown> = {};
    for (const key of Object.keys(obj).sort()) {
      const v = obj[key];
      if (v !== undefined) {
        sorted[key] = canonicalize(v);
      }
    }
    return sorted;
  }
  return value;
}

export function manifestsEqual(
  a: SquadPackManifest,
  b: SquadPackManifest,
): boolean {
  return JSON.stringify(canonicalize(a)) === JSON.stringify(canonicalize(b));
}

/**
 * Returns `true` when the remote Squad Pack manifest has changed since the
 * Curator Draft was started, excluding the Curator's own published export
 * (`draft.exported_pack_version === remoteManifest.pack_version`).
 */
export function isDraftStale(
  remoteManifest: SquadPackManifest | null,
  draft: CuratorDraft | null,
): boolean {
  if (!remoteManifest || !draft) {
    return false;
  }
  if (
    draft.exported_pack_version &&
    remoteManifest.pack_version === draft.exported_pack_version
  ) {
    return false;
  }
  return !manifestsEqual(remoteManifest, draft.base_manifest);
}

/**
 * Returns `true` when the remote Squad Pack now matches the version the Curator
 * previously exported from this draft, meaning the draft can be auto-cleared.
 */
export function isDraftPublishedOnRemote(
  remoteManifest: SquadPackManifest | null,
  draft: CuratorDraft | null,
): boolean {
  if (!remoteManifest || !draft?.exported_pack_version) {
    return false;
  }
  return remoteManifest.pack_version === draft.exported_pack_version;
}

export interface ParsedNexusModUrl {
  game_domain: string;
  mod_id: number;
  file_id?: number;
}

/**
 * Parses a Nexus Mods URL such as:
 * `https://www.nexusmods.com/incursionredriver/mods/250`
 * or `https://www.nexusmods.com/incursionredriver/mods/250?tab=files&file_id=999`
 */
export function parseNexusModUrl(rawUrl: string): ParsedNexusModUrl | null {
  const trimmed = rawUrl.trim();
  if (!trimmed) return null;

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }

  const host = parsed.hostname.toLowerCase();
  if (host !== "nexusmods.com" && host !== "www.nexusmods.com") {
    return null;
  }

  const segments = parsed.pathname.split("/").filter(Boolean);
  // Expected: /{game_domain}/mods/{mod_id}
  if (segments.length < 3 || segments[1].toLowerCase() !== "mods") {
    return null;
  }

  const game_domain = segments[0].trim();
  if (!game_domain || !/^[a-z0-9_-]+$/i.test(game_domain)) {
    return null;
  }

  if (!/^\d+$/.test(segments[2])) {
    return null;
  }
  const mod_id = Number.parseInt(segments[2], 10);
  if (!Number.isSafeInteger(mod_id) || mod_id <= 0) {
    return null;
  }

  const rawFileId = parsed.searchParams.get("file_id");
  let file_id: number | undefined;
  if (rawFileId && /^\d+$/.test(rawFileId)) {
    const n = Number.parseInt(rawFileId, 10);
    if (Number.isSafeInteger(n) && n > 0) {
      file_id = n;
    }
  }

  return file_id !== undefined
    ? { game_domain, mod_id, file_id }
    : { game_domain, mod_id };
}

/**
 * Converts a mod display name into a clean lowercase slug suitable for `ModEntry.id`.
 */
export function slugifyModId(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

/**
 * Computes the default `load_order` for a newly added Mod Entry (current max + 10).
 */
export function nextModLoadOrder(manifest: SquadPackManifest | null): number {
  if (!manifest || manifest.mods.length === 0) return 10;
  const maxOrder = manifest.mods.reduce(
    (max, mod) => (mod.load_order > max ? mod.load_order : max),
    0,
  );
  return maxOrder + 10;
}

export interface DraftUpdatedModSummary {
  mod_id: string;
  name: string;
  old_version: string;
  new_version: string;
  old_file_id?: number;
  new_file_id?: number;
}

export interface DraftAddedModSummary {
  mod_id: string;
  name: string;
  version: string;
  file_id?: number;
}

export interface DraftToggledModSummary {
  mod_id: string;
  name: string;
  enabled_changed?: { from: boolean; to: boolean };
  optional_changed?: { from: boolean; to: boolean };
}

export interface DraftChangesSummary {
  updated: DraftUpdatedModSummary[];
  added: DraftAddedModSummary[];
  toggled: DraftToggledModSummary[];
  syncedConfigCount: number;
}

/**
 * Returns a new Curator Draft with a Mod Entry's pack-wide `enabled` and/or
 * `optional` flags updated cleanly (omitting `optional` when `false` to match
 * Rust's `skip_serializing_if` serialization).
 */
export function updateDraftModFlags(
  draft: CuratorDraft,
  modId: string,
  patch: { enabled?: boolean; optional?: boolean },
): CuratorDraft {
  const nextDraft = structuredClone(draft);
  let mutated = false;
  nextDraft.manifest.mods = nextDraft.manifest.mods.map((mod) => {
    if (mod.id !== modId) return mod;
    const nextMod = { ...mod };
    if (patch.enabled !== undefined && nextMod.enabled !== patch.enabled) {
      nextMod.enabled = patch.enabled;
      mutated = true;
    }
    if (patch.optional !== undefined) {
      const currentOpt = Boolean(nextMod.optional);
      if (currentOpt !== patch.optional) {
        mutated = true;
      }
      if (patch.optional) {
        nextMod.optional = true;
      } else {
        delete nextMod.optional;
      }
    }
    return nextMod;
  });
  if (mutated) {
    delete nextDraft.exported_pack_version;
  }
  return nextDraft;
}

/**
 * Summarizes the differences between `baseManifest` and `draftManifest`
 * for the pre-export preview in Curator View (C4).
 */
export function summarizeDraftChanges(
  baseManifest: SquadPackManifest,
  draftManifest: SquadPackManifest,
): DraftChangesSummary {
  const baseById = new Map(baseManifest.mods.map((m) => [m.id, m]));
  const updated: DraftUpdatedModSummary[] = [];
  const added: DraftAddedModSummary[] = [];
  const toggled: DraftToggledModSummary[] = [];

  for (const mod of draftManifest.mods) {
    const base = baseById.get(mod.id);
    const newFileId =
      mod.source.type === "nexus" ? mod.source.file_id : undefined;

    if (!base) {
      added.push({
        mod_id: mod.id,
        name: mod.name,
        version: mod.version,
        file_id: newFileId,
      });
      continue;
    }

    const oldFileId =
      base.source.type === "nexus" ? base.source.file_id : undefined;
    if (
      base.version !== mod.version ||
      oldFileId !== newFileId ||
      base.sha256.toLowerCase() !== mod.sha256.toLowerCase()
    ) {
      updated.push({
        mod_id: mod.id,
        name: mod.name,
        old_version: base.version,
        new_version: mod.version,
        old_file_id: oldFileId,
        new_file_id: newFileId,
      });
    }

    const enabledChanged = base.enabled !== mod.enabled;
    const baseOptional = Boolean(base.optional);
    const draftOptional = Boolean(mod.optional);
    const optionalChanged = baseOptional !== draftOptional;
    if (enabledChanged || optionalChanged) {
      toggled.push({
        mod_id: mod.id,
        name: mod.name,
        ...(enabledChanged
          ? { enabled_changed: { from: base.enabled, to: mod.enabled } }
          : {}),
        ...(optionalChanged
          ? { optional_changed: { from: baseOptional, to: draftOptional } }
          : {}),
      });
    }
  }

  const syncedConfigCount = draftManifest.mods.reduce(
    (acc, mod) => acc + mod.configs.length,
    0,
  );

  return { updated, added, toggled, syncedConfigCount };
}

/**
 * Suggests the next Squad Pack version from `basePackVersion`:
 * bumps minor (`X.(Y+1).0`) if any mod was added, or patch (`X.Y.(Z+1)`) otherwise.
 */
export function suggestNextPackVersion(
  basePackVersion: string,
  hasAddedMods: boolean,
): string {
  const trimmed = basePackVersion.trim();
  const match = /^(v?)(\d+)\.(\d+)\.(\d+)(.*)$/.exec(trimmed);
  if (!match) {
    return trimmed;
  }
  const [, prefix, majorStr, minorStr, patchStr] = match;
  const major = Number.parseInt(majorStr, 10);
  const minor = Number.parseInt(minorStr, 10);
  const patch = Number.parseInt(patchStr, 10);
  if (hasAddedMods) {
    return `${prefix}${major}.${minor + 1}.0`;
  }
  return `${prefix}${major}.${minor}.${patch + 1}`;
}

/**
 * Formats the default GitHub commit message for publishing a Squad Pack version.
 */
export function defaultPublishCommitMessage(packVersion: string): string {
  const trimmed = packVersion.trim();
  if (!trimmed) {
    return "Publish Squad Pack";
  }
  const stripped = trimmed.replace(/^v/i, "");
  return `Publish Squad Pack v${stripped}`;
}

/**
 * Returns `true` when `rawUrl` points at a `github.com` or
 * `raw.githubusercontent.com` repository URL supported by direct publishing.
 */
export function isPublishableGitHubUrl(
  rawUrl: string | null | undefined,
): boolean {
  const trimmed = rawUrl?.trim() ?? "";
  if (!trimmed) return false;

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return false;
  }

  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return false;
  }

  const host = parsed.hostname.toLowerCase();
  const segments = parsed.pathname.split("/").filter(Boolean);
  const validSeg = (s: string | undefined): boolean =>
    Boolean(s) && s !== "." && s !== ".." && !/\s/.test(s!);

  if (host === "github.com") {
    if (segments.length < 2) return false;
    const owner = segments[0];
    const repo = segments[1].replace(/\.git$/i, "");
    if (!validSeg(owner) || !validSeg(repo)) return false;
    if (segments.length === 2) return true;
    if (segments[2] === "tree" || segments[2] === "blob") {
      return validSeg(segments[3]);
    }
    return false;
  }

  if (host === "raw.githubusercontent.com") {
    if (segments.length < 3) return false;
    const owner = segments[0];
    const repo = segments[1].replace(/\.git$/i, "");
    if (!validSeg(owner) || !validSeg(repo)) return false;
    if (segments[2] === "refs" && segments[3] === "heads") {
      return validSeg(segments[4]);
    }
    return validSeg(segments[2]);
  }

  return false;
}

export interface GitHubPublishReadinessInput {
  hasManifest: boolean;
  squadPackUrl?: string | null;
  githubPat?: string | null;
  packVersion: string;
  testedSteamBuildId: string;
  hasUe4ssIncompatible: boolean;
  busy: boolean;
}

export interface GitHubPublishReadiness {
  canPublish: boolean;
  reason: string | null;
  needsSettings: boolean;
}

/**
 * Evaluates whether the Curator can trigger a one-click GitHub publish right now
 * and returns a clear user-facing reason when disabled.
 */
export function getGitHubPublishReadiness(
  input: GitHubPublishReadinessInput,
): GitHubPublishReadiness {
  if (!input.hasManifest) {
    return {
      canPublish: false,
      reason: "Load a Squad Pack manifest first.",
      needsSettings: false,
    };
  }
  if (input.busy) {
    return {
      canPublish: false,
      reason: "Wait for the current export or publish to finish.",
      needsSettings: false,
    };
  }
  if (input.hasUe4ssIncompatible) {
    return {
      canPublish: false,
      reason:
        "Resolve incompatible UE4SS Requirements before publishing to GitHub.",
      needsSettings: false,
    };
  }
  const url = input.squadPackUrl?.trim() ?? "";
  if (!url) {
    return {
      canPublish: false,
      reason:
        "Configure a GitHub Squad Pack URL in Settings to publish directly.",
      needsSettings: true,
    };
  }
  if (url === "sandbox://demo-pack") {
    return {
      canPublish: false,
      reason:
        "Direct GitHub publish is disabled for the local Dev Sandbox pack.",
      needsSettings: true,
    };
  }
  if (!isPublishableGitHubUrl(url)) {
    return {
      canPublish: false,
      reason:
        "Squad Pack URL must be a valid github.com or raw.githubusercontent.com repository URL.",
      needsSettings: true,
    };
  }
  if (!input.githubPat?.trim()) {
    return {
      canPublish: false,
      reason:
        "Add a GitHub PAT with fine-grained 'Contents: Read & Write' permission in Settings.",
      needsSettings: true,
    };
  }
  if (!input.packVersion.trim()) {
    return {
      canPublish: false,
      reason: "Enter a Pack Version before publishing.",
      needsSettings: false,
    };
  }
  if (!input.testedSteamBuildId.trim()) {
    return {
      canPublish: false,
      reason: "Enter a Tested Steam Build ID before publishing.",
      needsSettings: false,
    };
  }

  return { canPublish: true, reason: null, needsSettings: false };
}
