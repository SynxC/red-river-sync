import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  createCuratorDraft,
  defaultPublishCommitMessage,
  getGitHubPublishReadiness,
  isDraftPublishedOnRemote,
  isDraftStale,
  isPublishableGitHubUrl,
  nextModLoadOrder,
  parseNexusModUrl,
  resolveActiveManifest,
  slugifyModId,
  suggestNextPackVersion,
  summarizeDraftChanges,
  updateDraftModFlags,
} from "../src/lib/curatorDraft.ts";
import type { ModEntry, SquadPackManifest } from "../src/types/manifest.ts";

function makeMod(id: string, version = "1.0.0", fileId = 100): ModEntry {
  return {
    id,
    name: id,
    author: "Modder",
    version,
    enabled: true,
    load_order: 10,
    requires_merge: false,
    source: {
      type: "nexus",
      game_domain: "incursionredriver",
      mod_id: 42,
      file_id: fileId,
    },
    sha256: "a".repeat(64),
    install_rules: [{ from: ".", to: "paks_mods" }],
    configs: [],
  };
}

function makeManifest(
  packVersion = "1.0.0",
  mods: ModEntry[] = [makeMod("tactical-hud")],
): SquadPackManifest {
  return {
    schema_version: 1,
    pack_name: "Alpha Squad",
    pack_version: packVersion,
    tested_steam_build_id: "16500000",
    ue4ss: {
      version: "3.0.1",
      source: { type: "direct", url: "https://example.com/ue4ss.zip" },
      sha256: "b".repeat(64),
    },
    irr_mod_merger: {
      required: false,
      nexus_mod_id: 160,
      nexus_file_id: 1,
      version: "1.0.0",
    },
    mods,
  };
}

describe("Curator Draft helpers (C1)", () => {
  it("resolveActiveManifest returns draft manifest only when Curator Mode is on and draft exists", () => {
    const remote = makeManifest("1.0.0");
    const draft = createCuratorDraft(remote);
    draft.manifest.mods[0].version = "1.2.0";

    assert.equal(resolveActiveManifest(false, remote, draft), remote);
    assert.equal(resolveActiveManifest(true, remote, null), remote);
    assert.equal(resolveActiveManifest(true, remote, draft), draft.manifest);
    assert.equal(resolveActiveManifest(true, null, draft), draft.manifest);
    assert.equal(resolveActiveManifest(false, null, draft), null);
  });

  it("isDraftStale returns false when remote matches base_manifest", () => {
    const remote = makeManifest("1.0.0");
    const draft = createCuratorDraft(remote);
    assert.equal(isDraftStale(remote, draft), false);
    assert.equal(isDraftStale(null, draft), false);
    assert.equal(isDraftStale(remote, null), false);
  });

  it("isDraftStale detects when remote changed pack_version or mod entries", () => {
    const remote = makeManifest("1.0.0");
    const draft = createCuratorDraft(remote);

    const newerVersion = makeManifest("1.0.1");
    assert.equal(isDraftStale(newerVersion, draft), true);

    const modifiedMod = makeManifest("1.0.0", [makeMod("tactical-hud", "1.0.1", 101)]);
    assert.equal(isDraftStale(modifiedMod, draft), true);
  });

  it("isDraftStale ignores remote change when it matches exported_pack_version", () => {
    const remote = makeManifest("1.0.0");
    const draft = createCuratorDraft(remote);
    draft.exported_pack_version = "1.1.0";

    const publishedRemote = makeManifest("1.1.0", [makeMod("tactical-hud", "2.0.0", 200)]);
    assert.equal(isDraftStale(publishedRemote, draft), false);
    assert.equal(isDraftPublishedOnRemote(publishedRemote, draft), true);

    const otherRemote = makeManifest("1.2.0");
    assert.equal(isDraftStale(otherRemote, draft), true);
    assert.equal(isDraftPublishedOnRemote(otherRemote, draft), false);
  });
});

