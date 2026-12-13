# Red River Sync — v1 Implementation Tickets

Each ticket is a self-contained tracer bullet with explicit blocking edges. Work tickets in dependency order (using `/tdd` + `/code-review` per ticket, clearing context between tickets).

```mermaid
flowchart TD
    T1["T1: Tauri v2 + React Scaffold & macOS Mock Sandbox"]
    T2["T2: Staging Area, Archive Extractor & Deployment Ledger"]
    T3["T3: UE4SS, Pak & Config Deployers + Vanilla Mode"]
    T4["T4: Squad Pack Manifest Fetcher & Diff Engine"]
    T5["T5: Nexus API Client, Dynamic nxm:// & Drag-Drop Intake"]
    T6["T6: IRR Mod Merger Runner & Merge Fingerprint"]
    T7["T7: Variant B UI — Sync, Mods & Settings Views"]
    T8["T8: Curator Mode (Update Checker & Local Export)"]
    T9["T9: Steam Launch Guard, Auto-Updater & Windows CI"]

    T1 --> T2
    T1 --> T4
    T2 --> T3
    T3 --> T6
    T4 --> T5
    T2 --> T5
    T4 --> T7
    T5 --> T7
    T6 --> T7
    T4 --> T8
    T5 --> T8
    T7 --> T9
    T8 --> T9
```

---

## T1 — Tauri v2 + React Scaffold & `GamePlatform` Abstraction
- **Blocked by:** None
- **Scope:**
  - Initialize Tauri v2 + React 19 + TypeScript + Tailwind CSS v4 in `red-river-sync`.
  - Configure `tauri-plugin-single-instance` (registered first with `deep-link` feature) and `tauri-plugin-deep-link` (no static `schemes` in `tauri.conf.json`, per ADR 0003).
  - Define Rust `GamePlatform` trait with:
    - Windows implementation: Steam `libraryfolders.vdf` + `appmanifest_*.acf` (`buildid`) + auto-detect `Test_C` vs `IncursionRedRiver` project subfolder.
    - macOS implementation: Mock game sandbox generator (`create_mock_game_dir`) with synthetic `appmanifest`, `Content/Paks/~mods`, and `Binaries/Win64/ue4ss`.
- **Done when:** `cargo test` passes unit tests for VDF/ACF parsing and subfolder detection, and `pnpm tauri dev` boots the empty shell on macOS.

## T2 — Staging Area, Archive Extractor & Deployment Ledger
- **Blocked by:** T1
- **Scope:**
  - Implement SHA-256 hashing and `.zip` / `.7z` extraction into `%AppData%/RedRiverSync/staged/<mod-id>/<version>/`.
  - Implement `DeploymentLedger` (`ledger.json`) persistence and atomic writes.
  - Implement pre-existing unmanaged file detector & quarantine backup (`backups/pre-existing/`).
- **Done when:** Unit/integration tests verify archive extraction, SHA-256 mismatch rejection, ledger read/write, and quarantine backup against a temp game dir.

## T3 — UE4SS, Pak & Synced Config Deployers + Vanilla Mode
- **Blocked by:** T2
- **Scope:**
  - Deploy `.pak`/`.ucas`/`.utoc` into `Content/Paks/~mods/` and `LogicMods/` with ledger tracking.
  - Deploy UE4SS runtime (`dwmapi.dll`, `ue4ss/`) and Lua mods into `ue4ss/Mods/`.
  - Implement `mods.txt` parser/writer (`ModName : 1/0`, preserving `;` comments, keeping `BPModLoaderMod : 1` near top and `Keybinds : 1` at bottom).
  - Implement **Synced Configs** deployer (`always_sync` with timestamped backup vs. `seed_once`).
  - Implement **Vanilla Mode** toggle (removes all ledger-tracked files cleanly and restores them from Staging Area).
- **Done when:** Full round-trip tests pass: deploy → verify game dir & `mods.txt` → enable Vanilla Mode (dir clean) → disable Vanilla Mode (fully restored).

## T4 — Squad Pack Manifest Fetcher & Diff Engine
- **Blocked by:** T1
- **Scope:**
  - Define strongly-typed Rust + TS structs for `manifest.json` (`schema_version: 1`, tagged `source` union supporting `nexus` and future `direct`).
  - Fetch `manifest.json` and raw config files from GitHub (public by default, optional PAT header).
  - Implement pure **Diff Engine** comparing `SquadPackManifest` against local `DeploymentLedger` + `SteamBuildId` → produces `SyncReport` (missing mods, outdated mods, config drift, `merge_required`, `build_mismatch`).
- **Done when:** Table-driven tests cover every diff state (clean, missing, outdated, config drift, stale Merge Fingerprint, Steam build mismatch).

## T5 — Nexus API Client, Dynamic `nxm://` Handler & Drag-Drop Intake
- **Blocked by:** T2, T4
- **Scope:**
  - Implement Nexus Mods v1 API client (`apikey` header, `/v1/users/validate.json` for "Verify Key", `/v1/games/{domain}/mods/{id}/files/{fid}/download_link.json?key=&expires=`, rate-limit header tracking).
  - Implement `nxm://` URL parser (`game_domain`, `mod_id`, `file_id`, `key`, `expires`, `user_id`) wired to `tauri-plugin-deep-link` + single-instance forwarding.
  - Implement Windows `HKCU\Software\Classes\nxm` dynamic register/unregister with prior-handler snapshot & restore (plus macOS dev-mode `nxm://` simulator command).
  - Implement drag-and-drop archive intake (hashes dropped `.zip`/`.7z`, matches against manifest `sha256`, stages & deploys).
- **Done when:** Tests verify `nxm://` parsing, Nexus API error handling (`400`/`403`/`410`/`429`), registry snapshot/restore logic, and drag-and-drop SHA-256 matching.

