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
- Curator in-app updates (bumping pinned mods to newer Nexus files) are **deferred** (see "Deferred" below).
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

## Deferred (follow-up)
- **Curator in-app updates:** pick the target Nexus file (don't auto-pick the newest MAIN file, since mods may ship several variants), check that `install_rules[].from` paths exist in the new archive, keep a persisted Curator draft manifest so the diff doesn't flag the Curator's own install as outdated, plus rollback and export.
- **Staging Area pruning:** remove staged versions and cached archives no longer referenced by the active **Squad Pack** or the **Deployment Ledger**.
- **Staging key collisions:** key staged dirs by `<version>-<sha8>` so a same-version re-upload can't overwrite a rollback target.