describe("Nexus URL parsing & Add-Mod helpers (C3)", () => {
  it("parses standard Nexus mod URLs with and without file_id", () => {
    assert.deepEqual(
      parseNexusModUrl("https://www.nexusmods.com/incursionredriver/mods/250"),
      { game_domain: "incursionredriver", mod_id: 250 },
    );

    assert.deepEqual(
      parseNexusModUrl(
        "https://nexusmods.com/incursionredriver/mods/250?tab=files&file_id=999",
      ),
      { game_domain: "incursionredriver", mod_id: 250, file_id: 999 },
    );

    assert.deepEqual(
      parseNexusModUrl(
        "  https://www.nexusmods.com/incursionredriver/mods/42/?tab=description  ",
      ),
      { game_domain: "incursionredriver", mod_id: 42 },
    );
  });

  it("rejects invalid or non-Nexus URLs", () => {
    assert.equal(parseNexusModUrl(""), null);
    assert.equal(parseNexusModUrl("not a url"), null);
    assert.equal(
      parseNexusModUrl("https://example.com/incursionredriver/mods/250"),
      null,
    );
    assert.equal(
      parseNexusModUrl("https://www.nexusmods.com/incursionredriver/mods/abc"),
      null,
    );
    assert.equal(
      parseNexusModUrl("https://www.nexusmods.com/incursionredriver/mods/0"),
      null,
    );
  });

  it("slugifies mod names and computes next load order", () => {
    assert.equal(slugifyModId("ShowMeTheKeys"), "showmethekeys");
    assert.equal(slugifyModId("  Drugs Plus (v3)! "), "drugs-plus-v3");
    assert.equal(nextModLoadOrder(null), 10);
    assert.equal(nextModLoadOrder(makeManifest("1.0.0")), 20);
  });
});

describe("Draft pre-export summary & version bump (C4)", () => {
  it("summarizeDraftChanges reports updated mods, added mods, and Synced Config count", () => {
    const baseMod = makeMod("drugs-plus", "3.0.0", 769);
    baseMod.configs = [
      {
        repo_path: "configs/drugs.ini",
        target_rel_path: "Content/Paks/~mods/drugs.ini",
        policy: "always_sync",
        sha256: "c".repeat(64),
      },
    ];
    const unchangedMod = makeMod("tactical-hud", "1.0.0", 100);
    const base = makeManifest("1.0.0", [baseMod, unchangedMod]);

    const draft = createCuratorDraft(base);
    draft.manifest.mods[0].version = "4.0.0";
    draft.manifest.mods[0].source = {
      type: "nexus",
      game_domain: "incursionredriver",
      mod_id: 42,
      file_id: 810,
    };
    draft.manifest.mods[0].sha256 = "d".repeat(64);
    draft.manifest.mods.push(makeMod("show-me-the-keys", "1.2.0", 999));

    const summary = summarizeDraftChanges(draft.base_manifest, draft.manifest);
    assert.deepEqual(summary.updated, [
      {
        mod_id: "drugs-plus",
        name: "drugs-plus",
        old_version: "3.0.0",
        new_version: "4.0.0",
        old_file_id: 769,
        new_file_id: 810,
      },
    ]);
    assert.deepEqual(summary.added, [
      {
        mod_id: "show-me-the-keys",
        name: "show-me-the-keys",
        version: "1.2.0",
        file_id: 999,
      },
    ]);
    assert.equal(summary.syncedConfigCount, 1);
  });

  it("suggestNextPackVersion bumps minor when mods were added and patch otherwise", () => {
    assert.equal(suggestNextPackVersion("1.0.0", false), "1.0.1");
    assert.equal(suggestNextPackVersion("1.0.0", true), "1.1.0");
    assert.equal(suggestNextPackVersion("v2.3.4", false), "v2.3.5");
    assert.equal(suggestNextPackVersion("v2.3.4", true), "v2.4.0");
    assert.equal(suggestNextPackVersion("custom-tag", true), "custom-tag");
  });
});

