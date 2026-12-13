import type { ModEntry, SquadPackManifest } from "../types/manifest";
import type { LocalArchiveIntakeReport, SyncReport } from "../types/sync";

export type UpdateQueueItemStatus =
  | "waiting"
  | "awaiting_download"
  | "ingesting"
  | "done"
  | "skipped"
  | "failed";

export interface UpdateQueueItem {
  mod_id: string;
  status: UpdateQueueItemStatus;
  error?: string;
}

export interface UpdateQueueState {
  items: UpdateQueueItem[];
  active_index: number | null;
  watched_dir: string | null;
  watcher_active: boolean;
  watcher_error: string | null;
}

export interface UpdateQueueTransition {
  queue: UpdateQueueState;
  nextModToOpen: string | null;
  finished: boolean;
}

export interface UpdateQueueProgressSummary {
  done: number;
  settled: number;
  total: number;
  isFinished: boolean;
}

function isTerminalStatus(status: UpdateQueueItemStatus): boolean {
  return status === "done" || status === "skipped" || status === "failed";
}

/**
 * Returns the enabled Nexus-sourced Mod Entries from `manifest` that are
 * missing or outdated according to `syncReport`, sorted by `load_order`.
 */
export function getEligibleUpdateQueueMods(
  manifest: SquadPackManifest,
  syncReport: SyncReport,
  onlyModId?: string,
): ModEntry[] {
  const needsUpdateIds = new Set<string>([
    ...syncReport.missing_mods.map((m) => m.mod_id),
    ...syncReport.outdated_mods.map((m) => m.mod_id),
  ]);

  return manifest.mods
    .filter(
      (mod) =>
        mod.enabled &&
        mod.source.type === "nexus" &&
        needsUpdateIds.has(mod.id) &&
        (!onlyModId || mod.id === onlyModId),
    )
    .sort((a, b) => a.load_order - b.load_order || a.id.localeCompare(b.id));
}

/**
 * Builds an in-memory **Update Queue** from `SyncReport.missing_mods` +
 * `outdated_mods`, limited to enabled Nexus-sourced **Mod Entries** and sorted
 * by `load_order`. Returns `null` if no eligible Mod Entries need attention.
 */
export function buildUpdateQueue(
  manifest: SquadPackManifest,
  syncReport: SyncReport,
  onlyModId?: string,
): UpdateQueueState | null {
  const eligible = getEligibleUpdateQueueMods(manifest, syncReport, onlyModId);
  if (eligible.length === 0) {
    return null;
  }

  const items: UpdateQueueItem[] = eligible.map((mod, idx) => ({
    mod_id: mod.id,
    status: idx === 0 ? "awaiting_download" : "waiting",
  }));

  return {
    items,
    active_index: 0,
    watched_dir: null,
    watcher_active: false,
    watcher_error: null,
  };
}

/**
 * Applies the results of pre-queue local archive detection (`archives/` cache
 * and existing files in `Downloads/`) to an initial **Update Queue**. Marks
 * locally ingested mods `"done"`, failed local archives `"failed"`, and
 * advances `active_index` / `nextModToOpen` to the first remaining mod (or
 * finishes the queue with `nextModToOpen: null` when nothing remains).
 */
export function applyLocalArchiveIntake(
  queue: UpdateQueueState,
  report: LocalArchiveIntakeReport,
): UpdateQueueTransition {
  const ingestedIds = new Set(report.ingested.map((r) => r.mod_id));
  const failedByModId = new Map(
    report.failed.map((f) => [f.mod_id, f.error] as const),
  );

  const items: UpdateQueueItem[] = queue.items.map((item) => {
    if (ingestedIds.has(item.mod_id)) {
      return { mod_id: item.mod_id, status: "done" as const };
    }
    const failureError = failedByModId.get(item.mod_id);
    if (failureError !== undefined) {
      return {
        mod_id: item.mod_id,
        status: "failed" as const,
        error: failureError,
      };
    }
    return { mod_id: item.mod_id, status: "waiting" as const };
  });

  const nextIdx = items.findIndex((item) => item.status === "waiting");
  if (nextIdx !== -1) {
    items[nextIdx] = {
      mod_id: items[nextIdx].mod_id,
      status: "awaiting_download",
    };
    return {
      queue: {
        ...queue,
        items,
        active_index: nextIdx,
      },
      nextModToOpen: items[nextIdx].mod_id,
      finished: false,
    };
  }

  return {
    queue: {
      ...queue,
      items,
      active_index: null,
      watcher_active: false,
    },
    nextModToOpen: null,
    finished: true,
  };
}

