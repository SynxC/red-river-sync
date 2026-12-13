import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  applyLocalArchiveIntake,
  buildUpdateQueue,
  cancelUpdateQueueState,
  completeQueueItem,
  failQueueItem,
  getQueueProgress,
  markQueueItemIngesting,
  skipActiveQueueItem,
} from "../src/lib/updateQueue.ts";
import type { ModEntry, SquadPackManifest } from "../src/types/manifest.ts";
import type { LocalArchiveIntakeReport, SyncReport } from "../src/types/sync.ts";

function makeMod(overrides: Partial<ModEntry> & Pick<ModEntry, "id" | "load_order">): ModEntry {
  return {
    name: overrides.id,
    author: "Modder",
    version: "1.0.0",
    enabled: true,
    requires_merge: false,
    source: {
      type: "nexus",
      game_domain: "incursionredriver",
      mod_id: 100 + overrides.load_order,
      file_id: 200 + overrides.load_order,
    },
    sha256: overrides.id.padEnd(64, "a").slice(0, 64),
    install_rules: [{ from: "paks", to: "paks_mods" }],
    configs: [],
    ...overrides,
  };
}

function makeManifest(mods: ModEntry[]): SquadPackManifest {
  return {
    schema_version: 1,
    pack_name: "Alpha Squad",
    pack_version: "1.0.0",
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

function makeReport(missingIds: string[], outdatedIds: string[]): SyncReport {
  return {
    pack_name: "Alpha Squad",
    pack_version: "1.0.0",
    vanilla_mode: false,
    missing_mods: missingIds.map((mod_id) => ({
      mod_id,
      name: mod_id,
      expected_version: "1.0.0",
      expected_sha256: "a".repeat(64),
    })),
    outdated_mods: outdatedIds.map((mod_id) => ({
      mod_id,
      name: mod_id,
      installed_version: "0.9.0",
      expected_version: "1.0.0",
      installed_sha256: "0".repeat(64),
      expected_sha256: "a".repeat(64),
    })),
    synced_mod_ids: [],
    locally_disabled_required_mods: [],
    locally_disabled_optional_mods: [],
    disabled_mods_to_clean: [],
    config_drifts: [],
    merge_required: false,
    build_mismatch: null,
    ue4ss_status: {
      status: "synced",
      version: "3.0.1",
      sha256: "b".repeat(64),
    },
    ue4ss_compatibility: {
      pinned_ue4ss_version: "3.0.1",
      entries: [],
      has_incompatible: false,
      has_warnings: false,
    },
    is_clean: false,
  };
}

describe("Update Queue reducer", () => {
  it("builds queue from missing + outdated enabled Nexus Mod Entries sorted by load_order", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-c", load_order: 30 }),
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-disabled", load_order: 5, enabled: false }),
      makeMod({
        id: "mod-direct",
        load_order: 15,
        source: { type: "direct", url: "https://example.com/direct.zip" },
      }),
      makeMod({ id: "mod-b", load_order: 20 }),
      makeMod({ id: "mod-synced", load_order: 1 }),
      makeMod({ id: "mod-local-off", load_order: 25, optional: true }),
    ]);
    const report = makeReport(["mod-c", "mod-disabled", "mod-direct"], ["mod-a", "mod-b"]);
    report.locally_disabled_optional_mods = ["mod-local-off"];

    const queue = buildUpdateQueue(manifest, report);
    assert.ok(queue, "expected a non-null Update Queue");
    if (!queue) return;
    assert.deepEqual(
      queue.items.map((item) => [item.mod_id, item.status]),
      [
        ["mod-a", "awaiting_download"],
        ["mod-b", "waiting"],
        ["mod-c", "waiting"],
      ],
    );
    assert.equal(queue.active_index, 0);
  });

  it("builds a single-mod Update Queue when onlyModId is provided", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
    ]);
    const report = makeReport(["mod-a", "mod-b"], []);

    const queue = buildUpdateQueue(manifest, report, "mod-b");
    assert.ok(queue);
    if (!queue) return;
    assert.deepEqual(queue.items, [{ mod_id: "mod-b", status: "awaiting_download" }]);
    assert.equal(queue.active_index, 0);
  });

  it("returns null when no eligible Nexus Mod Entries need attention", () => {
    const manifest = makeManifest([
      makeMod({
        id: "mod-direct",
        load_order: 10,
        source: { type: "direct", url: "https://example.com/direct.zip" },
      }),
    ]);
    const report = makeReport(["mod-direct"], []);
    assert.equal(buildUpdateQueue(manifest, report), null);
  });

  it("matches out-of-order archives by SHA-256 and advances cleanly when active item finishes", () => {
    const shaA = "1".repeat(64);
    const shaB = "2".repeat(64);
    const shaC = "3".repeat(64);
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10, sha256: shaA }),
      makeMod({ id: "mod-b", load_order: 20, sha256: shaB }),
      makeMod({ id: "mod-c", load_order: 30, sha256: shaC }),
    ]);
    const report = makeReport(["mod-a", "mod-b", "mod-c"], []);
    let queue = buildUpdateQueue(manifest, report)!;

    // Completing mod-c out of order keeps mod-a active without auto-opening a new page yet
    queue = markQueueItemIngesting(queue, "mod-c");
    assert.equal(queue.items[2].status, "ingesting");

    const step1 = completeQueueItem(queue, "mod-c");
    queue = step1.queue;
    assert.equal(step1.nextModToOpen, null);
    assert.equal(step1.finished, false);
    assert.equal(queue.active_index, 0);
    assert.equal(queue.items[0].status, "awaiting_download");
    assert.equal(queue.items[2].status, "done");

    // Completing active mod-a advances to mod-b (skipping already-done mod-c later)
    const step2 = completeQueueItem(queue, "mod-a");
    queue = step2.queue;
    assert.equal(step2.nextModToOpen, "mod-b");
    assert.equal(step2.finished, false);
    assert.equal(queue.active_index, 1);
    assert.equal(queue.items[1].status, "awaiting_download");

    // Completing mod-b finishes the queue since mod-c is already done
    const step3 = completeQueueItem(queue, "mod-b");
    queue = step3.queue;
    assert.equal(step3.nextModToOpen, null);
    assert.equal(step3.finished, true);
    assert.equal(queue.active_index, null);
    assert.deepEqual(getQueueProgress(queue), {
      done: 3,
      settled: 3,
      total: 3,
      isFinished: true,
    });
  });

  it("handles skip and archive failure by marking status and advancing to the next waiting item", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
      makeMod({ id: "mod-c", load_order: 30 }),
    ]);
    const report = makeReport(["mod-a", "mod-b", "mod-c"], []);
    let queue = buildUpdateQueue(manifest, report)!;

    // Skip mod-a -> opens mod-b
    const afterSkip = skipActiveQueueItem(queue);
    queue = afterSkip.queue;
    assert.equal(queue.items[0].status, "skipped");
    assert.equal(afterSkip.nextModToOpen, "mod-b");
    assert.equal(queue.active_index, 1);
    assert.equal(queue.items[1].status, "awaiting_download");

    // Fail mod-b (e.g. corrupt archive) -> records error and advances to mod-c
    const afterFail = failQueueItem(queue, "mod-b", "corrupt zip archive");
    queue = afterFail.queue;
    assert.equal(queue.items[1].status, "failed");
    assert.equal(queue.items[1].error, "corrupt zip archive");
    assert.equal(afterFail.nextModToOpen, "mod-c");
    assert.equal(afterFail.finished, false);
    assert.equal(queue.active_index, 2);

    // Complete mod-c via drag-and-drop -> finishes queue
    const afterDrop = completeQueueItem(queue, "mod-c");
    assert.equal(afterDrop.finished, true);
    assert.equal(afterDrop.nextModToOpen, null);
    assert.deepEqual(getQueueProgress(afterDrop.queue), {
      done: 1,
      settled: 3,
      total: 3,
      isFinished: true,
    });

    // Late completion, failure, or ingesting progress for skipped/failed entries is a no-op
    const lateComplete = completeQueueItem(afterDrop.queue, "mod-a");
    assert.equal(lateComplete.queue.items[0].status, "skipped");
    assert.equal(lateComplete.nextModToOpen, null);

    const lateIngestingSkipped = markQueueItemIngesting(afterDrop.queue, "mod-a");
    assert.equal(lateIngestingSkipped.items[0].status, "skipped");
    const lateIngestingFailed = markQueueItemIngesting(afterDrop.queue, "mod-b");
    assert.equal(lateIngestingFailed.items[1].status, "failed");
  });

  it("cancels an active queue cleanly and signals the Downloads watcher to stop", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
    ]);
    const report = makeReport(["mod-a", "mod-b"], []);
    const queue = buildUpdateQueue(manifest, report)!;

    const cancelled = cancelUpdateQueueState(queue);
    assert.equal(cancelled.queue, null);
    assert.equal(cancelled.shouldStopWatcher, true);

    const alreadyEmpty = cancelUpdateQueueState(null);
    assert.equal(alreadyEmpty.queue, null);
    assert.equal(alreadyEmpty.shouldStopWatcher, false);
  });
});