describe("GitHub Publish helpers (R4)", () => {
  it("defaultPublishCommitMessage formats pack versions without double-v prefixes", () => {
    assert.equal(
      defaultPublishCommitMessage("1.2.0"),
      "Publish Squad Pack v1.2.0",
    );
    assert.equal(
      defaultPublishCommitMessage("v1.2.0"),
      "Publish Squad Pack v1.2.0",
    );
    assert.equal(
      defaultPublishCommitMessage("  V2.0.1  "),
      "Publish Squad Pack v2.0.1",
    );
    assert.equal(defaultPublishCommitMessage("   "), "Publish Squad Pack");
  });

  it("isPublishableGitHubUrl accepts github.com and raw.githubusercontent.com repo URLs only", () => {
    assert.equal(isPublishableGitHubUrl("https://github.com/squad/pack"), true);
    assert.equal(
      isPublishableGitHubUrl("https://github.com/squad/pack/tree/main"),
      true,
    );
    assert.equal(
      isPublishableGitHubUrl(
        "https://github.com/squad/pack/blob/release/manifest.json",
      ),
      true,
    );
    assert.equal(
      isPublishableGitHubUrl(
        "https://raw.githubusercontent.com/squad/pack/main/manifest.json",
      ),
      true,
    );

    assert.equal(isPublishableGitHubUrl(null), false);
    assert.equal(isPublishableGitHubUrl(""), false);
    assert.equal(isPublishableGitHubUrl("sandbox://demo-pack"), false);
    assert.equal(isPublishableGitHubUrl("https://example.com/squad/pack"), false);
    assert.equal(isPublishableGitHubUrl("https://github.com/only-owner"), false);
    assert.equal(
      isPublishableGitHubUrl("https://github.com/squad/pack/issues/1"),
      false,
    );
    assert.equal(
      isPublishableGitHubUrl("https://raw.githubusercontent.com/squad/pack"),
      false,
    );
  });

  it("getGitHubPublishReadiness enforces PAT, URL, version, build ID, and U3 compatibility", () => {
    const base = {
      hasManifest: true,
      squadPackUrl: "https://github.com/squad/pack",
      githubPat: "github_pat_123",
      packVersion: "1.2.0",
      testedSteamBuildId: "19001234",
      hasUe4ssIncompatible: false,
      busy: false,
    };

    assert.deepEqual(getGitHubPublishReadiness(base), {
      canPublish: true,
      reason: null,
      needsSettings: false,
    });

    const missingUrl = getGitHubPublishReadiness({
      ...base,
      squadPackUrl: "  ",
    });
    assert.equal(missingUrl.canPublish, false);
    assert.equal(missingUrl.needsSettings, true);

    const invalidUrl = getGitHubPublishReadiness({
      ...base,
      squadPackUrl: "https://example.com/squad/pack",
    });
    assert.equal(invalidUrl.canPublish, false);
    assert.equal(invalidUrl.needsSettings, true);

    const missingPat = getGitHubPublishReadiness({ ...base, githubPat: "  " });
    assert.equal(missingPat.canPublish, false);
    assert.equal(missingPat.needsSettings, true);
    assert.match(missingPat.reason ?? "", /Contents: Read & Write/);

    const incompatible = getGitHubPublishReadiness({
      ...base,
      hasUe4ssIncompatible: true,
    });
    assert.equal(incompatible.canPublish, false);
    assert.equal(incompatible.needsSettings, false);
    assert.match(incompatible.reason ?? "", /UE4SS/i);

    const sandbox = getGitHubPublishReadiness({
      ...base,
      squadPackUrl: "sandbox://demo-pack",
    });
    assert.equal(sandbox.canPublish, false);
    assert.equal(sandbox.needsSettings, true);
    assert.match(sandbox.reason ?? "", /Sandbox/i);

    const emptyVersion = getGitHubPublishReadiness({
      ...base,
      packVersion: " ",
    });
    assert.equal(emptyVersion.canPublish, false);
    assert.equal(emptyVersion.needsSettings, false);

    const emptyBuildId = getGitHubPublishReadiness({
      ...base,
      testedSteamBuildId: " ",
    });
    assert.equal(emptyBuildId.canPublish, false);
    assert.equal(emptyBuildId.needsSettings, false);

    const busy = getGitHubPublishReadiness({ ...base, busy: true });
    assert.equal(busy.canPublish, false);
    assert.equal(busy.needsSettings, false);
  });
});

describe("Curator Draft Mod Flag Toggles (R5)", () => {
  it("updateDraftModFlags toggles enabled and optional cleanly and clears exported_pack_version", () => {
    const base = makeManifest("1.0.0", [
      makeMod("mod-a", "1.0.0", 101),
      makeMod("mod-b", "1.0.0", 102),
    ]);
    const draft = {
      ...createCuratorDraft(base),
      exported_pack_version: "1.0.1",
    };

    const disabledDraft = updateDraftModFlags(draft, "mod-a", {
      enabled: false,
    });
    assert.equal(disabledDraft.exported_pack_version, undefined);
    assert.equal(disabledDraft.manifest.mods[0].enabled, false);
    assert.equal(disabledDraft.manifest.mods[1].enabled, true);

    const optionalDraft = updateDraftModFlags(disabledDraft, "mod-b", {
      optional: true,
    });
    assert.equal(optionalDraft.manifest.mods[1].optional, true);

    const summary = summarizeDraftChanges(base, optionalDraft.manifest);
    assert.deepEqual(summary.toggled, [
      {
        mod_id: "mod-a",
        name: "mod-a",
        enabled_changed: { from: true, to: false },
      },
      {
        mod_id: "mod-b",
        name: "mod-b",
        optional_changed: { from: false, to: true },
      },
    ]);

    // Toggling optional back to false omits the key (matches Rust skip_serializing_if)
    const revertedOptional = updateDraftModFlags(optionalDraft, "mod-b", {
      optional: false,
    });
    assert.equal("optional" in revertedOptional.manifest.mods[1], false);
    const revertedSummary = summarizeDraftChanges(
      base,
      revertedOptional.manifest,
    );
    assert.equal(revertedSummary.toggled.length, 1);
    assert.equal(revertedSummary.toggled[0].mod_id, "mod-a");
  });
});
