import { nexusFilePageUrl } from "./tauri";
import type { ModEntry } from "../types";

export type ModTypeTag = "PAK" | "LOGIC" | "UE4SS" | "MERGE";

export function getModTypeTags(mod: ModEntry): ModTypeTag[] {
  const tags = new Set<ModTypeTag>();
  for (const rule of mod.install_rules) {
    if (rule.to === "paks_mods") tags.add("PAK");
    if (rule.to === "logic_mods") tags.add("LOGIC");
    if (rule.to === "ue4ss_mods") tags.add("UE4SS");
  }
  if (mod.requires_merge) {
    tags.add("MERGE");
  }
  return Array.from(tags);
}

export function modDependsOnUe4ss(mod: ModEntry): boolean {
  return mod.install_rules.some(
    (rule) => rule.to === "ue4ss_mods" || rule.to === "logic_mods",
  );
}

export function formatUe4ssRequirement(requirement: string): string {
  return requirement.replace(/>=/g, "≥").replace(/<=/g, "≤");
}

export function getModDownloadUrl(mod: ModEntry): string {
  if (mod.source.type === "nexus") {
    return nexusFilePageUrl(
      mod.source.game_domain,
      mod.source.mod_id,
      mod.source.file_id,
    );
  }
  return mod.source.url;
}