## T6 — IRR Mod Merger Runner & Merge Fingerprint
- **Blocked by:** T3
- **Scope:**
  - Implement deterministic **Merge Fingerprint** (SHA-256 of sorted active `requires_merge` mods + versions + synced config hashes).
  - Implement `.NET 8.0 Runtime` detection on Windows (mockable on macOS).
  - Implement `run_irr_mod_merger`: spawns `irr-mod-merger.exe` in a visible Windows terminal, awaits exit, verifies `pakchunk999-irrmm_P` timestamp/existence in `Content/Paks/`, records it in `DeploymentLedger`, and updates `merge_fingerprint`.
- **Done when:** Tests verify fingerprint invalidation on merge-input changes and full mock merger execution + output verification.

## T7 — Variant B Frontend (Sync, Mods & Settings Views)
- **Blocked by:** T4, T5, T6
- **Scope:**
  - Build production React UI matching **Variant B (Minimalist Focus Canvas)** from `prototype/ui-direction`:
    - Top sticky pill header (`Sync`, `Mods`, `Curator`, `Settings`) + **Vanilla Mode** toggle.
    - **Sync View:** Hero status banner, Steam build mismatch alert, "Needs Attention" queue with "Download on Nexus →" buttons, expandable "Synced & Ready" rows, drag-and-drop overlay, and "Run IRR Mod Merger" action.
    - **Mods View:** Filterable mod list + `mods.txt` order view.
    - **Settings View:** Game path, Personal API Key + Verify, opt-in `nxm://` toggle, Merger path + `.NET 8.0` status, Squad Pack URL (+ optional PAT), Curator Mode toggle.
- **Done when:** Full end-to-end flow works smoothly on macOS against the mock game sandbox (sync, drag-drop, simulated `nxm://`, mock merge, Vanilla Mode).

## T8 — Curator Mode (Update Checker & Local Export)
- **Blocked by:** T4, T5
- **Scope:**
  - Implement Nexus API update checker for all **Mod Entries** in the active Squad Pack (comparing latest file version vs. pinned version, respecting rate-limit headers).
  - Implement **Export Squad Pack**: snapshots local tuned config files, computes SHA-256 hashes, writes updated `manifest.json` + `configs/` into a chosen local Git folder.
  - Build the **Curator** tab UI (visible only when Curator Mode is toggled on in Settings).
- **Done when:** Tests verify update-diff calculation and exported `manifest.json` round-trips cleanly through the manifest validator.

## T9 — Steam Launch Guard, Auto-Updater & Windows Release CI
- **Blocked by:** T7, T8
- **Scope:**
  - Implement **"Launch Incursion Red River"** button (`steam://rungameid/...`) with soft pre-flight check modal (warn on unsynced mods, stale merge, or Steam build mismatch, with "Launch Anyway" override).
  - Wire `tauri-plugin-updater` + `tauri-plugin-process` in Rust & Settings UI.
  - Add `.github/workflows/release.yml` (`windows-latest` + `tauri-apps/tauri-action`) to build signed Windows installers and publish `latest.json` to GitHub Releases.
- **Done when:** Pre-flight guard tests pass, CI workflow validates cleanly, and a tagged test build produces a Windows `.exe`/`.msi` + `latest.json`.

---

# Mod Updates — Implementation Tickets

Lets squad members bring missing/outdated **Mod Entries** and **UE4SS** up to the versions pinned in the **Squad Pack** without leaving the app (beyond the unavoidable Nexus "Manual Download → Slow Download" click for free accounts).

**Constraints:**
- Every squad member uses a **free** Nexus account. No Premium direct-download API path (per [ADR 0002](adr/0002-git-manifest-and-nxm-guided-downloads.md)).
- Nexus Mods currently disables **Mod Manager Download (`nxm://`)** for *Incursion Red River* (no official Vortex support on Nexus yet), so free-account Nexus downloads use **Manual Download** in the browser paired with an automatic **`Downloads` folder watcher** (plus drag-and-drop fallback). Existing `nxm://` handling is kept intact in case Nexus enables it later.
- Curator in-app updates (bumping pinned mods to newer Nexus files) are planned separately under **Curator In-App Updates & Add-Mod Workflow** (C1–C6) below.
- UE4SS compatibility is declared by the **Curator** per **Mod Entry** and enforced by the app (per [ADR 0004](adr/0004-curator-declared-ue4ss-requirements.md)).

```mermaid
flowchart TD
    U1["U1: Streaming Downloader & Progress Events"]
    U2["U2: Update Queue (Guided Downloads + Watcher)"]
    U3["U3: UE4SS Requirement Validation"]
    U4["U4: UE4SS Install & Update"]

    U1 --> U2
    U1 --> U4
    U3 --> U4
```

Recommended order: **U1 → U2**, then **U3 → U4**. U3 has no blockers and can be worked in parallel with U1/U2.

---

## U1 — Streaming Downloader & Progress Events
- **Blocked by:** None
- **Scope:**
  - Extract a reusable `download_to_archives(url, expected_sha256?, mod_id, app)` in Rust that streams the response to a temp file in `archives/` via `Response::chunk()` (no new `reqwest` `stream` feature needed), replacing the in-memory `response.bytes().await` in `ingest_nxm_link`.
  - Emit a Tauri event `mod-update-progress` with `{ mod_id, stage: "downloading" | "verifying" | "extracting" | "deploying" | "done" | "failed", downloaded_bytes, total_bytes?, message? }`. Throttle `downloading` events (e.g. ≥ 250 ms or ≥ 1% apart).
  - Verify SHA-256 against the target **Mod Entry** before staging; on mismatch delete the temp file and fail with a clear error (archive did not match the pinned version).
  - Always clean up temp files on failure or cancellation.
  - Refactor `ingest_nxm_link` to use the downloader and emit progress for every stage through `stage_and_deploy_mod`.
  - Frontend: subscribe to `mod-update-progress` in the store; show an inline progress bar on the affected row in **Sync View** "Needs Attention" and **Mods View**.
- **Done when:** Tests (with a mock HTTP server or injectable transport) verify that chunked download writes the exact bytes, SHA-256 mismatch removes the temp file and errors, a mid-stream failure leaves no temp file, and progress events arrive in stage order. Downloading a large archive via simulated `nxm://` on macOS shows live progress without freezing the UI.