export function findNextWaitingIndex(
  items: UpdateQueueItem[],
  afterIndex?: number | null,
): number | null {
  if (items.length === 0) return null;
  const start = afterIndex !== null && afterIndex !== undefined ? afterIndex + 1 : 0;
  for (let offset = 0; offset < items.length; offset++) {
    const idx = (start + offset) % items.length;
    if (items[idx].status === "waiting") {
      return idx;
    }
  }
  return null;
}

export function markQueueItemIngesting(
  queue: UpdateQueueState,
  modId: string,
): UpdateQueueState {
  const idx = queue.items.findIndex((item) => item.mod_id === modId);
  if (idx === -1 || isTerminalStatus(queue.items[idx].status)) {
    return queue;
  }

  const items = queue.items.map((item, i) =>
    i === idx ? { mod_id: item.mod_id, status: "ingesting" as const } : item,
  );
  return { ...queue, items };
}

function advanceIfNeeded(
  queue: UpdateQueueState,
  items: UpdateQueueItem[],
  changedIndex: number,
): UpdateQueueTransition {
  const currentActive = queue.active_index;
  const keepCurrentActive =
    currentActive !== null &&
    currentActive !== changedIndex &&
    currentActive >= 0 &&
    currentActive < items.length &&
    !isTerminalStatus(items[currentActive].status);

  if (keepCurrentActive) {
    return {
      queue: { ...queue, items },
      nextModToOpen: null,
      finished: false,
    };
  }

  const nextIdx = findNextWaitingIndex(items, changedIndex);
  if (nextIdx !== null) {
    const nextItems = items.map((item, i) =>
      i === nextIdx
        ? { mod_id: item.mod_id, status: "awaiting_download" as const }
        : item,
    );
    return {
      queue: {
        ...queue,
        items: nextItems,
        active_index: nextIdx,
      },
      nextModToOpen: nextItems[nextIdx].mod_id,
      finished: false,
    };
  }

  // Check if any other item is still awaiting_download or ingesting.
  const remainingActiveIdx = items.findIndex(
    (item) => !isTerminalStatus(item.status),
  );
  if (remainingActiveIdx !== -1) {
    return {
      queue: {
        ...queue,
        items,
        active_index: remainingActiveIdx,
      },
      nextModToOpen: null,
      finished: false,
    };
  }

  return {
    queue: {
      ...queue,
      items,
      active_index: null,
      watcher_active: false,
    },
    nextModToOpen: null,
    finished: true,
  };
}

export function completeQueueItem(
  queue: UpdateQueueState,
  modId: string,
): UpdateQueueTransition {
  const idx = queue.items.findIndex((item) => item.mod_id === modId);
  if (idx === -1 || isTerminalStatus(queue.items[idx].status)) {
    return {
      queue,
      nextModToOpen: null,
      finished: getQueueProgress(queue).isFinished,
    };
  }

  const items = queue.items.map((item, i) =>
    i === idx ? { mod_id: item.mod_id, status: "done" as const } : item,
  );
  return advanceIfNeeded(queue, items, idx);
}

export function failQueueItem(
  queue: UpdateQueueState,
  modId: string,
  error: string,
): UpdateQueueTransition {
  const idx = queue.items.findIndex((item) => item.mod_id === modId);
  if (idx === -1 || isTerminalStatus(queue.items[idx].status)) {
    return {
      queue,
      nextModToOpen: null,
      finished: getQueueProgress(queue).isFinished,
    };
  }

  const items = queue.items.map((item, i) =>
    i === idx
      ? { mod_id: item.mod_id, status: "failed" as const, error }
      : item,
  );
  return advanceIfNeeded(queue, items, idx);
}

export function cancelUpdateQueueState(
  queue: UpdateQueueState | null,
): { queue: null; shouldStopWatcher: boolean } {
  return {
    queue: null,
    shouldStopWatcher: Boolean(queue),
  };
}

export function skipActiveQueueItem(
  queue: UpdateQueueState,
): UpdateQueueTransition {
  const idx = queue.active_index;
  if (idx === null || idx < 0 || idx >= queue.items.length) {
    return {
      queue,
      nextModToOpen: null,
      finished: getQueueProgress(queue).isFinished,
    };
  }

  const items = queue.items.map((item, i) =>
    i === idx ? { mod_id: item.mod_id, status: "skipped" as const } : item,
  );
  return advanceIfNeeded(queue, items, idx);
}

export function getQueueProgress(
  queue: UpdateQueueState,
): UpdateQueueProgressSummary {
  const total = queue.items.length;
  let done = 0;
  let settled = 0;
  for (const item of queue.items) {
    if (item.status === "done") done += 1;
    if (isTerminalStatus(item.status)) settled += 1;
  }
  return {
    done,
    settled,
    total,
    isFinished: total > 0 && settled === total,
  };
}