function makeIntakeResult(mod_id: string) {
  return {
    mod_id,
    mod_name: mod_id,
    version: "1.0.0",
    sha256: "a".repeat(64),
    archive_path: `/archives/${mod_id}`,
    staged_dir: `/staged/${mod_id}/1.0.0`,
    deployed_files: [`Content/Paks/${mod_id}_P.pak`],
  };
}

describe("applyLocalArchiveIntake", () => {
  it("finishes the queue with no page to open when every queued mod was matched locally", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
    ]);
    const report = makeReport(["mod-a", "mod-b"], []);
    const built = buildUpdateQueue(manifest, report)!;

    const localReport: LocalArchiveIntakeReport = {
      ingested: [makeIntakeResult("mod-a"), makeIntakeResult("mod-b")],
      failed: [],
      remaining_mod_ids: [],
    };

    const result = applyLocalArchiveIntake(built, localReport);
    assert.equal(result.finished, true);
    assert.equal(result.nextModToOpen, null);
    assert.equal(result.queue.active_index, null);
    assert.equal(result.queue.watcher_active, false);
    assert.deepEqual(
      result.queue.items.map((i) => [i.mod_id, i.status]),
      [
        ["mod-a", "done"],
        ["mod-b", "done"],
      ],
    );
    assert.deepEqual(getQueueProgress(result.queue), {
      done: 2,
      settled: 2,
      total: 2,
      isFinished: true,
    });
  });

  it("marks locally ingested and failed mods and activates the first remaining mod", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
      makeMod({ id: "mod-c", load_order: 30 }),
      makeMod({ id: "mod-d", load_order: 40 }),
    ]);
    const report = makeReport(["mod-a", "mod-b", "mod-c", "mod-d"], []);
    const built = buildUpdateQueue(manifest, report)!;

    const localReport: LocalArchiveIntakeReport = {
      ingested: [makeIntakeResult("mod-a")],
      failed: [
        {
          mod_id: "mod-b",
          archive_path: "/Downloads/mod-b.zip",
          error: "install rule folder missing",
        },
      ],
      remaining_mod_ids: ["mod-c", "mod-d"],
    };

    const result = applyLocalArchiveIntake(built, localReport);
    assert.equal(result.finished, false);
    assert.equal(result.nextModToOpen, "mod-c");
    assert.equal(result.queue.active_index, 2);
    assert.deepEqual(result.queue.items, [
      { mod_id: "mod-a", status: "done" },
      {
        mod_id: "mod-b",
        status: "failed",
        error: "install rule folder missing",
      },
      { mod_id: "mod-c", status: "awaiting_download" },
      { mod_id: "mod-d", status: "waiting" },
    ]);
  });

  it("keeps the first mod active when a later mod is matched locally", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
      makeMod({ id: "mod-c", load_order: 30 }),
    ]);
    const report = makeReport(["mod-a", "mod-b", "mod-c"], []);
    const built = buildUpdateQueue(manifest, report)!;

    const localReport: LocalArchiveIntakeReport = {
      ingested: [makeIntakeResult("mod-b")],
      failed: [],
      remaining_mod_ids: ["mod-a", "mod-c"],
    };

    const result = applyLocalArchiveIntake(built, localReport);
    assert.equal(result.finished, false);
    assert.equal(result.nextModToOpen, "mod-a");
    assert.equal(result.queue.active_index, 0);
    assert.deepEqual(
      result.queue.items.map((i) => [i.mod_id, i.status]),
      [
        ["mod-a", "awaiting_download"],
        ["mod-b", "done"],
        ["mod-c", "waiting"],
      ],
    );

    // Completing mod-a later skips already-done mod-b and opens mod-c.
    const next = completeQueueItem(result.queue, "mod-a");
    assert.equal(next.nextModToOpen, "mod-c");
    assert.equal(next.queue.active_index, 2);
  });

  it("keeps initial order and first active item when zero local archives match", () => {
    const manifest = makeManifest([
      makeMod({ id: "mod-a", load_order: 10 }),
      makeMod({ id: "mod-b", load_order: 20 }),
    ]);
    const report = makeReport(["mod-a", "mod-b"], []);
    const built = buildUpdateQueue(manifest, report)!;

    const localReport: LocalArchiveIntakeReport = {
      ingested: [],
      failed: [],
      remaining_mod_ids: ["mod-a", "mod-b"],
    };

    const result = applyLocalArchiveIntake(built, localReport);
    assert.equal(result.finished, false);
    assert.equal(result.nextModToOpen, "mod-a");
    assert.equal(result.queue.active_index, 0);
    assert.deepEqual(
      result.queue.items.map((i) => [i.mod_id, i.status]),
      [
        ["mod-a", "awaiting_download"],
        ["mod-b", "waiting"],
      ],
    );
  });
});
