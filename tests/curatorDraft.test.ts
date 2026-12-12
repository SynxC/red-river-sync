import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  createCuratorDraft,
  isDraftPublishedOnRemote,
  isDraftStale,
  nextModLoadOrder,
  parseNexusModUrl,
  resolveActiveManifest,
  slugifyModId,
  suggestNextPackVersion,
  summarizeDraftChanges,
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