## U2 — Update Queue (Guided Manual Downloads + `Downloads` Watcher)
- **Blocked by:** U1
- **Scope:**
  - Add an **Update All** action to the **Sync View** "Needs Attention" header (and a per-mod **Update** button) that builds an **Update Queue** from `SyncReport.missing_mods` + `outdated_mods`, limited to enabled Nexus-sourced **Mod Entries** and sorted by `load_order`.
  - Queue state in the store: `items[]` with `{ mod_id, status: "waiting" | "awaiting_download" | "ingesting" | "done" | "skipped" | "failed", error? }` plus an `active_index`.
  - **`Downloads` folder watcher (Rust):**
    - While an **Update Queue** is active, watch the user's `Downloads` folder (defaulting to the OS Downloads directory, overridable in Settings) for new `.zip` / `.7z` / `.rar` archives.
    - Ignore in-progress browser temp files (`.crdownload`, `.part`, `.tmp`) and wait until a completed archive is readable/stable before hashing.
    - When a new archive's SHA-256 matches **any** queued **Mod Entry** (users may download out of order), emit an event / ingest it via `ingest_dropped_archive_with_progress` (emitting U1 `mod-update-progress` stages `verifying` → `extracting` → `deploying` → `done` / `failed`).
    - Unmatched archives in `Downloads` are silently ignored so unrelated downloads aren't touched.
  - Moving through the queue:
    - The active item opens its exact Nexus file page (`nexus_file_page_url`) for **Manual Download** and moves to `awaiting_download`.
    - A watched download, a dropped archive whose SHA-256 matches any queued item, or an incoming `nxm://` link matching any queued item completes that item.
    - On success, refresh the `SyncReport` and auto-open the next `waiting` item's Nexus file page.
    - Stop watching `Downloads` when the queue completes or is cancelled.
  - Controls: **Skip**, **Reopen Page**, **Cancel Queue**. Show a compact queue panel with per-item status, the watched folder path, and overall `n / total`.
  - Errors:
    - Corrupt archive / staging / deploy failure → mark `failed` with the message and continue to the next item.
    - Unreadable/missing `Downloads` folder → show a clear notice in the queue panel (drag-and-drop still works).
  - Keep the queue in memory only. Closing the app drops it, and the `SyncReport` rebuilds it on next launch.
- **Done when:** Store-level tests (or pure queue-reducer tests) cover queue building and ordering, out-of-order SHA-256 matching, skip/cancel, and archive-drop completion; Rust tests verify the `Downloads` watcher ignores `.crdownload`/`.part`/`.tmp` and unmatched files, picks up a newly written matching archive, and stops cleanly on cancel. On macOS/Windows, running the queue with three outdated mods and saving archives into `Downloads` completes the queue and leaves the `SyncReport` clean.

## U3 — UE4SS Requirement Validation
- **Blocked by:** None
- **Scope:**
  - Add an optional `ue4ss_requirement: string` (semver range, e.g. `">=3.0.0, <4.0.0"`) to `ModEntry` in Rust + TS. Keep `schema_version: 1`; a missing field means "not declared".
  - Add a `semver` crate dependency. Parse `manifest.ue4ss.version` leniently (strip leading `v`; treat non-semver strings such as experimental build tags as **unknown**).
  - Derive "depends on UE4SS" from `install_rules`: any rule targeting `ue4ss_mods` or `logic_mods`.
  - Pure `evaluate_ue4ss_compatibility(manifest) -> Ue4ssCompatibilityReport` returning, for each enabled dependent mod, one of: `compatible`, `incompatible { requirement, pinned_ue4ss }`, `undeclared`, `unknown_version`, `invalid_requirement`.
  - Manifest validation rejects a `ue4ss_requirement` that isn't a valid semver range (hard error, so Curator typos are caught on load and export).
  - Include the report in `SquadPackSyncSnapshot` / `SyncReport`. `incompatible` blocks UE4SS install/update (U4) and adds a pre-flight launch warning. `undeclared` / `unknown_version` show soft warnings only.
  - UI:
    - **Sync View:** amber "UE4SS compatibility" alert listing incompatible mods (requirement vs. pinned version).
    - **Mods View:** `UE4SS ≥3.0` style pill per dependent mod with a status colour.
    - **Curator View:** export shows the same report so the Curator sees conflicts before pushing.
  - Curator export round-trips `ue4ss_requirement` unchanged.
- **Done when:** Table-driven tests cover every compatibility status (including pak-only mods being ignored, disabled mods being ignored, `v`-prefixed and experimental UE4SS versions, and invalid ranges rejected at validation), and an exported manifest with requirements round-trips through `parse_and_validate`.

## U4 — UE4SS Install & Update
- **Blocked by:** U1, U3
- **Scope:**
  - **Diff:** extend the diff engine to report UE4SS as `missing` (no `ue4ss` entry in `ledger.mods`) or `outdated` (ledger version ≠ `manifest.ue4ss.version`), and include it in `is_clean` and the launch pre-flight.
  - **Command** `sync_ue4ss`:
    1. Refuse if U3 reports any `incompatible` enabled mod, listing the conflicting mods.
    2. Download the `direct` source via the U1 downloader, verify `manifest.ue4ss.sha256`, and stage into `staged/ue4ss/<version>/`.
    3. Call `deploy_ue4ss_runtime`, then `ledger.record_mod("ue4ss", version, sha256)`.
  - **Cleanup of old-version files:** after deploying, remove files from the previous version that are owned by `UE4SS_MOD_ID` in the ledger and weren't redeployed. **Never** remove `ue4ss/Mods/mods.txt` or any file owned by another mod id (Lua mods live under `ue4ss/Mods/`).
  - **Shared `mods.txt` ownership:** stop `mods.txt` ownership flipping between `ue4ss` and Lua mods in the ledger (e.g. mark it as a shared file that no single-mod cleanup or uninstall removes). Vanilla Mode must still remove and restore it correctly.
  - **Preserve user/curator settings:** keep the existing `UE4SS-settings.ini` across updates unless `manifest.ue4ss.settings_override` is set (validated today but unused), in which case deploy that file. Existing `mods.txt` entries are already preserved by `deploy_ue4ss_runtime`.
  - **Restore on failure:** if staging or deploying fails partway, restore the previous version's files from `staged/ue4ss/<old-version>/` and leave the ledger unchanged.
  - **UI:** UE4SS row in **Sync View** "Needs Attention" (`Missing · v3.0.1` / `v2.5.2 → v3.0.1`) with an **Install / Update UE4SS** button and U1 progress. Disabled with a tooltip while U3 reports conflicts.
