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
