import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Archive,
  ExternalLink,
  Plus,
  Search,
  Trash2,
  XCircle,
} from "lucide-react";

import {
  nextModLoadOrder,
  parseNexusModUrl,
  slugifyModId,
} from "../lib/curatorDraft";
import { isTauriRuntime, nexusFilePageUrl, tauriApi } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  ArchiveInspection,
  InstallRule,
  InstallRuleMismatch,
  InstallTarget,
  ModEntry,
  NexusModFile,
} from "../types";
import { RecentDownloadsPicker } from "./RecentDownloadsPicker";

export function CuratorAddModCard() {
  const manifest = useAppStore((s) => s.manifest);
  const curatorDraft = useAppStore((s) => s.curatorDraft);
  const settings = useAppStore((s) => s.settings);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const recentDownloads = useAppStore((s) => s.recentDownloads);
  const loadingRecentDownloads = useAppStore((s) => s.loadingRecentDownloads);
  const armedCuratorDrop = useAppStore((s) => s.armedCuratorDrop);
  const droppedAddModArchivePath = useAppStore(
    (s) => s.droppedAddModArchivePath,
  );
  const applyingCuratorModId = useAppStore((s) => s.applyingCuratorModId);

  const refreshRecentDownloads = useAppStore((s) => s.refreshRecentDownloads);
  const setArmedCuratorDrop = useAppStore((s) => s.setArmedCuratorDrop);
  const setDroppedAddModArchivePath = useAppStore(
    (s) => s.setDroppedAddModArchivePath,
  );
  const addModToCuratorDraft = useAppStore((s) => s.addModToCuratorDraft);
  const removeAddedModFromCuratorDraft = useAppStore(
    (s) => s.removeAddedModFromCuratorDraft,
  );
  const openExternal = useAppStore((s) => s.openExternal);

  const [nexusUrl, setNexusUrl] = useState("");
  const [fetchingMeta, setFetchingMeta] = useState(false);
  const [metaError, setMetaError] = useState<string | null>(null);
  const [gameDomain, setGameDomain] = useState("incursionredriver");
  const [nexusModId, setNexusModId] = useState<number>(0);
  const [nexusFiles, setNexusFiles] = useState<NexusModFile[]>([]);

  const [modId, setModId] = useState("");
  const [name, setName] = useState("");
  const [author, setAuthor] = useState("");
  const [version, setVersion] = useState("");
  const [fileId, setFileId] = useState<number>(0);
  const [loadOrder, setLoadOrder] = useState<number>(() =>
    nextModLoadOrder(manifest),
  );
  const [requiresMerge, setRequiresMerge] = useState(false);
  const [optional, setOptional] = useState(false);
  const [ue4ssRequirement, setUe4ssRequirement] = useState("");
  const [installRules, setInstallRules] = useState<InstallRule[]>([]);

  const [pickerOpen, setPickerOpen] = useState(false);
  const [selectedArchivePath, setSelectedArchivePath] = useState<string | null>(
    null,
  );
  const [inspecting, setInspecting] = useState(false);
  const [inspection, setInspection] = useState<ArchiveInspection | null>(null);
  const [inspectError, setInspectError] = useState<string | null>(null);
  const [layoutMismatch, setLayoutMismatch] =
    useState<InstallRuleMismatch | null>(null);

  const hasNexusKey = Boolean(settings.nexus_api_key?.trim());
  const isArmed = armedCuratorDrop?.kind === "add_mod";

  useEffect(() => {
    setLoadOrder(nextModLoadOrder(manifest));
  }, [manifest?.mods.length]);

  const inspectArchive = async (archivePath: string) => {
    if (!isTauriRuntime()) return;
    setSelectedArchivePath(archivePath);
    setInspecting(true);
    setInspectError(null);
    setLayoutMismatch(null);
    try {
      const result = await tauriApi.inspectModArchive(archivePath);
      setInspection(result);
      setInstallRules(result.suggested_install_rules);
      setUe4ssRequirement(result.suggested_ue4ss_requirement ?? "");
      setPickerOpen(false);
      if (useAppStore.getState().armedCuratorDrop?.kind === "add_mod") {
        setArmedCuratorDrop(null);
      }
    } catch (err) {
      setInspection(null);
      setInspectError(err instanceof Error ? err.message : String(err));
    } finally {
      setInspecting(false);
    }
  };

  useEffect(() => {
    if (droppedAddModArchivePath) {
      const path = droppedAddModArchivePath;
      setDroppedAddModArchivePath(null);
      void inspectArchive(path);
    }
  }, [droppedAddModArchivePath]);

  const handleFetchMetadata = async () => {
    const parsed = parseNexusModUrl(nexusUrl);
    if (!parsed) {
      setMetaError(
        "Enter a valid Nexus Mods URL (e.g. https://www.nexusmods.com/incursionredriver/mods/250).",
      );
      return;
    }
    if (!isTauriRuntime()) return;
    setFetchingMeta(true);
    setMetaError(null);
    try {
      const res = await tauriApi.fetchNexusModInfo(
        parsed.game_domain,
        parsed.mod_id,
      );
      setGameDomain(res.info.game_domain);
      setNexusModId(res.info.mod_id);
      setNexusFiles(res.files);
      setName(res.info.name);
      setAuthor(res.info.author);
      setModId(slugifyModId(res.info.name));
      setLoadOrder(nextModLoadOrder(manifest));

      const preferredFile =
        (parsed.file_id
          ? res.files.find((f) => f.file_id === parsed.file_id)
          : undefined) ??
        res.files.find(
          (f) => f.category_name?.toUpperCase() === "MAIN",
        ) ??
        res.files[0];

      if (preferredFile) {
        setFileId(preferredFile.file_id);
        setVersion(preferredFile.version.trim() || res.info.version);
      } else {
        setFileId(parsed.file_id ?? 0);
        setVersion(res.info.version);
      }
    } catch (err) {
      setMetaError(err instanceof Error ? err.message : String(err));
    } finally {
      setFetchingMeta(false);
    }
  };

  const trimmedId = modId.trim();
  const isDuplicateId = Boolean(
    trimmedId && manifest?.mods.some((m) => m.id === trimmedId),
  );
  const hasInvalidUe4ssRule = installRules.some((r) => {
    if (r.to !== "ue4ss_mods") return false;
    const cleaned = r.from.trim().replace(/\\/g, "/");
    return !cleaned || cleaned === "." || cleaned === "./";
  });

  const canSubmit =
    Boolean(manifest) &&
    !vanillaMode &&
    !applyingCuratorModId &&
    Boolean(selectedArchivePath) &&
    Boolean(inspection) &&
    trimmedId.length > 0 &&
    !isDuplicateId &&
    name.trim().length > 0 &&
    version.trim().length > 0 &&
    nexusModId > 0 &&
    fileId > 0 &&
    installRules.length > 0 &&
    !hasInvalidUe4ssRule;

  const handleAddSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!canSubmit || !selectedArchivePath || !inspection) return;

    const entry: ModEntry = {
      id: trimmedId,
      name: name.trim(),
      author: author.trim() || "Unknown",
      version: version.trim(),
      enabled: true,
      load_order: Number.isFinite(loadOrder) ? Math.max(0, Math.round(loadOrder)) : 10,
      requires_merge: requiresMerge,
      source: {
        type: "nexus",
        game_domain: gameDomain.trim() || "incursionredriver",
        mod_id: nexusModId,
        file_id: fileId,
      },
      sha256: inspection.sha256,
      install_rules: installRules.map((r) => ({
        from: r.from.trim(),
        to: r.to,
        ...(r.to === "ue4ss_mods"
          ? { enable_in_mods_txt: r.enable_in_mods_txt ?? true }
          : {}),
      })),
      configs: [],
      ...(optional ? { optional: true } : {}),
      ...(ue4ssRequirement.trim()
        ? { ue4ss_requirement: ue4ssRequirement.trim() }
        : {}),
    };

    setLayoutMismatch(null);
    const outcome = await addModToCuratorDraft(entry, selectedArchivePath);
    if (outcome?.status === "layout_mismatch") {
      setLayoutMismatch(outcome.mismatch);
      return;
    }
    if (outcome?.status === "applied") {
      // Reset form for the next mod
      setNexusUrl("");
      setNexusFiles([]);
      setNexusModId(0);
      setModId("");
      setName("");
      setAuthor("");
      setVersion("");
      setFileId(0);
      setRequiresMerge(false);
      setOptional(false);
      setUe4ssRequirement("");
      setInstallRules([]);
      setSelectedArchivePath(null);
      setInspection(null);
      setInspectError(null);
      setLayoutMismatch(null);
    }
  };

  const addedMods =
    curatorDraft && manifest
      ? manifest.mods.filter((m) => curatorDraft.added_mod_ids.includes(m.id))
      : [];

  return (
    <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5">
      <div className="space-y-1">
        <div className="flex items-center gap-2">
          <Plus className="w-4 h-4 text-violet-400" />
          <h2 className="text-sm font-semibold text-white">Add Mod Entry</h2>
        </div>
        <p className="text-xs text-zinc-400 leading-relaxed">
          Paste a Nexus Mods URL to fetch metadata and files, then pick a recent
          download or drop the archive to hash, infer{" "}
          <span className="font-mono-tech text-zinc-300">install_rules</span>,
          and install it into your Curator Draft.
        </p>
      </div>

      {/* Step 1: Nexus URL lookup */}
      <div className="space-y-2">
        <div className="flex flex-col sm:flex-row gap-2">
          <input
            type="text"
            value={nexusUrl}
            onChange={(e) => {
              setNexusUrl(e.target.value);
              setMetaError(null);
            }}
            placeholder="https://www.nexusmods.com/incursionredriver/mods/250"
            className="flex-1 px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
          />
          <button
            type="button"
            disabled={!hasNexusKey || fetchingMeta || !nexusUrl.trim()}
            onClick={() => void handleFetchMetadata()}
            className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 inline-flex items-center justify-center gap-2 shrink-0"
          >
            <Search
              className={`w-3.5 h-3.5 ${fetchingMeta ? "animate-pulse" : ""}`}
            />
            <span>{fetchingMeta ? "Fetching..." : "Fetch Nexus Info"}</span>
          </button>
        </div>

        {metaError && (
          <div className="text-xs text-rose-300 flex items-center gap-1.5">
            <XCircle className="w-3.5 h-3.5 shrink-0" />
            <span>{metaError}</span>
          </div>
        )}
      </div>

      {/* Step 2: File selector + Open on Nexus + Pick/Drop Archive */}
      <div className="rounded-xl border border-white/[0.07] bg-black/20 p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-xs font-medium text-zinc-200">
            Mod Archive Inspection
          </span>
          <div className="flex flex-wrap items-center gap-2">
            {nexusModId > 0 && fileId > 0 && (
              <button
                type="button"
                onClick={() =>
                  void openExternal(
                    nexusFilePageUrl(gameDomain, nexusModId, fileId),
                  )
                }
                className="px-3 py-1.5 rounded-lg border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer inline-flex items-center gap-1.5"
              >
                <span>Open on Nexus</span>
                <ExternalLink className="w-3 h-3" />
              </button>
            )}
            <button
              type="button"
              disabled={inspecting}
              onClick={() => {
                if (pickerOpen) {
                  setPickerOpen(false);
                  if (isArmed) setArmedCuratorDrop(null);
                } else {
                  setPickerOpen(true);
                  setArmedCuratorDrop({ kind: "add_mod" });
                  void refreshRecentDownloads();
                }
              }}
              className={`px-3 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer inline-flex items-center gap-1.5 ${
                pickerOpen || isArmed
                  ? "bg-violet-400 hover:bg-violet-300 text-zinc-950"
                  : "bg-white/10 hover:bg-white/15 text-zinc-100"
              }`}
            >
              <Archive className="w-3.5 h-3.5" />
              <span>
                {inspecting
                  ? "Inspecting..."
                  : pickerOpen
                    ? "Close Picker"
                    : selectedArchivePath
                      ? "Change Archive"
                      : "Pick or Drop Archive"}
              </span>
            </button>
          </div>
        </div>

        {pickerOpen && (
          <RecentDownloadsPicker
            files={recentDownloads}
            loading={loadingRecentDownloads}
            disabled={inspecting}
            prompt="Choose a recent download or drag-and-drop an archive onto this window"
            emptyMessage="No recent archives found in your Downloads folder."
            onRefresh={() => void refreshRecentDownloads()}
            onSelect={(dl) => void inspectArchive(dl.path)}
          />
        )}

        {inspectError && (
          <div className="rounded-xl border border-rose-500/30 bg-rose-500/[0.08] p-3 text-xs text-rose-200 flex items-start gap-2">
            <AlertTriangle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
            <span className="leading-relaxed">{inspectError}</span>
          </div>
        )}

        {inspection && selectedArchivePath && (
          <div className="text-[11px] text-zinc-400 space-y-1">
            <div>
              <span className="text-zinc-500">Archive: </span>
              <span className="font-mono-tech text-zinc-200 break-all">
                {selectedArchivePath}
              </span>
            </div>
            <div>
              <span className="text-zinc-500">SHA-256: </span>
              <span className="font-mono-tech text-emerald-300">
                {inspection.sha256.slice(0, 16)}…
              </span>
              <span className="text-zinc-500 ml-3">Top-level: </span>
              <span className="font-mono-tech text-zinc-300">
                {inspection.top_level_entries.join(", ") || "(empty)"}
              </span>
            </div>
            {inspection.warnings.map((w, idx) => (
              <div key={idx} className="text-amber-300 flex items-center gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                <span>{w}</span>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Step 3: Editable ModEntry form */}
      {(nexusModId > 0 || inspection) && (
        <form onSubmit={(e) => void handleAddSubmit(e)} className="space-y-4">
          {nexusFiles.length > 0 && (
            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-nexus-file"
                className="block text-xs text-zinc-400"
              >
                Nexus Target File
              </label>
              <select
                id="add-mod-nexus-file"
                value={fileId || ""}
                onChange={(e) => {
                  const nextId = Number(e.target.value);
                  setFileId(nextId);
                  const chosen = nexusFiles.find((f) => f.file_id === nextId);
                  if (chosen?.version.trim()) {
                    setVersion(chosen.version.trim());
                  }
                }}
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              >
                {nexusFiles.map((f) => (
                  <option
                    key={f.file_id}
                    value={f.file_id}
                    className="bg-zinc-900 text-zinc-100"
                  >
                    {f.name || f.file_name} · v{f.version || "?"} ·{" "}
                    {f.category_name ?? "FILE"} · #{f.file_id}
                  </option>
                ))}
              </select>
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-id"
                className="block text-xs text-zinc-400"
              >
                Mod ID (unique slug)
              </label>
              <input
                id="add-mod-id"
                type="text"
                value={modId}
                onChange={(e) => setModId(e.target.value)}
                placeholder="e.g. show-me-the-keys"
                className={`w-full px-3 py-2 rounded-xl bg-white/[0.04] border font-mono-tech text-xs text-zinc-100 focus:outline-none ${
                  isDuplicateId
                    ? "border-rose-500/60"
                    : "border-white/[0.08] focus:border-white/25"
                }`}
              />
              {isDuplicateId && (
                <p className="text-[11px] text-rose-300">
                  A Mod Entry with ID &ldquo;{trimmedId}&rdquo; already exists.
                </p>
              )}
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-name"
                className="block text-xs text-zinc-400"
              >
                Display Name
              </label>
              <input
                id="add-mod-name"
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="e.g. ShowMeTheKeys"
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-author"
                className="block text-xs text-zinc-400"
              >
                Author
              </label>
              <input
                id="add-mod-author"
                type="text"
                value={author}
                onChange={(e) => setAuthor(e.target.value)}
                placeholder="Mod author"
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-version"
                className="block text-xs text-zinc-400"
              >
                Version
              </label>
              <input
                id="add-mod-version"
                type="text"
                value={version}
                onChange={(e) => setVersion(e.target.value)}
                placeholder="e.g. 1.0.0"
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-file-id"
                className="block text-xs text-zinc-400"
              >
                Nexus File ID
              </label>
              <input
                id="add-mod-file-id"
                type="number"
                min={1}
                value={fileId || ""}
                onChange={(e) => setFileId(Number(e.target.value) || 0)}
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-load-order"
                className="block text-xs text-zinc-400"
              >
                Load Order
              </label>
              <input
                id="add-mod-load-order"
                type="number"
                min={0}
                value={loadOrder}
                onChange={(e) => setLoadOrder(Number(e.target.value) || 0)}
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="add-mod-ue4ss-req"
                className="block text-xs text-zinc-400"
              >
                UE4SS Requirement (optional semver range)
              </label>
              <input
                id="add-mod-ue4ss-req"
                type="text"
                value={ue4ssRequirement}
                onChange={(e) => setUe4ssRequirement(e.target.value)}
                placeholder="e.g. >=3.0.0"
                className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="flex flex-wrap items-end gap-4 pb-2">
              <label className="inline-flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={requiresMerge}
                  onChange={(e) => setRequiresMerge(e.target.checked)}
                  className="rounded border-white/20 bg-white/5"
                />
                <span>Requires IRR Mod Merger (Merge Input)</span>
              </label>
              <label className="inline-flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={optional}
                  onChange={(e) => setOptional(e.target.checked)}
                  className="rounded border-white/20 bg-white/5"
                />
                <span>Client-side / Optional</span>
              </label>
            </div>
          </div>

          {/* Editable install_rules */}
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="text-xs text-zinc-400">Install Rules</span>
              <button
                type="button"
                onClick={() =>
                  setInstallRules((prev) => [
                    ...prev,
                    { from: ".", to: "paks_mods" },
                  ])
                }
                className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] cursor-pointer inline-flex items-center gap-1"
              >
                <Plus className="w-3 h-3" />
                <span>Add Rule</span>
              </button>
            </div>

            {installRules.length === 0 ? (
              <div className="text-[11px] text-zinc-500">
                Inspect an archive or click Add Rule to define install_rules.
              </div>
            ) : (
              <div className="space-y-2">
                {installRules.map((rule, idx) => (
                  <div
                    key={idx}
                    className="flex flex-col sm:flex-row sm:items-center gap-2 rounded-xl border border-white/[0.07] bg-black/25 p-2.5"
                  >
                    <input
                      type="text"
                      value={rule.from}
                      onChange={(e) => {
                        const val = e.target.value;
                        setInstallRules((prev) =>
                          prev.map((r, i) =>
                            i === idx ? { ...r, from: val } : r,
                          ),
                        );
                      }}
                      placeholder="Archive relative path (e.g. ShowMeTheKeys)"
                      className="flex-1 px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 focus:outline-none focus:border-white/25"
                    />
                    <select
                      value={rule.to}
                      onChange={(e) => {
                        const to = e.target.value as InstallTarget;
                        setInstallRules((prev) =>
                          prev.map((r, i) =>
                            i === idx
                              ? {
                                  ...r,
                                  to,
                                  enable_in_mods_txt:
                                    to === "ue4ss_mods"
                                      ? r.enable_in_mods_txt ?? true
                                      : undefined,
                                }
                              : r,
                          ),
                        );
                      }}
                      className="px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-200 focus:outline-none"
                    >
                      <option value="paks_mods" className="bg-zinc-900">
                        paks_mods
                      </option>
                      <option value="logic_mods" className="bg-zinc-900">
                        logic_mods
                      </option>
                      <option value="ue4ss_mods" className="bg-zinc-900">
                        ue4ss_mods
                      </option>
                    </select>
                    {rule.to === "ue4ss_mods" && (
                      <label className="inline-flex items-center gap-1.5 text-[11px] text-zinc-300 shrink-0 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={rule.enable_in_mods_txt ?? true}
                          onChange={(e) => {
                            const checked = e.target.checked;
                            setInstallRules((prev) =>
                              prev.map((r, i) =>
                                i === idx
                                  ? { ...r, enable_in_mods_txt: checked }
                                  : r,
                              ),
                            );
                          }}
                        />
                        <span>mods.txt</span>
                      </label>
                    )}
                    <button
                      type="button"
                      onClick={() =>
                        setInstallRules((prev) =>
                          prev.filter((_, i) => i !== idx),
                        )
                      }
                      className="p-1.5 rounded-lg text-zinc-400 hover:text-rose-300 hover:bg-rose-500/10 cursor-pointer shrink-0"
                      aria-label="Remove install rule"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}

            {hasInvalidUe4ssRule && (
              <div className="text-[11px] text-rose-300">
                Every <span className="font-mono-tech">ue4ss_mods</span> rule
                must end in a real folder name (not &ldquo;.&rdquo; or empty).
              </div>
            )}
          </div>

          {layoutMismatch && (
            <div className="rounded-xl border border-rose-500/30 bg-rose-500/[0.08] p-3 text-xs text-rose-200 space-y-1">
              <div className="font-semibold">Archive layout mismatch</div>
              <div className="text-[11px]">
                Missing: {layoutMismatch.missing_from.join(", ")} · Top-level:{" "}
                {layoutMismatch.archive_top_level.join(", ") || "(empty)"}
              </div>
            </div>
          )}

          <div className="flex justify-end">
            <button
              type="submit"
              disabled={!canSubmit}
              className="px-4 py-2.5 rounded-xl bg-violet-400 hover:bg-violet-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 inline-flex items-center gap-2"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>
                {applyingCuratorModId === trimmedId && trimmedId
                  ? "Installing..."
                  : "Install & Add to Draft"}
              </span>
            </button>
          </div>
        </form>
      )}

      {/* Added in Draft list */}
      {addedMods.length > 0 && (
        <div className="space-y-2 pt-2 border-t border-white/[0.06]">
          <div className="text-xs font-medium text-zinc-300">
            Added in Draft ({addedMods.length})
          </div>
          <div className="rounded-xl border border-white/[0.07] bg-black/25 divide-y divide-white/[0.06]">
            {addedMods.map((mod) => (
              <div
                key={mod.id}
                className="px-4 py-3 flex items-center justify-between gap-3"
              >
                <div className="min-w-0 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-medium text-white">
                      {mod.name}
                    </span>
                    <span className="px-2 py-0.5 rounded-full border border-violet-400/30 bg-violet-500/15 text-violet-200 text-[10px] font-medium">
                      Added in Draft
                    </span>
                  </div>
                  <div className="text-[11px] font-mono-tech text-zinc-400">
                    {mod.id} · v{mod.version}
                    {mod.source.type === "nexus"
                      ? ` · #${mod.source.file_id}`
                      : ""}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={vanillaMode || applyingCuratorModId === mod.id}
                  onClick={() => void removeAddedModFromCuratorDraft(mod.id)}
                  className="px-3 py-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 hover:bg-rose-500/20 text-rose-200 text-xs font-medium transition cursor-pointer disabled:opacity-40 inline-flex items-center gap-1.5 shrink-0"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Remove</span>
                </button>
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
