import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Compass,
  ExternalLink,
  FolderOutput,
  Gauge,
  PackageCheck,
  RefreshCw,
  Settings as SettingsIcon,
  XCircle,
} from "lucide-react";

import { useAppStore } from "../store/useAppStore";
import type { ModUpdateStatus } from "../types";
import { Ue4ssCompatibilityAlert } from "./Ue4ssCompatibilityAlert";

const STATUS_META: Record<
  ModUpdateStatus,
  { label: string; pillClass: string }
> = {
  update_available: {
    label: "Update Available",
    pillClass: "bg-amber-500/15 text-amber-300 border-amber-500/25",
  },
  up_to_date: {
    label: "Up to Date",
    pillClass: "bg-emerald-500/15 text-emerald-300 border-emerald-500/25",
  },
  skipped: {
    label: "Skipped",
    pillClass: "bg-white/[0.06] text-zinc-400 border-white/10",
  },
  error: {
    label: "Error",
    pillClass: "bg-rose-500/15 text-rose-300 border-rose-500/25",
  },
};

export function CuratorView() {
  const manifest = useAppStore((s) => s.manifest);
  const syncReport = useAppStore((s) => s.syncReport);
  const gameInstall = useAppStore((s) => s.gameInstall);
  const settings = useAppStore((s) => s.settings);
  const nexusValidation = useAppStore((s) => s.nexusValidation);
  const curatorUpdateReport = useAppStore((s) => s.curatorUpdateReport);
  const checkingCuratorUpdates = useAppStore((s) => s.checkingCuratorUpdates);
  const lastExportReport = useAppStore((s) => s.lastExportReport);
  const exportingSquadPack = useAppStore((s) => s.exportingSquadPack);

  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const checkCuratorUpdates = useAppStore((s) => s.checkCuratorUpdates);
  const exportSquadPack = useAppStore((s) => s.exportSquadPack);
  const openExternal = useAppStore((s) => s.openExternal);

  const [exportDir, setExportDir] = useState("");
  const [packVersion, setPackVersion] = useState(manifest?.pack_version ?? "");
  const [testedBuildId, setTestedBuildId] = useState(
    gameInstall?.steam_build_id ?? manifest?.tested_steam_build_id ?? "",
  );

  useEffect(() => {
    if (manifest) {
      setPackVersion(manifest.pack_version);
      setTestedBuildId(
        gameInstall?.steam_build_id ?? manifest.tested_steam_build_id,
      );
    }
  }, [manifest, gameInstall?.steam_build_id]);

  const activeRateLimits =
    curatorUpdateReport?.rate_limits ?? nexusValidation?.rate_limits ?? null;

  const hasNexusKey = Boolean(settings.nexus_api_key?.trim());
  const canExport =
    Boolean(manifest) &&
    exportDir.trim().length > 0 &&
    packVersion.trim().length > 0 &&
    testedBuildId.trim().length > 0 &&
    !exportingSquadPack;

  const totalSyncedConfigs =
    manifest?.mods.reduce((acc, m) => acc + m.configs.length, 0) ?? 0;

  const handleExportSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!canExport) return;
    await exportSquadPack({
      export_dir: exportDir.trim(),
      pack_version: packVersion.trim(),
      tested_steam_build_id: testedBuildId.trim(),
    });
  };

  if (!manifest) {
    return (
      <div className="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-10 text-center space-y-4">
        <div className="w-11 h-11 rounded-xl bg-white/[0.05] border border-white/[0.08] flex items-center justify-center mx-auto">
          <Compass className="w-5 h-5 text-emerald-400" />
        </div>
        <div className="space-y-1.5">
          <h1 className="text-xl font-semibold tracking-tight text-white">
            Curator Mode
          </h1>
          <p className="text-sm text-zinc-400 max-w-md mx-auto leading-relaxed">
            Load a Squad Pack manifest in Settings first to check Nexus Mods for
            updates or export tuned Synced Configs.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setActiveTab("settings")}
          className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer inline-flex items-center gap-2"
        >
          <SettingsIcon className="w-3.5 h-3.5" />
          <span>Open Settings</span>
        </button>
      </div>
    );
  }

  return (
    <div className="space-y-8">
      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-end justify-between gap-4">
        <div className="space-y-1">
          <div className="flex items-center gap-2 text-xs text-emerald-400 font-medium">
            <Compass className="w-3.5 h-3.5" />
            <span>
              {manifest.pack_name} · v{manifest.pack_version}
            </span>
          </div>
          <h1 className="text-2xl font-semibold tracking-tight text-white">
            Curator Tools
          </h1>
          <p className="text-sm text-zinc-400">
            Check Nexus Mods for newer Mod Entry versions and export updated{" "}
            <span className="font-mono-tech text-zinc-300">manifest.json</span>{" "}
            + Synced Configs to your local Git repo.
          </p>
        </div>

        {/* Live Rate Limit Readout */}
        <div className="rounded-xl border border-white/[0.08] bg-white/[0.03] px-3.5 py-2.5 flex items-center gap-3 shrink-0">
          <Gauge className="w-4 h-4 text-sky-400 shrink-0" />
          <div className="text-xs">
            <div className="text-[10px] uppercase tracking-wider text-zinc-500 font-medium">
              Nexus API Quota
            </div>
            <div className="font-mono-tech text-zinc-200">
              {activeRateLimits ? (
                <>
                  <span>
                    {activeRateLimits.hourly_remaining ?? "—"}
                    {activeRateLimits.hourly_limit != null
                      ? `/${activeRateLimits.hourly_limit}`
                      : ""}{" "}
                    hr
                  </span>
                  <span className="text-zinc-600 mx-1.5">·</span>
                  <span>
                    {activeRateLimits.daily_remaining ?? "—"}
                    {activeRateLimits.daily_limit != null
                      ? `/${activeRateLimits.daily_limit}`
                      : ""}{" "}
                    day
                  </span>
                </>
              ) : (
                <span className="text-zinc-500">Not queried yet</span>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Section 1: Nexus Update Checker */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="space-y-1">
            <h2 className="text-sm font-semibold text-white">
              Nexus Mod Update Checker
            </h2>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Queries{" "}
              <span className="font-mono-tech text-zinc-300">
                /v1/games/…/files.json
              </span>{" "}
              for each Nexus-sourced Mod Entry and halts automatically before
              exhausting rate-limit quota.
            </p>
          </div>

          <button
            type="button"
            disabled={!hasNexusKey || checkingCuratorUpdates}
            onClick={() => void checkCuratorUpdates()}
            className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 inline-flex items-center justify-center gap-2 shrink-0"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${checkingCuratorUpdates ? "animate-spin" : ""}`}
            />
            <span>
              {checkingCuratorUpdates
                ? "Checking Nexus..."
                : "Check Nexus Updates"}
            </span>
          </button>
        </div>

        {!hasNexusKey && (
          <div className="rounded-xl border border-amber-500/25 bg-amber-500/[0.06] px-4 py-3 text-xs text-amber-200 flex items-center justify-between gap-3">
            <span>
              Add your Nexus Personal API Key in Settings to check for mod
              updates.
            </span>
            <button
              type="button"
              onClick={() => setActiveTab("settings")}
              className="px-3 py-1.5 rounded-lg border border-amber-400/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 font-medium transition cursor-pointer shrink-0"
            >
              Configure Key
            </button>
          </div>
        )}

        {curatorUpdateReport?.halted_by_rate_limit && (
          <div className="rounded-xl border border-amber-500/30 bg-amber-500/[0.07] px-4 py-3 text-xs text-amber-200 flex items-start gap-2.5">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <span>
              Update check halted early to protect your Nexus API rate-limit
              quota. Wait for the hourly/daily reset before re-checking
              remaining Mod Entries.
            </span>
          </div>
        )}

        {curatorUpdateReport ? (
          <div className="space-y-4">
            {/* Summary counters */}
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span className="px-2.5 py-1 rounded-full bg-amber-500/10 border border-amber-500/20 text-amber-300 font-medium">
                {curatorUpdateReport.updates_available} update
                {curatorUpdateReport.updates_available === 1 ? "" : "s"}
              </span>
              <span className="px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/20 text-emerald-300 font-medium">
                {curatorUpdateReport.up_to_date} up to date
              </span>
              {curatorUpdateReport.skipped > 0 && (
                <span className="px-2.5 py-1 rounded-full bg-white/[0.05] border border-white/10 text-zinc-400 font-medium">
                  {curatorUpdateReport.skipped} skipped
                </span>
              )}
              {curatorUpdateReport.errors > 0 && (
                <span className="px-2.5 py-1 rounded-full bg-rose-500/10 border border-rose-500/20 text-rose-300 font-medium">
                  {curatorUpdateReport.errors} error
                  {curatorUpdateReport.errors === 1 ? "" : "s"}
                </span>
              )}
            </div>

            {/* Per-mod results */}
            <div className="rounded-xl border border-white/[0.07] bg-black/25 divide-y divide-white/[0.06] overflow-hidden">
              {curatorUpdateReport.results.map((result) => {
                const statusMeta = STATUS_META[result.status];
                return (
                <div
                  key={result.mod_id}
                  className="p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
                >
                  <div className="space-y-1 min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-medium text-white">
                        {result.mod_name}
                      </span>
                      <span
                        className={`px-2 py-0.5 rounded-full border text-[10px] font-medium ${statusMeta.pillClass}`}
                      >
                        {statusMeta.label}
                      </span>
                    </div>

                    <div className="flex flex-wrap items-center gap-2 text-xs text-zinc-400 font-mono-tech">
                      <span>Pinned: v{result.pinned_version}</span>
                      {result.pinned_file_id != null && (
                        <span className="text-zinc-500">
                          (#{result.pinned_file_id})
                        </span>
                      )}
                      {result.latest_version && (
                        <>
                          <span className="text-zinc-600">→</span>
                          <span
                            className={
                              result.status === "update_available"
                                ? "text-amber-300"
                                : "text-emerald-300"
                            }
                          >
                            Latest: v{result.latest_version}
                            {result.latest_file_id != null
                              ? ` (#${result.latest_file_id})`
                              : ""}
                          </span>
                        </>
                      )}
                    </div>

                    {result.message && (
                      <div className="text-[11px] text-zinc-400 flex items-center gap-1.5">
                        {result.status === "error" && (
                          <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                        )}
                        <span>{result.message}</span>
                      </div>
                    )}
                  </div>

                  {result.nexus_url && (
                    <button
                      type="button"
                      onClick={() => void openExternal(result.nexus_url!)}
                      className={`shrink-0 px-3.5 py-2 rounded-xl text-xs font-medium transition cursor-pointer inline-flex items-center justify-center gap-1.5 ${
                        result.status === "update_available"
                          ? "bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold"
                          : "border border-white/10 text-zinc-300 hover:bg-white/[0.05]"
                      }`}
                    >
                      <span>
                        {result.status === "update_available"
                          ? "Inspect Update"
                          : "Open on Nexus"}
                      </span>
                      <ExternalLink className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
                );
              })}
            </div>
          </div>
        ) : (
          <div className="rounded-xl border border-dashed border-white/[0.08] bg-black/20 px-4 py-6 text-center text-xs text-zinc-500">
            Click <strong className="text-zinc-300">Check Nexus Updates</strong>{" "}
            to compare all {manifest.mods.length} Mod Entr
            {manifest.mods.length === 1 ? "y" : "ies"} against the latest main
            files on Nexus Mods.
          </div>
        )}
      </section>

      {/* Section 2: Export Squad Pack */}
      <form
        onSubmit={(e) => void handleExportSubmit(e)}
        className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5"
      >
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <FolderOutput className="w-4 h-4 text-emerald-400" />
              <h2 className="text-sm font-semibold text-white">
                Export Squad Pack
              </h2>
            </div>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Snapshots {totalSyncedConfigs} local tuned Synced Config
              {totalSyncedConfigs === 1 ? "" : "s"} from your game folder,
              recomputes SHA-256 hashes, validates, and writes{" "}
              <span className="font-mono-tech text-zinc-300">
                manifest.json
              </span>{" "}
              for manual Git commit &amp; push.
            </p>
          </div>

          <button
            type="submit"
            disabled={!canExport}
            className="px-4 py-2.5 rounded-xl bg-emerald-400 hover:bg-emerald-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 inline-flex items-center justify-center gap-2 shrink-0"
          >
            <PackageCheck className="w-3.5 h-3.5" />
            <span>
              {exportingSquadPack ? "Exporting..." : "Export Squad Pack"}
            </span>
          </button>
        </div>

        <Ue4ssCompatibilityAlert
          report={
            lastExportReport?.ue4ss_compatibility ??
            syncReport?.ue4ss_compatibility
          }
          mode="curator"
        />

        <div className="space-y-3">
          <div className="space-y-1.5">
            <label
              htmlFor="curator-export-dir"
              className="block text-xs text-zinc-400"
            >
              Target Local Git Repository Folder
            </label>
            <input
              id="curator-export-dir"
              type="text"
              value={exportDir}
              onChange={(e) => setExportDir(e.target.value)}
              placeholder="e.g. /Users/you/Projects/irr-squad-pack or C:\Repos\irr-squad-pack"
              className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
            />
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <label
                htmlFor="curator-pack-version"
                className="block text-xs text-zinc-400"
              >
                Pack Version
              </label>
              <input
                id="curator-pack-version"
                type="text"
                value={packVersion}
                onChange={(e) => setPackVersion(e.target.value)}
                placeholder="e.g. 1.2.0"
                className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="curator-steam-build"
                className="block text-xs text-zinc-400"
              >
                Tested Steam Build ID
                {gameInstall?.steam_build_id && (
                  <span className="text-zinc-500">
                    {" "}
                    (detected: {gameInstall.steam_build_id})
                  </span>
                )}
              </label>
              <input
                id="curator-steam-build"
                type="text"
                value={testedBuildId}
                onChange={(e) => setTestedBuildId(e.target.value)}
                placeholder="e.g. 15432100"
                className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
              />
            </div>
          </div>
        </div>

        {lastExportReport && (
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/[0.06] p-4 text-xs space-y-2.5">
            <div className="flex items-center gap-2 text-emerald-300 font-medium">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>
                Exported Squad Pack v{lastExportReport.pack_version} (Steam
                Build {lastExportReport.tested_steam_build_id})
              </span>
            </div>

            <div className="space-y-1 text-zinc-300">
              <div>
                <span className="text-zinc-500">Manifest written: </span>
                <span className="font-mono-tech break-all">
                  {lastExportReport.manifest_path}
                </span>
              </div>
              <div>
                <span className="text-zinc-500">Synced Configs exported: </span>
                <span className="font-mono-tech text-white">
                  {lastExportReport.exported_configs.length}
                </span>
              </div>
              {(lastExportReport.fingerprinted_mods ?? 0) > 0 && (
                <div>
                  <span className="text-zinc-500">
                    Mods fingerprinted (expected_files):{" "}
                  </span>
                  <span className="font-mono-tech text-white">
                    {lastExportReport.fingerprinted_mods}
                  </span>
                </div>
              )}
            </div>

            {lastExportReport.exported_configs.length > 0 && (
              <div className="rounded-lg bg-black/30 border border-white/[0.06] px-3 py-2 font-mono-tech text-[11px] text-zinc-300 space-y-1 max-h-32 overflow-y-auto">
                {lastExportReport.exported_configs.map((cfg) => (
                  <div
                    key={`${cfg.mod_id}:${cfg.repo_path}`}
                    className="flex items-center justify-between gap-2"
                  >
                    <span className="truncate">{cfg.repo_path}</span>
                    <span className="text-zinc-500 shrink-0">
                      {cfg.sha256.slice(0, 12)}…
                    </span>
                  </div>
                ))}
              </div>
            )}

            {lastExportReport.missing_local_configs.length > 0 && (
              <div className="text-[11px] text-amber-300">
                Skipped {lastExportReport.missing_local_configs.length} missing
                config(s) from disabled mods.
              </div>
            )}

            <p className="text-[11px] text-zinc-400">
              Review with{" "}
              <span className="font-mono-tech text-zinc-300">git diff</span> and
              commit/push manually when ready.
            </p>
          </div>
        )}
      </form>
    </div>
  );
}
