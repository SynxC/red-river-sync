import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  FolderSearch,
  Info,
  KeyRound,
  Link2,
  RefreshCw,
  RotateCcw,
  Save,
  Terminal,
  Trash2,
  Wrench,
  XCircle,
} from "lucide-react";

import { NEXUS_API_KEYS_URL } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";

const SAMPLE_NXM_URL =
  "nxm://incursionredriver/mods/142/files/500?key=devkey123&expires=1999999999&user_id=1001";

export function SettingsView() {
  const settings = useAppStore((s) => s.settings);
  const defaultDownloadsDir = useAppStore((s) => s.defaultDownloadsDir);
  const platform = useAppStore((s) => s.platform);
  const gameInstall = useAppStore((s) => s.gameInstall);
  const directoryStatus = useAppStore((s) => s.directoryStatus);
  const restoringQuarantine = useAppStore((s) => s.restoringQuarantine);
  const dotnetStatus = useAppStore((s) => s.dotnetStatus);
  const checkingDotnet = useAppStore((s) => s.checkingDotnet);
  const redetectingGame = useAppStore((s) => s.redetectingGame);
  const fetchingSquadPack = useAppStore((s) => s.fetchingSquadPack);
  const nxmStatus = useAppStore((s) => s.nxmStatus);
  const nexusValidation = useAppStore((s) => s.nexusValidation);
  const verifyingNexusKey = useAppStore((s) => s.verifyingNexusKey);
  const busyAction = useAppStore((s) => s.busyAction);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const appVersion = useAppStore((s) => s.appVersion);
  const updateCheckResult = useAppStore((s) => s.updateCheckResult);
  const checkingAppUpdate = useAppStore((s) => s.checkingAppUpdate);
  const installingAppUpdate = useAppStore((s) => s.installingAppUpdate);
  const clearingArchiveCache = useAppStore((s) => s.clearingArchiveCache);
  const resettingModTracking = useAppStore((s) => s.resettingModTracking);

  const saveSettings = useAppStore((s) => s.saveSettings);
  const redetectGameInstall = useAppStore((s) => s.redetectGameInstall);
  const verifyNexusKey = useAppStore((s) => s.verifyNexusKey);
  const toggleNxmHandler = useAppStore((s) => s.toggleNxmHandler);
  const simulateNxmLink = useAppStore((s) => s.simulateNxmLink);
  const refreshDotnetStatus = useAppStore((s) => s.refreshDotnetStatus);
  const refreshSquadPack = useAppStore((s) => s.refreshSquadPack);
  const seedDevSandbox = useAppStore((s) => s.seedDevSandbox);
  const openExternal = useAppStore((s) => s.openExternal);
  const openDirectory = useAppStore((s) => s.openDirectory);
  const restoreQuarantinedFiles = useAppStore((s) => s.restoreQuarantinedFiles);
  const checkAppUpdate = useAppStore((s) => s.checkAppUpdate);
  const downloadAndInstallUpdate = useAppStore(
    (s) => s.downloadAndInstallUpdate,
  );
  const clearArchiveCache = useAppStore((s) => s.clearArchiveCache);
  const resetModTracking = useAppStore((s) => s.resetModTracking);

  const [gamePath, setGamePath] = useState(settings.game_path_override ?? "");
  const [nexusKey, setNexusKey] = useState(settings.nexus_api_key ?? "");
  const [squadPackUrl, setSquadPackUrl] = useState(
    settings.squad_pack_url ?? "",
  );
  const [githubPat, setGithubPat] = useState(settings.github_pat ?? "");
  const [mergerPath, setMergerPath] = useState(
    settings.irr_mod_merger_path ?? "",
  );
  const [downloadsDir, setDownloadsDir] = useState(
    settings.downloads_dir_override ?? "",
  );
  const [curatorMode, setCuratorMode] = useState(settings.curator_mode);
  const [simNxmInput, setSimNxmInput] = useState(SAMPLE_NXM_URL);
  const [confirmClearCache, setConfirmClearCache] = useState(false);
  const [confirmResetTracking, setConfirmResetTracking] = useState(false);

  useEffect(() => {
    setGamePath(settings.game_path_override ?? "");
    setNexusKey(settings.nexus_api_key ?? "");
    setSquadPackUrl(settings.squad_pack_url ?? "");
    setGithubPat(settings.github_pat ?? "");
    setMergerPath(settings.irr_mod_merger_path ?? "");
    setDownloadsDir(settings.downloads_dir_override ?? "");
    setCuratorMode(settings.curator_mode);
  }, [settings]);

  const buildSettingsPayload = (
    overrides?: Partial<typeof settings>,
  ) => ({
    ...settings,
    game_path_override: gamePath.trim() || null,
    nexus_api_key: nexusKey.trim() || null,
    squad_pack_url: squadPackUrl.trim() || null,
    github_pat: githubPat.trim() || null,
    irr_mod_merger_path: mergerPath.trim() || null,
    downloads_dir_override: downloadsDir.trim() || null,
    curator_mode: curatorMode,
    ...overrides,
  });

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    await saveSettings(buildSettingsPayload());
  };

  const handleCuratorToggle = async () => {
    const nextValue = !curatorMode;
    setCuratorMode(nextValue);
    await saveSettings(buildSettingsPayload({ curator_mode: nextValue }));
  };

  const isRegisteredToSelf = nxmStatus?.state === "registered_to_self";

  return (
    <form onSubmit={(e) => void handleSave(e)} className="space-y-8">
      <div className="flex flex-col sm:flex-row sm:items-end justify-between gap-4">
        <div className="space-y-1">
          <h1 className="text-2xl font-semibold tracking-tight text-white">
            Settings
          </h1>
          <p className="text-sm text-zinc-400">
            Configure your game folder, Squad Pack source, Nexus Personal API
            Key, and opt-in{" "}
            <span className="font-mono-tech text-zinc-300">nxm://</span>{" "}
            handling.
          </p>
        </div>

        <button
          type="submit"
          disabled={Boolean(busyAction)}
          className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-2 shrink-0"
        >
          <Save className="w-3.5 h-3.5" />
          <span>Save Settings</span>
        </button>
      </div>

      {/* 1. Game Installation */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <FolderSearch className="w-4 h-4 text-emerald-400" />
            <h2 className="text-sm font-semibold text-white">
              Game Installation
            </h2>
            {platform?.is_mock_sandbox && (
              <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[10px] font-medium">
                macOS Mock Sandbox
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            {platform?.is_mock_sandbox && (
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={() => void seedDevSandbox()}
                title="Reset the macOS mock sandbox with a demo Squad Pack and sample pre-existing mods"
                className="px-3 py-1.5 rounded-xl border border-sky-500/30 bg-sky-500/10 hover:bg-sky-500/20 text-xs text-sky-200 transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
              >
                <RotateCcw className="w-3 h-3" />
                <span>Reset Demo Sandbox</span>
              </button>
            )}
            <button
              type="button"
              disabled={redetectingGame || Boolean(busyAction)}
              onClick={() => {
                const trimmed = gamePath.trim();
                void redetectGameInstall(trimmed || null, !trimmed);
              }}
              className="px-3 py-1.5 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
            >
              <RefreshCw
                className={`w-3 h-3 ${redetectingGame ? "animate-spin" : ""}`}
              />
              <span>{redetectingGame ? "Detecting..." : "Re-detect"}</span>
            </button>
          </div>
        </div>

        {gameInstall ? (
          <div className="rounded-xl bg-black/25 border border-white/[0.05] p-3.5 text-xs space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-zinc-500">Detected Root</span>
              <span className="font-mono-tech text-zinc-200 truncate">
                {gameInstall.game_root}
              </span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-zinc-500">Project Subfolder</span>
              <span className="font-mono-tech text-zinc-300 truncate">
                {gameInstall.project_dir}
              </span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-zinc-500">Steam Build ID</span>
              <span className="font-mono-tech text-emerald-300">
                {gameInstall.steam_build_id ?? "Unavailable"}
              </span>
            </div>
            <div className="pt-2 mt-2 border-t border-white/[0.05] flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={!directoryStatus?.game_root_exists}
                onClick={() => void openDirectory("game_root")}
                className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
              >
                <FolderOpen className="w-3 h-3" />
                <span>Game Root</span>
              </button>
              <button
                type="button"
                disabled={!directoryStatus?.paks_dir_exists}
                onClick={() => void openDirectory("paks_mods")}
                title={
                  directoryStatus?.paks_dir_exists
                    ? `Open ${directoryStatus.paks_dir}`
                    : "Paks folder does not exist yet"
                }
                className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
              >
                <FolderOpen className="w-3 h-3" />
                <span>Paks</span>
              </button>
              <button
                type="button"
                disabled={!directoryStatus?.ue4ss_mods_dir_exists}
                onClick={() => void openDirectory("ue4ss_mods")}
                title={
                  directoryStatus?.ue4ss_mods_dir_exists
                    ? "Open UE4SS Mods directory"
                    : "UE4SS Mods folder does not exist yet"
                }
                className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
              >
                <FolderOpen className="w-3 h-3" />
                <span>UE4SS Mods</span>
              </button>
              <button
                type="button"
                onClick={() => void openDirectory("quarantine")}
                className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer inline-flex items-center gap-1.5"
              >
                <FolderOpen className="w-3 h-3 text-amber-400/80" />
                <span>
                  Quarantine ({directoryStatus?.quarantined_files.length ?? 0})
                </span>
              </button>
              {(directoryStatus?.quarantined_files.length ?? 0) > 0 && (
                <button
                  type="button"
                  disabled={restoringQuarantine || Boolean(busyAction)}
                  onClick={() => void restoreQuarantinedFiles()}
                  className="px-2.5 py-1 rounded-lg border border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-[11px] text-amber-200 transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>
                    {restoringQuarantine ? "Restoring..." : "Restore Quarantined"}
                  </span>
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="rounded-xl bg-amber-500/[0.06] border border-amber-500/20 px-4 py-3 text-xs text-amber-200">
            Could not auto-detect Incursion Red River. Enter your Steam game
            root directory below.
          </div>
        )}

        <div className="space-y-1.5">
          <label
            htmlFor="game-path-input"
            className="block text-xs text-zinc-400"
          >
            Manual Game Path Override (leave blank for automatic Steam
            discovery)
          </label>
          <input
            id="game-path-input"
            type="text"
            value={gamePath}
            onChange={(e) => setGamePath(e.target.value)}
            placeholder="e.g. C:\Program Files (x86)\Steam\steamapps\common\Incursion Red River"
            className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
          />
        </div>
      </section>

      {/* 2. Squad Pack Repository */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Link2 className="w-4 h-4 text-emerald-400" />
            <h2 className="text-sm font-semibold text-white">
              Squad Pack Repository
            </h2>
          </div>
          {settings.squad_pack_url && (
            <button
              type="button"
              disabled={fetchingSquadPack || Boolean(busyAction)}
              onClick={() => void refreshSquadPack()}
              className="px-3 py-1.5 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
            >
              <RefreshCw
                className={`w-3 h-3 ${fetchingSquadPack ? "animate-spin" : ""}`}
              />
              <span>
                {fetchingSquadPack ? "Fetching..." : "Fetch Manifest"}
              </span>
            </button>
          )}
        </div>

        <div className="space-y-3">
          <div className="space-y-1.5">
            <label
              htmlFor="squad-pack-url"
              className="block text-xs text-zinc-400"
            >
              Squad Pack GitHub URL (repo or raw{" "}
              <span className="font-mono-tech">manifest.json</span> URL)
            </label>
            <input
              id="squad-pack-url"
              type="url"
              value={squadPackUrl}
              onChange={(e) => setSquadPackUrl(e.target.value)}
              placeholder="https://github.com/your-squad/irr-squad-pack"
              className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
            />
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="github-pat"
              className="block text-xs text-zinc-400"
            >
              GitHub Personal Access Token{" "}
              <span className="text-zinc-500">(optional, private repos)</span>
            </label>
            <input
              id="github-pat"
              type="password"
              value={githubPat}
              onChange={(e) => setGithubPat(e.target.value)}
              placeholder="ghp_..."
              autoComplete="off"
              className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
            />
          </div>
        </div>
      </section>

      {/* 3. Nexus Mods Personal API Key */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <KeyRound className="w-4 h-4 text-amber-400" />
            <h2 className="text-sm font-semibold text-white">
              Nexus Mods Personal API Key
            </h2>
          </div>
          <button
            type="button"
            onClick={() => void openExternal(NEXUS_API_KEYS_URL)}
            className="text-xs text-zinc-400 hover:text-white transition cursor-pointer inline-flex items-center gap-1"
          >
            <span>Get API Key on Nexus</span>
            <ExternalLink className="w-3 h-3" />
          </button>
        </div>

        <div className="flex flex-col sm:flex-row gap-2.5">
          <input
            type="password"
            value={nexusKey}
            onChange={(e) => setNexusKey(e.target.value)}
            placeholder="Paste your Nexus Personal API Key..."
            autoComplete="off"
            className="flex-1 px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
          />
          <button
            type="button"
            disabled={!nexusKey.trim() || verifyingNexusKey}
            onClick={() => void verifyNexusKey(nexusKey.trim())}
            className="px-4 py-2.5 rounded-xl border border-white/15 bg-white/[0.06] hover:bg-white/[0.1] text-xs font-medium text-white transition cursor-pointer disabled:opacity-40 shrink-0"
          >
            {verifyingNexusKey ? "Verifying..." : "Verify Key"}
          </button>
        </div>

        {nexusValidation && (
          <div className="rounded-xl bg-emerald-500/[0.07] border border-emerald-500/20 px-4 py-3 text-xs flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-emerald-300">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>
                Verified as{" "}
                <strong className="text-white">{nexusValidation.name}</strong> (
                {nexusValidation.is_premium ? "Premium" : "Free account"})
              </span>
            </div>
            {(nexusValidation.rate_limits.hourly_remaining !== null ||
              nexusValidation.rate_limits.daily_remaining !== null) && (
              <span className="font-mono-tech text-[11px] text-zinc-400">
                Quota:{" "}
                {nexusValidation.rate_limits.hourly_remaining ?? "?"}/hr ·{" "}
                {nexusValidation.rate_limits.daily_remaining ?? "?"}/day
              </span>
            )}
          </div>
        )}
      </section>

      {/* 3b. Downloads Folder Override (Update Queue) */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="space-y-1">
          <div className="flex items-center gap-2.5">
            <FolderOpen className="w-4 h-4 text-sky-400" />
            <h2 className="text-sm font-semibold text-white">
              Downloads Folder (Update Queue)
            </h2>
          </div>
          <p className="text-xs text-zinc-400 leading-relaxed max-w-xl">
            While an Update Queue is active, Red River Sync watches this folder
            for completed Nexus manual downloads (
            <span className="font-mono-tech text-zinc-300">.zip</span>,{" "}
            <span className="font-mono-tech text-zinc-300">.7z</span>,{" "}
            <span className="font-mono-tech text-zinc-300">.rar</span>) and
            matches them automatically by SHA-256.
          </p>
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="downloads-dir-override"
            className="block text-xs text-zinc-400"
          >
            Downloads Folder Override{" "}
            <span className="text-zinc-500">
              (leave blank to use OS Downloads folder)
            </span>
          </label>
          <input
            id="downloads-dir-override"
            type="text"
            value={downloadsDir}
            onChange={(e) => setDownloadsDir(e.target.value)}
            placeholder={
              defaultDownloadsDir
                ? `Default: ${defaultDownloadsDir}`
                : "Default: OS Downloads folder"
            }
            className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
          />
        </div>
      </section>

      {/* 4. Opt-in nxm:// Protocol Handler */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex items-start justify-between gap-4">
          <div className="space-y-1">
            <h2 className="text-sm font-semibold text-white">
              Opt-in{" "}
              <span className="font-mono-tech text-emerald-300">nxm://</span>{" "}
              Protocol Handler
            </h2>
            <p className="text-xs text-zinc-400 leading-relaxed max-w-xl">
              Registers Red River Sync for Nexus &ldquo;Mod Manager
              Download&rdquo; links under{" "}
              <span className="font-mono-tech text-zinc-300">
                HKCU\Software\Classes\nxm
              </span>
              . Any existing Vortex or MO2 handler is snapshotted and
              automatically restored when toggled off.
            </p>
          </div>

          <button
            type="button"
            role="switch"
            aria-checked={isRegisteredToSelf}
            disabled={Boolean(busyAction)}
            onClick={() => void toggleNxmHandler(!isRegisteredToSelf)}
            className="flex items-center gap-2 text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-50 shrink-0"
          >
            <span
              className={`w-9 h-5 rounded-full p-0.5 flex items-center transition ${
                isRegisteredToSelf
                  ? "bg-emerald-500 justify-end"
                  : "bg-zinc-700 justify-start"
              }`}
            >
              <span className="w-4 h-4 rounded-full bg-white shadow" />
            </span>
          </button>
        </div>

        <div className="rounded-xl bg-black/25 border border-white/[0.05] px-4 py-3 text-xs space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <span className="text-zinc-500">Current Handler Status</span>
            <span
              className={`font-medium ${
                nxmStatus?.state === "registered_to_self"
                  ? "text-emerald-400"
                  : nxmStatus?.state === "registered_to_other"
                    ? "text-amber-300"
                    : "text-zinc-400"
              }`}
            >
              {nxmStatus?.state === "registered_to_self"
                ? "Registered to Red River Sync"
                : nxmStatus?.state === "registered_to_other"
                  ? "Registered to another mod manager"
                  : "Unregistered"}
            </span>
          </div>
          {settings.nxm_registration.previous_handler && (
            <div className="text-[11px] text-zinc-400">
              Saved prior handler (will restore on toggle-off):{" "}
              <span className="font-mono-tech text-zinc-300 break-all">
                {settings.nxm_registration.previous_handler.command}
              </span>
            </div>
          )}
        </div>

        {/* macOS Dev-Mode nxm:// Simulator */}
        {platform?.is_mock_sandbox && (
          <div className="pt-2 border-t border-white/[0.06] space-y-2.5">
            <div className="flex items-center gap-2 text-xs font-medium text-sky-300">
              <Terminal className="w-3.5 h-3.5" />
              <span>Dev-Mode: Simulate nxm:// Deep Link</span>
            </div>
            <div className="flex flex-col sm:flex-row gap-2">
              <input
                type="text"
                value={simNxmInput}
                onChange={(e) => setSimNxmInput(e.target.value)}
                className="flex-1 px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-[11px] text-zinc-200 focus:outline-none focus:border-sky-400/50"
              />
              <button
                type="button"
                disabled={!simNxmInput.trim() || Boolean(busyAction)}
                onClick={() => void simulateNxmLink(simNxmInput.trim())}
                className="px-4 py-2 rounded-xl bg-sky-500/20 hover:bg-sky-500/30 border border-sky-400/30 text-sky-200 text-xs font-medium transition cursor-pointer disabled:opacity-40 shrink-0"
              >
                Simulate nxm:// Link
              </button>
            </div>
          </div>
        )}
      </section>

      {/* 5. IRR Mod Merger & .NET 8.0 Runtime */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Wrench className="w-4 h-4 text-zinc-300" />
            <h2 className="text-sm font-semibold text-white">
              IRR Mod Merger &amp; .NET 8.0 Runtime
            </h2>
          </div>

          <div className="flex items-center gap-2">
            {dotnetStatus?.installed ? (
              <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/20 text-emerald-300 text-[11px] font-medium">
                <CheckCircle2 className="w-3.5 h-3.5" />
                <span>
                  .NET {dotnetStatus.detected_versions[0] ?? "8.0"} Detected
                </span>
              </span>
            ) : (
              <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-rose-500/10 border border-rose-500/20 text-rose-300 text-[11px] font-medium">
                <XCircle className="w-3.5 h-3.5" />
                <span>.NET 8.0 Missing</span>
              </span>
            )}
            <button
              type="button"
              disabled={checkingDotnet}
              onClick={() => void refreshDotnetStatus()}
              className="p-1.5 rounded-lg border border-white/10 text-zinc-400 hover:text-white hover:bg-white/[0.05] transition cursor-pointer disabled:opacity-50"
              title="Re-check .NET 8.0 Runtime"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${checkingDotnet ? "animate-spin" : ""}`}
              />
            </button>
          </div>
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="merger-path"
            className="block text-xs text-zinc-400"
          >
            Path to{" "}
            <span className="font-mono-tech text-zinc-300">
              irr-mod-merger.exe
            </span>
          </label>
          <input
            id="merger-path"
            type="text"
            value={mergerPath}
            onChange={(e) => setMergerPath(e.target.value)}
            placeholder={
              platform?.is_mock_sandbox
                ? "Optional on macOS (mock runner writes pakchunk999-irrmm_P.pak)"
                : "e.g. C:\\Tools\\IRRModMerger\\irr-mod-merger.exe"
            }
            className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
          />
        </div>
      </section>

      {/* 6. Curator Mode Toggle */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 flex items-center justify-between gap-4">
        <div className="space-y-1">
          <h2 className="text-sm font-semibold text-white">Curator Mode</h2>
          <p className="text-xs text-zinc-400 leading-relaxed max-w-lg">
            Shows the Curator tab in the top navigation for checking Nexus mod
            updates and exporting updated{" "}
            <span className="font-mono-tech text-zinc-300">manifest.json</span>{" "}
            and Synced Configs.
          </p>
        </div>

        <button
          type="button"
          role="switch"
          aria-checked={curatorMode}
          disabled={Boolean(busyAction)}
          onClick={() => void handleCuratorToggle()}
          className="flex items-center gap-2 text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-50 shrink-0"
        >
          <span
            className={`w-9 h-5 rounded-full p-0.5 flex items-center transition ${
              curatorMode
                ? "bg-emerald-500 justify-end"
                : "bg-zinc-700 justify-start"
            }`}
          >
            <span className="w-4 h-4 rounded-full bg-white shadow" />
          </span>
        </button>
      </section>

      {/* 7. App Updates */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1">
            <div className="flex items-center gap-2.5">
              <Download className="w-4 h-4 text-emerald-400" />
              <h2 className="text-sm font-semibold text-white">App Updates</h2>
              <span className="px-2 py-0.5 rounded-full bg-white/[0.05] border border-white/10 font-mono-tech text-[11px] text-zinc-300">
                v{appVersion ?? "0.1.0"}
              </span>
            </div>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Signed releases are checked against GitHub Releases (
              <span className="font-mono-tech text-zinc-300">latest.json</span>
              ) via{" "}
              <span className="font-mono-tech text-zinc-300">
                tauri-plugin-updater
              </span>
              .
            </p>
          </div>

          <button
            type="button"
            disabled={checkingAppUpdate || installingAppUpdate}
            onClick={() => void checkAppUpdate()}
            className="px-3.5 py-2 rounded-xl border border-white/10 text-xs text-zinc-200 hover:bg-white/[0.06] transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5 shrink-0"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${checkingAppUpdate ? "animate-spin" : ""}`}
            />
            <span>
              {checkingAppUpdate ? "Checking..." : "Check for Updates"}
            </span>
          </button>
        </div>

        {updateCheckResult?.status === "update_available" && (
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/[0.07] p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
            <div className="space-y-1 min-w-0">
              <div className="flex items-center gap-2 text-xs font-semibold text-emerald-300">
                <Download className="w-3.5 h-3.5 shrink-0" />
                <span>
                  Red River Sync v{updateCheckResult.version} is available
                </span>
              </div>
              {updateCheckResult.body && (
                <p className="text-xs text-zinc-300 leading-relaxed whitespace-pre-line">
                  {updateCheckResult.body}
                </p>
              )}
              {updateCheckResult.date && (
                <div className="font-mono-tech text-[11px] text-zinc-500">
                  Published {updateCheckResult.date}
                </div>
              )}
            </div>

            <button
              type="button"
              disabled={installingAppUpdate}
              onClick={() => void downloadAndInstallUpdate()}
              className="px-4 py-2 rounded-xl bg-emerald-400 hover:bg-emerald-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50 shrink-0"
            >
              {installingAppUpdate
                ? "Downloading & Installing..."
                : "Download & Restart"}
            </button>
          </div>
        )}

        {updateCheckResult?.status === "up_to_date" && (
          <div className="rounded-xl bg-emerald-500/[0.06] border border-emerald-500/20 px-4 py-3 text-xs text-emerald-300 flex items-center gap-2">
            <CheckCircle2 className="w-4 h-4 shrink-0" />
            <span>
              Red River Sync v{updateCheckResult.current_version} is up to date.
            </span>
          </div>
        )}

        {updateCheckResult?.status === "unconfigured" && (
          <div className="rounded-xl bg-sky-500/[0.06] border border-sky-500/20 px-4 py-3 text-xs text-sky-200 flex items-start gap-2">
            <Info className="w-4 h-4 text-sky-400 shrink-0 mt-0.5" />
            <span>{updateCheckResult.reason}</span>
          </div>
        )}
      </section>

      {/* 8. Maintenance */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5">
        <div className="space-y-1">
          <div className="flex items-center gap-2.5">
            <Trash2 className="w-4 h-4 text-amber-400" />
            <h2 className="text-sm font-semibold text-white">Maintenance</h2>
          </div>
          <p className="text-xs text-zinc-400 leading-relaxed">
            Clean up cached mod archives or reset local tracking data without
            touching{" "}
            <span className="font-mono-tech text-zinc-300">settings.json</span>{" "}
            or{" "}
            <span className="font-mono-tech text-zinc-300">backups/</span>.
          </p>
        </div>

        {vanillaMode && (
          <div className="rounded-xl border border-amber-500/25 bg-amber-500/[0.07] px-4 py-3 text-xs text-amber-200 flex items-center gap-2">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
            <span>
              Maintenance actions are disabled while Vanilla Mode is active so
              your restored mod snapshot stays protected.
            </span>
          </div>
        )}

        <div className="divide-y divide-white/[0.06] rounded-xl border border-white/[0.07] bg-white/[0.01]">
          {/* Clear Download Cache */}
          <div className="p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
            <div className="space-y-1 min-w-0">
              <div className="text-xs font-semibold text-white">
                Clear Download Cache
              </div>
              <p className="text-xs text-zinc-400 leading-relaxed">
                Deletes cached archives under{" "}
                <span className="font-mono-tech text-zinc-300">archives/</span>{" "}
                to free disk space. Installed mods, the Deployment Ledger, and
                your Staging Area stay intact.
              </p>
            </div>

            <div className="flex items-center gap-2 shrink-0">
              {confirmClearCache && !vanillaMode ? (
                <>
                  <button
                    type="button"
                    disabled={
                      vanillaMode || clearingArchiveCache || Boolean(busyAction)
                    }
                    onClick={() => {
                      setConfirmClearCache(false);
                      void clearArchiveCache();
                    }}
                    className="px-3 py-1.5 rounded-lg bg-amber-400 hover:bg-amber-300 text-zinc-950 text-xs font-semibold transition cursor-pointer disabled:opacity-40"
                  >
                    Confirm Clear Cache
                  </button>
                  <button
                    type="button"
                    disabled={clearingArchiveCache}
                    onClick={() => setConfirmClearCache(false)}
                    className="px-3 py-1.5 rounded-lg border border-white/15 text-zinc-300 hover:bg-white/[0.06] text-xs font-medium transition cursor-pointer"
                  >
                    Cancel
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  disabled={
                    vanillaMode || clearingArchiveCache || Boolean(busyAction)
                  }
                  onClick={() => {
                    setConfirmResetTracking(false);
                    setConfirmClearCache(true);
                  }}
                  className="px-3.5 py-2 rounded-xl border border-white/10 text-xs text-zinc-200 hover:bg-white/[0.06] transition cursor-pointer disabled:opacity-40 inline-flex items-center gap-1.5"
                >
                  <Trash2 className="w-3.5 h-3.5 text-amber-400" />
                  <span>
                    {clearingArchiveCache
                      ? "Clearing..."
                      : "Clear Download Cache"}
                  </span>
                </button>
              )}
            </div>
          </div>

          {/* Reset Mod Tracking */}
          <div className="p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
            <div className="space-y-1 min-w-0">
              <div className="text-xs font-semibold text-white">
                Reset Mod Tracking
              </div>
              <p className="text-xs text-zinc-400 leading-relaxed">
                Deletes{" "}
                <span className="font-mono-tech text-zinc-300">
                  ledger.json
                </span>{" "}
                and the Staging Area (
                <span className="font-mono-tech text-zinc-300">staged/</span>).
                Files already in your game folder,{" "}
                <span className="font-mono-tech text-zinc-300">
                  settings.json
                </span>
                , and{" "}
                <span className="font-mono-tech text-zinc-300">backups/</span>{" "}
                are preserved.
              </p>
            </div>

            <div className="flex items-center gap-2 shrink-0">
              {confirmResetTracking && !vanillaMode ? (
                <>
                  <button
                    type="button"
                    disabled={
                      vanillaMode || resettingModTracking || Boolean(busyAction)
                    }
                    onClick={() => {
                      setConfirmResetTracking(false);
                      void resetModTracking();
                    }}
                    className="px-3 py-1.5 rounded-lg bg-rose-500 hover:bg-rose-400 text-white text-xs font-semibold transition cursor-pointer disabled:opacity-40"
                  >
                    Confirm Reset Tracking
                  </button>
                  <button
                    type="button"
                    disabled={resettingModTracking}
                    onClick={() => setConfirmResetTracking(false)}
                    className="px-3 py-1.5 rounded-lg border border-white/15 text-zinc-300 hover:bg-white/[0.06] text-xs font-medium transition cursor-pointer"
                  >
                    Cancel
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  disabled={
                    vanillaMode || resettingModTracking || Boolean(busyAction)
                  }
                  onClick={() => {
                    setConfirmClearCache(false);
                    setConfirmResetTracking(true);
                  }}
                  className="px-3.5 py-2 rounded-xl border border-rose-500/30 bg-rose-500/10 hover:bg-rose-500/20 text-xs text-rose-200 font-medium transition cursor-pointer disabled:opacity-40 inline-flex items-center gap-1.5"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  <span>
                    {resettingModTracking
                      ? "Resetting..."
                      : "Reset Mod Tracking"}
                  </span>
                </button>
              )}
            </div>
          </div>
        </div>
      </section>
    </form>
  );
}