- **Done when:** Round-trip tests against a temp game dir verify: fresh install; v1 → v2 update removes stale v1-only runtime files while keeping `mods.txt`, Lua mod folders, and `UE4SS-settings.ini`; an incompatible manifest blocks the update; a simulated deploy failure restores v1 exactly; and Vanilla Mode enable/disable round-trips after an update.

---

# Curator In-App Updates & Add-Mod Workflow — Implementation Tickets

Lets the **Curator** bump existing **Mod Entries** to newer Nexus files and add new mods (such as `ShowMeTheKeys`) without hand-editing `manifest.json` or running `Get-FileHash`. The Curator still downloads each archive from Nexus in the browser. After that, the app hashes it, checks its layout, installs it for local testing, and records it in a **Curator Draft** that is exported as the next **Squad Pack** version.

**Constraints:**
- Free Nexus accounts only: archives come from Manual Download in the browser (no Premium CDN API).
- Reuse the existing `downloads_dir_override` setting (blank = OS `Downloads` folder via `resolve_downloads_dir`) wherever the app looks for downloaded archives.
- Never auto-pick the newest Nexus file. Mods can publish several variants (e.g. *Drugs Plus* `v3 (#769)` → `v1 (#821)`), so the Curator picks the exact target file.
- `manifest.json` stays at `schema_version: 1`, with no new manifest fields in this phase. Squad members on v0.2.x must be able to read every exported manifest.
- No Tauri dialog plugin is installed. Archives are chosen from a recent-downloads list or dropped onto the window.

```mermaid
flowchart TD
    C1["C1: Curator Draft (store-owned, persisted)"]
    C2["C2: Apply Archive to Update Row"]
    C3["C3: Add Mod Entry"]
    C4["C4: Export Draft as Squad Pack"]
    C5["C5: Rollback from Ledger Snapshots"]
    C6["C6: Downloads Filename Auto-Match"]

    C1 --> C2
    C1 --> C3
    C2 --> C4
    C3 --> C4
    C2 --> C5
    C2 --> C6
    C3 --> C6
```

**v0.3.0:** C1 → C2 → C3 → C4 (C3 can run in parallel with C2 once C1 lands).
**v0.3.x:** C5, C6.

---

## C1 — Curator Draft (store-owned, persisted)
- **Blocked by:** None
- **Scope:**
  - **Model:** `CuratorDraft { base_pack_version, base_manifest: SquadPackManifest, manifest: SquadPackManifest, updated_mod_ids: Vec<String>, added_mod_ids: Vec<String> }`. `base_manifest` is the remote manifest the draft started from, so C4 can summarize changes and C1 can detect a stale draft.
  - **Persistence (Rust, new `src-tauri/src/curator_draft.rs`):** `AppDataLayout::curator_draft_path()` (`<app data>/curator-draft.json`) with atomic save, load (missing file = `None`), and clear. `save` runs `manifest.validate()` and rejects invalid drafts. Commands: `load_curator_draft`, `save_curator_draft`, `discard_curator_draft`.
  - **Single source of truth in the store, not in backend commands.** `useAppStore` keeps `remoteManifest` and `curatorDraft`. The existing `manifest` field becomes the *active* manifest: `curatorMode && curatorDraft ? curatorDraft.manifest : remoteManifest`. Every existing command keeps receiving `manifest` from the store (sync configs, merger, Downloads watcher, launch pre-flight, compute diff), so they all agree. No backend command other than the draft commands needs to know drafts exist.
  - The draft is created lazily (a copy of `remoteManifest`) on the first C2/C3 edit. It is ignored, but not deleted, while Curator Mode is off.
  - **Stale draft:** after **Refresh Pack**, if `remoteManifest` differs from `draft.base_manifest` (and is not the Curator's own published export, see C4), show a "Remote Squad Pack changed since you started this draft" warning with **Keep Draft** / **Discard Draft**. No automatic rebasing.
  - **UI:** Curator Draft banner at the top of **Curator View** (`Draft based on v1.0.0 · 6 updated · 1 added`) with **Discard Draft** (confirmation required). A small "Curator Draft active" pill on **Sync View** so the Curator knows the diff is computed against the draft.
- **Done when:** Rust tests cover draft round-trip, missing file → `None`, invalid manifest rejected on save, and discard. Pure TS helpers in `src/lib/curatorDraft.ts` (`resolveActiveManifest`, `isDraftStale`) are covered with `node:test`, in the same style as `tests/updateQueue.test.ts`.

## C2 — Apply Archive to Update Row
- **Blocked by:** C1
- **Scope:**
  - **Pick the target file:** extend `NexusModFile` with `file_name` and `size_kb`. Extend `ModUpdateResult` with `candidate_files[]`: all files with `file_id > pinned_file_id`, excluding `OLD_VERSION`, `ARCHIVED`, and `DELETED` categories, newest first. Default selection is the latest `MAIN` file (the existing `select_latest_main_file` rule). Show name, version, category, and `#file_id`.
  - **Recent downloads (Rust):** `list_recent_downloads(limit)` returns `.zip`/`.7z`/`.rar` files in the resolved Downloads folder (name, path, size, modified), newest first, skipping `.crdownload`/`.part`/`.tmp`.
  - **Shared layout check (Rust, new `src-tauri/src/curator_apply.rs`):** `validate_install_rules(staged_dir, rules) -> Result<(), InstallRuleMismatch { missing_from: Vec<String>, archive_top_level: Vec<String> }>`. Every `install_rules[].from` must exist, and `paks_mods`/`logic_mods` sources must contain at least one `.pak`/`.ucas`/`.utoc`. C3 reuses it.
  - **`apply_curator_mod_update(draft, mod_id, target_file_id, target_version, archive_path)`:**
    1. Refuse in Vanilla Mode and for non-Nexus (`direct`) entries.
    2. Hash the archive and extract it to a temp inspection dir under the app data root. Run `validate_install_rules`. On mismatch, return `InstallRuleMismatch` without touching the game directory, the ledger, or the draft, and remove the temp dir.
    3. Build the updated entry (`version`, `source.file_id`, `sha256`; keep `install_rules`, `configs`, `ue4ss_requirement`). Deploy with the existing `stage_and_deploy_mod` inside `with_locked_ledger`. It already caches the archive in `archives/`, removes files from the old version that weren't redeployed, and calls `record_mod`.
    4. Write the entry into the draft, add `mod_id` to `updated_mod_ids`, save the draft, and return it.
    - Do **not** compute `expected_files` here. C4 export already fingerprints mods from the ledger.
  - **Merge reminder:** because the store recomputes the diff against the draft after each apply, `merge_required` appears on its own when a Merge Input changes. **Curator View** shows "Run IRR Mod Merger before testing in-game" while that is true.
  - **UI (per update row):** target-file selector · **Open on Nexus** (opens the selected `file_id`) · **Apply Archive** opens a small picker with recent downloads, and also *arms* the row so the next window drop goes to this row instead of the squad intake (`DropOverlay` routing). Show U1 progress inline. Once applied, show an `In Draft · v1.3.5 → v1.3.9` pill. On `InstallRuleMismatch`, list the missing `from` paths and the archive's top-level entries.
- **Done when:** Rust integration tests cover: a successful apply (ledger version and files updated, old-version-only files removed, archive cached, draft entry updated); a layout mismatch leaving the game dir, ledger, and draft untouched; Vanilla Mode refusal; and `candidate_files` filtering and default selection (pure function, table-driven).

## C3 — Add Mod Entry
- **Blocked by:** C1 (reuses `validate_install_rules` from C2)
- **Scope:**
  - **Nexus metadata:** `NexusClient::get_mod_info(game_domain, mod_id)` (`/v1/games/{domain}/mods/{id}.json`) → `name`, `author`, `version`. Command `fetch_nexus_mod_info`. Parse Nexus URLs (`https://www.nexusmods.com/{domain}/mods/{id}[?tab=files&file_id={fid}]`) in a pure TS helper, tested with `node:test`.
  - **`inspect_mod_archive(archive_path) -> ArchiveInspection { sha256, top_level_entries, suggested_install_rules, suggested_ue4ss_requirement, warnings }`:** extract to a temp dir, infer, then delete the temp dir. Rules:
    - `ue4ss/Mods/<Folder>/` → `{ from: "ue4ss/Mods/<Folder>", to: "ue4ss_mods", enable_in_mods_txt: true }`
    - `<Folder>/Scripts/` or `<Folder>/dlls/` at any depth → `{ from: "<path>/<Folder>", to: "ue4ss_mods", enable_in_mods_txt: true }`
    - a `LogicMods/` directory → `{ from: "<path>/LogicMods", to: "logic_mods" }`
    - a directory containing `.pak`/`.ucas`/`.utoc` outside `LogicMods/` → `{ from: "<that dir or .>", to: "paks_mods" }`
    - Hybrid archives produce several rules. A UE4SS or LogicMods rule suggests `ue4ss_requirement: ">=3.0.0"` (editable, clearable).
  - **UE4SS folder name guardrail:** the deployed folder name is the last segment of `from`, and `"."` falls back to the mod `id` (`derive_lua_mod_folder_name` in [intake.rs](../src-tauri/src/intake.rs)). Every inferred or edited `ue4ss_mods` rule must therefore end in a real folder name. **Flat archives** (`Scripts/` at the archive root, no mod folder) are a **blocking error** in v0.3.0 with an explanation. Without one, the mod would install to `ue4ss/Mods/<mod-id>/` and not match `mods.txt` or an existing install. See "Explicit UE4SS target folder" under Deferred.
  - **`add_mod_to_curator_draft(draft, entry, archive_path)`:** confirm the archive hash equals `entry.sha256`, run `validate_install_rules` on the extracted archive, check that the resulting draft manifest passes `validate()` (unique `id`, etc.), deploy with `stage_and_deploy_mod` under `with_locked_ledger`, append the entry, add it to `added_mod_ids`, save the draft, and return it. Files already on disk for the mod (e.g. an unmanaged `ue4ss/Mods/ShowMeTheKeys/`) become ledger-tracked.
  - **`remove_added_mod_from_curator_draft(draft, mod_id)`:** allowed only for `added_mod_ids`. Remove ledger-owned files for that mod, prune empty dirs, remove its `mods.txt` entry, drop `ledger.mods[mod_id]`, and remove the entry from the draft.
  - **UI:** **Add Mod Entry** card in **Curator View**. Paste a Nexus URL to fetch metadata and the file list. Pick a recent download or drop an archive to inspect it. Pre-filled editable fields: `id` (slug of name, uniqueness checked), `name`, `author`, `version`, `file_id`, `load_order` (current max + 10), `requires_merge` (default false), `ue4ss_requirement`, and the inferred `install_rules`. **Install & Add to Draft** button. Added rows show an `Added in Draft` pill with **Remove**.
- **Done when:** Rust tests cover inference for PAK-only, `ue4ss/Mods/ShowMeTheKeys/`, `ShowMeTheKeys/Scripts/main.lua` (+ `enabled.txt`), LogicMods, and hybrid archives; the flat-archive blocking error; duplicate `id` rejection; and add → remove round-trips that leave the game dir and ledger as they were.

## C4 — Export Draft as Squad Pack
- **Blocked by:** C2, C3
- **Scope:**
  - **Export Squad Pack** sends the active manifest (the draft, when present). The existing `export_squad_pack_with_ledger` then fingerprints `expected_files` for every entry whose ledger version matches.
  - **Pre-export summary**, computed by a pure TS helper `summarizeDraftChanges(base_manifest, draft.manifest)` (`node:test`): updated entries (old → new version / `file_id`), added entries, and Synced Config count, next to the existing U3 UE4SS compatibility alert.
  - Pre-fill **Pack Version** with a bump from `base_pack_version`: minor if any mod was added, patch otherwise. Editable.
  - **Keep the draft until it is published.** Store the exported `pack_version` on the draft. On the next **Refresh Pack**, if the remote `pack_version` equals it, clear the draft automatically ("Squad Pack v1.1.0 published — draft cleared"). Clearing right after export would make the active manifest fall back to the old remote one and flag the Curator's own install as outdated until they push. A manual **Clear Draft** stays available, with that warning.
- **Done when:** End-to-end Rust test: start from a manifest, apply an update (C2), add a UE4SS mod (C3), export, re-parse the written `manifest.json` with `SquadPackManifest::parse_and_validate`, and check the new `version`/`file_id`/`sha256`, the added entry, and the `expected_files` fingerprints against files on disk.

---

## C5 — Rollback from Ledger Snapshots (v0.3.x)
- **Blocked by:** C2
- **Scope:**
  - **Why snapshots:** adopted mods are staged by game-relative path (`staged/<id>/<version>/<rel_path>`) and have no cached archive, so re-running `install_rules` against an old staged dir does not work for them. Restore from what the ledger recorded instead, mirroring `Ue4ssRollbackSnapshot` in [ue4ss_sync.rs](../src-tauri/src/ue4ss_sync.rs).
  - On the **first** apply per mod, store `rollback_snapshots[mod_id] = { previous_entry, previous_ledger_files: { rel_path → DeployedFile }, previous_ledger_mod }` in the draft.
  - **Collision-safe staging:** switch C2 to `stage_archive_versioned` / `AppDataLayout::staged_dir_versioned(mod_id, version, sha256)` (`staged/<id>/<version>-<sha8>/`), so applying a new archive never overwrites the staged files a snapshot points to (including same-version Nexus re-uploads). Keep `stage_archive` unchanged for existing callers.
  - **`rollback_curator_mod_update(draft, mod_id)`:** remove files currently owned by the mod that aren't in the snapshot, copy each snapshot file back from `layout.root()/source_path` (verifying its SHA-256), restore the ledger file entries and `ledger.mods[mod_id]`, restore the draft entry, and drop the mod from `updated_mod_ids`. If a snapshot source is missing, fail before changing anything and say which files are missing.
  - **UI:** **Rollback** button on rows marked `In Draft`.
- **Done when:** Tests roll back both an archive-installed mod and an **adopted** mod to their exact previous files and ledger state; a missing snapshot source fails without partial changes; staged dirs for two archives with the same version don't collide.

## C6 — Downloads Filename Auto-Match (v0.3.x)
- **Blocked by:** C2, C3
- **Scope:**
  - The Curator can't match by SHA-256 (the new hash isn't known yet), so match by filename. Nexus manual downloads are usually named `<Name>-<mod_id>-<version-with-dashes>-<unix_timestamp>.<ext>`. Parse that in a pure helper and match `mod_id` to update rows (and to the Add Mod form's mod id).
  - In the C2/C3 picker, pin and highlight matched archives. When **Curator View** is focused, refresh `list_recent_downloads` and badge each row that has a matching new download (`Downloaded · ready to apply`). Never apply automatically; the Curator confirms.
  - The naming is a convention, not a guarantee. Unmatched archives stay selectable in the picker.
- **Done when:** Table-driven tests cover typical Nexus filenames (multi-dash names, dotted and dashed versions, `.zip`/`.7z`/`.rar`) and non-Nexus filenames that must not match.

---

# Reliability, Direct GitHub Publishing & Mod Toggles — Implementation Tickets (v0.4.0)

Fixes real-world mod-loading and sync friction discovered during live co-op playtesting: top-level `Content/Paks/` deployment for **IRR Mod Merger** compatibility, automatic detection of manually deleted mods, pre-queue local archive reuse (no redundant downloads), one-click **Publish to GitHub** in Curator Mode, and mod on/off toggles (both Curator pack-wide and per-player local with launch warnings).

**Constraints:**
- Keep `manifest.json` at `schema_version: 1`; any new `ModEntry` field (`optional`) must default cleanly (`false`) so existing manifests and v0.3.x clients stay compatible.
- Never let Quarantine or PAK deployment touch vanilla game paks (`global.*`, `pakchunk0*`, `*-Windows.*`, `*-WindowsNoEditor.*`) or merger outputs (`pakchunk999-irrmm*`).
- All ledger/file mutations must refuse when **Vanilla Mode** is active.
- Reuse existing `squad_pack_url`, `github_pat`, and `downloads_dir_override` settings.

```mermaid
flowchart TD
    R1["R1: Deploy paks_mods to Content/Paks + ~mods Migration"]
    R2["R2: Automatic Ledger Reconciliation + Settings Cache/Reset"]
    R3["R3: Pre-Queue Local Archive Auto-Detection"]
    R4["R4: One-Click Publish Squad Pack to GitHub"]
    R5["R5: Mod On/Off Toggles + Launch Warning"]

    R1 --> R2
    R1 --> R5
    R2 --> R5
    R4
    R3
```

Recommended order: **R1 → R2 → R3 → R4 → R5** (R3 and R4 have no blockers and can run in parallel with R1/R2).

---

## R1 — Deploy `paks_mods` Directly to `Content/Paks/` + Seamless `~mods/` Migration
- **Blocked by:** None
- **Scope:**
  - **Deploy target (`src-tauri/src/deploy/pak.rs`):** Keep `"paks_mods"` as the JSON enum value (`schema_version: 1` unchanged), but deploy `PakTarget::PaksMods` directly into `install.paks_dir` (`Content/Paks/`) instead of `install.mods_dir` (`Content/Paks/~mods/`) so **IRR Mod Merger** always sees every PAK mod.
  - **Flat PAK deployment + vanilla guard:** Deploy `.pak`/`.ucas`/`.utoc` files flat into top-level `Content/Paks/` by filename (rejecting filename collisions within a single rule), and refuse to overwrite vanilla game paks (`global.*`, `pakchunk0*`, `*-Windows.*`, `*-WindowsNoEditor.*`) or merger output (`pakchunk999-irrmm*`). Share one `is_vanilla_or_merged_pak_stem` helper between `deploy/pak.rs` and `adopt.rs`.
  - **Automatic `~mods/` migration:** Add `migrate_legacy_paks_mods_to_paks_dir(install, ledger)` run when Vanilla Mode is off (before diff/sync): moves any ledger-tracked `.pak`/`.ucas`/`.utoc` files under `Content/Paks/~mods/` up to `Content/Paks/<filename>` (skipping/failing safely if a vanilla pak would collide), updates `ledger.files` keys, prunes `~mods/` if empty, and clears `ledger.merge_fingerprint` so the user is prompted to re-run **IRR Mod Merger** once.
  - **Backwards-compatible adoption (`src-tauri/src/adopt.rs`):** When Tier-1 `expected_files` points to `Content/Paks/~mods/<file>` (from an older manifest) and the file isn't there, fall back to checking `Content/Paks/<file>` (still verifying SHA-256).
  - **Quarantine safety (`src-tauri/src/quarantine.rs`):** Keep Quarantine out of top-level `Content/Paks/` so future Steam patches adding vanilla/DLC `.pak` files can never be quarantined; continue scanning `~mods/`, `LogicMods/`, and `ue4ss/`.
  - **UI & Sandbox:** Relabel **Paks (~mods)** quick-folder buttons in `SyncView` and `SettingsView` to **Paks**, have `open_known_directory(KnownDirectoryTarget::PaksMods)` open `install.paks_dir` directly, and update `src-tauri/src/platform/macos.rs` and `docs/SPEC.md`.
- **Done when:** Integration tests verify flat deployment into `Content/Paks/`, vanilla/merged pak overwrite rejection, seamless `~mods/` → `Content/Paks/` ledger migration (clearing `merge_fingerprint` and round-tripping Vanilla Mode cleanly), and Tier-1 `expected_files` fallback from `~mods/` to `Content/Paks/`.

## R2 — Automatic Ledger Reconciliation & Settings Maintenance Controls
- **Blocked by:** R1
- **Scope:**
  - **Reconciliation (`src-tauri/src/ledger.rs` or `diff.rs`):** Add `reconcile_ledger_with_disk(install, manifest, ledger) -> ReconcileReport` (no-op while `ledger.vanilla_mode == true`):
    - Checks `install.project_dir.join(rel_path).is_file()` for every entry in `ledger.files` (fast `stat` checks, no hashing).
    - Removes missing paths from `ledger.files`.
    - For any `mod_id` (excluding `"shared"`) missing one or more owned files: drops `ledger.mods[mod_id]` (all files missing → **Missing**; partial files missing → **Outdated** via existing `diff.rs` branch) and clears `ledger.merge_fingerprint` if that mod has `requires_merge: true`.
    - For `"ue4ss"`: if `Binaries/Win64/dwmapi.dll` or `Binaries/Win64/ue4ss/UE4SS.dll` is missing on disk, drops `ledger.mods["ue4ss"]`.
    - For merged output: if `ledger.merge_fingerprint.is_some()` and `pakchunk999-irrmm_P.pak` is missing from `install.paks_dir`, clears `ledger.merge_fingerprint`.
    - Persists `ledger.json` only when reconciliation removed or cleared state.
  - **Integration:** Run reconciliation before diff/scan (`fetch_squad_pack`, `compute_sync_diff`, `scan_existing_mods`) and relabel **Scan Existing Mods** → **Rescan Game Folder** so one click catches both deleted and newly added mods.
  - **Settings Maintenance controls:** Add two confirmation-gated buttons in **Settings** (disabled while Vanilla Mode is active):
    - **Clear Download Cache** (`clear_archive_cache`: deletes `archives/` only, keeping tracked state intact).
    - **Reset Mod Tracking** (`reset_mod_tracking`: deletes `ledger.json` and `staged/`, preserving `settings.json` and `backups/`).
- **Done when:** Rust tests verify full mod deletion → **Missing**, partial deletion → **Outdated**, UE4SS deletion → `Ue4ssStatus::Missing`, merged pak deletion → `merge_required = true`, Vanilla Mode skipped cleanly, and both Maintenance commands refuse in Vanilla Mode and leave `settings.json` untouched.

## R3 — Pre-Queue Local Archive Auto-Detection
- **Blocked by:** None
- **Scope:**
  - **Pre-queue local scan (Rust):** Add `ingest_existing_local_archives(manifest, queued_mod_ids, downloads_dir, install, layout, sink)` executed when **Update All** or single-mod **Update** starts — **before** opening any Nexus browser tabs or starting `start_downloads_watcher`.
  - Check both:
    1. `layout.archives_dir().join(expected_sha256)` (verifying hash), and
    2. Existing completed `.zip`/`.7z`/`.rar` files in the resolved `Downloads` folder (`downloads_dir_override` or OS default, ignoring `.crdownload`/`.part`/`.tmp`), matching by exact SHA-256 against all queued **Mod Entries**.
  - Immediately stage & deploy every local match (emitting U1 `mod-update-progress` stages) and return `{ ingested: Vec<IntakeResult>, failed: Vec<LocalArchiveFailure>, remaining_mod_ids: Vec<String> }`.
  - **Frontend (`useAppStore.ts`):** Mark locally ingested items `done` in the **Update Queue**, refresh the diff, and only start `start_downloads_watcher` + open a Nexus page for `remaining_mod_ids`. If every queued mod was matched locally, open zero browser tabs and show a summary toast.
- **Done when:** Rust tests verify pre-existing matching archives in `Downloads/` and `archives/` are ingested without starting the watcher, unmatched files and `.crdownload`/`.part`/`.tmp` files are ignored, and `remaining_mod_ids` contains only mods not found locally.

## R4 — One-Click Publish Squad Pack to GitHub (Curator Tools)
- **Blocked by:** None
- **Scope:**
  - **Shared export prep (`src-tauri/src/curator.rs`):** Extract `prepare_squad_pack_export(manifest, install, ledger, request)` producing the validated `manifest.json` bytes, planned **Synced Config** payloads, `expected_files` fingerprints, and U3 UE4SS compatibility report so Local Export and GitHub Publish share one exact code path.
  - **GitHub Git Data API publisher (`src-tauri/src/github.rs`):**
    - Add `parse_github_repo_target(url) -> Result<GitHubRepoTarget { owner, repo, branch: Option<String> }, FetchError>` and extend `HttpTransport` (or add a dedicated `GitHubApiTransport` trait) with `GET`, `POST`, and `PATCH` JSON support so publishing is 100% unit-testable with a mock transport.
    - `publish_squad_pack_to_github`: refuses if `github_pat` is missing or if U3 reports incompatible UE4SS requirements; resolves default branch if omitted in URL (`GET /repos/{owner}/{repo}`); fetches `GET /git/ref/heads/{branch}` → `head_sha` and `GET /git/commits/{head_sha}` → `base_tree`; creates blobs (`POST /git/blobs`) for `manifest.json` + all exported configs; creates tree (`POST /git/trees`), creates **one atomic commit** (`POST /git/commits` with editable commit message), and fast-forwards the branch (`PATCH /git/refs/heads/{branch}`, `force: false`, failing safely with a clear conflict message if the remote moved).
  - **Command & UI (`commands.rs`, `CuratorView.tsx`):** Expose `publish_squad_pack_to_github` alongside `export_squad_pack`. In **Curator View**, show **Publish to GitHub** next to **Export to Local Folder** with an editable commit message (default `Publish Squad Pack v<version>`), fine-grained PAT scope hint (`Contents: Read & Write`), clickable GitHub commit URL on success, and automatic Curator Draft clear + remote pack refresh after publishing.
- **Done when:** Mock-transport Rust tests verify single-commit Git Data API payload sequence (blobs → tree → commit → ref patch), non-fast-forward conflict handling, missing PAT / 401 / 403 errors, U3 incompatibility refusal, and shared validation parity with local export.

## R5 — Mod On/Off Toggles (Curator Pack Toggle + Per-Player Local Toggle with Launch Warning)
- **Blocked by:** R1, R2
- **Scope:**
  - **Schema (`schema_version: 1`):** Add `#[serde(default, skip_serializing_if = "is_false")] pub optional: bool` on `ModEntry` (Rust + TS; defaults to `false` = required for co-op). Add `#[serde(default)] pub locally_disabled_mods: BTreeSet<String>` on `DeploymentLedger`.
  - **Per-player local toggle (`set_local_mod_enabled(manifest, mod_id, enabled)`):**
    - Refuses in Vanilla Mode.
    - Turning **off**: removes ledger-owned files for `mod_id`, prunes empty dirs, sets `<ModFolder> : 0` in `mods.txt` for UE4SS mods, **keeps staged files in `staged/` intact** for instant re-enable, adds `mod_id` to `ledger.locally_disabled_mods`, and clears `merge_fingerprint` if `requires_merge`.
    - Turning **on**: removes `mod_id` from `ledger.locally_disabled_mods` and restores files from staged `source_path` (or cached archive) if available, re-enabling `mods.txt` and clearing `merge_fingerprint` if `requires_merge`; if never staged, leaves it as **Missing** for normal install.
  - **Diff & Steam Launch Guard (`diff.rs`, `launch.rs`):**
    - Track `locally_disabled_required_mods` (enabled `ModEntry` with `optional == false` present in `ledger.locally_disabled_mods`): marks `is_clean = false` and emits `LaunchWarningKind::RequiredModsDisabled` in `evaluate_launch_preflight` before launching the game (soft warning — user can still click **Launch Anyway** for solo play).
    - Mods with `optional == true` in `ledger.locally_disabled_mods`: excluded from `missing_mods`, `outdated_mods`, and `config_drifts` so `is_clean` stays `true` with zero launch warnings.
    - **Curator-disabled mod cleanup:** Add `disabled_mods_to_clean: Vec<String>` in `SyncReport` for any mod with `enabled == false` in `manifest.mods` that still has ledger-owned files on disk, plus a cleanup command/action so squad members remove files when the Curator turns a mod off in the Squad Pack.
  - **UI (`ModsView.tsx`, `CuratorView.tsx`, `SyncView.tsx`):**
    - **Mods View:** per-mod local On/Off toggle switch, `Optional` badge for `optional: true` mods, and `Required · Disabled locally` warning pill when a required mod is toggled off.
    - **Curator Mode:** controls in the **Curator Draft** to toggle each mod's pack-wide `enabled` state and `optional` (Client-side / Optional) flag (plus `optional` checkbox in **Add Mod Entry**).
    - **Sync View:** show disabled-mod cleanup prompt when `disabled_mods_to_clean` is non-empty, and display `Required Mods Disabled` in the launch pre-flight modal when triggered.
- **Done when:** Rust integration tests cover: local toggle off → on instant restore from staging (both PAK and UE4SS `mods.txt`), `optional: true` disabled locally stays `is_clean` with no launch warning, `optional: false` disabled locally triggers `LaunchWarningKind::RequiredModsDisabled`, Merge Input toggle clears `merge_fingerprint`, and Curator-disabled mod cleanup removes stale files from disk and ledger cleanly.

---

## Deferred (follow-up)
- **Explicit UE4SS target folder:** an optional `install_rules[].target_folder` so flat archives (`Scripts/` at the archive root) can deploy to the right `ue4ss/Mods/<Folder>/`. Older clients ignore unknown fields and would deploy to `ue4ss/Mods/<mod-id>/`, so this needs a minimum-app-version gate in the manifest first.
- **Staging Area pruning:** remove staged versions and cached archives no longer referenced by the active **Squad Pack**, the **Curator Draft**, or the **Deployment Ledger**.
