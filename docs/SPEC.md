# Red River Sync — v1 Build Specification

> **Canonical vocabulary:** See [GLOSSARY.md](../GLOSSARY.md).
> **Architecture decisions:** See [docs/adr/](adr/).
> **Primary-source research:** See [docs/research/technical-foundations.md](research/technical-foundations.md).
> **UI prototype verdict:** **Variant B (Minimalist Focus Canvas)** selected on `prototype/ui-direction` (`prototype/ui/index.html?variant=B`) — centered editorial layout, top pill navigation, calm hero status banner, grouped "Needs Attention" + expandable "Synced & Ready" rows, subtle obsidian/zinc surfaces with emerald/amber/sky status cues.

---

## 1. Product Goal & Boundaries

**Red River Sync** is a lightweight Windows desktop application (developed on macOS, built for Windows via GitHub Actions) that keeps a small co-op friend group on identical *Incursion Red River* mods, load order, merged `.pak` assets, UE4SS setup, and tuned configuration files.

### In Scope (v1)
- **Squad Pack sync:** Fetch `manifest.json` + **Synced Configs** from a public GitHub repo (optional PAT field in Settings for private repos).
- **Free-account Nexus Mods downloads:** Personal API Key auth (no Nexus SSO in v1), guided `nxm://` deep-link intake via opt-in `HKCU\Software\Classes\nxm` registration (snapshot & restore prior handler on toggle-off), plus drag-and-drop `.zip`/`.7z` archive fallback.
- **Safe Staging & Deployment Ledger:** Extract archives to `%AppData%/RedRiverSync/staged/`, deploy tracked files flat to `Content/Paks/` (refusing to overwrite vanilla game paks or **IRR Mod Merger** output), `Content/Paks/LogicMods/`, and `Binaries/Win64/ue4ss/`, automatically migrate legacy ledger-tracked `Content/Paks/~mods/` files into `Content/Paks/`, manage `mods.txt` cleanly, and support one-click **Vanilla Mode**.
- **Pre-existing mod quarantine:** Detect unmanaged files in legacy `~mods` / `LogicMods` / `ue4ss` (never top-level `Content/Paks/`) on first sync, prompt for confirmation, and back them up to `%AppData%/RedRiverSync/backups/pre-existing/`.
- **Synced Configs:** Support `always_sync` (default, backs up local file before overwrite) and `seed_once` (writes only if target file does not yet exist).
- **IRR Mod Merger integration:** Check for `.NET 8.0 Runtime`, track **Merge Fingerprint**, launch `irr-mod-merger.exe` in a visible Windows terminal, and verify `pakchunk999-irrmm_P` in `Content/Paks/` on exit.
- **Steam Game Update Guard & Launcher:** Auto-detect Steam game directory and `Test_C` / `IncursionRedRiver` subfolder, read `appmanifest_*.acf` `buildid`, warn on mismatch, and launch via `steam://rungameid/...` with a soft pre-flight warning ("Launch Anyway" override).
- **Lightweight Curator Mode (v1):** Hidden behind a Settings toggle; checks Nexus API for newer versions of tracked **Mod Entries**, edits pack-wide `enabled`/`optional` flags, exports `manifest.json` + `configs/` to a local folder, and supports direct atomic publishing to GitHub via the Git Data API using an optional GitHub PAT.
- **Auto-Updates:** `tauri-plugin-updater` + GitHub Actions (`windows-latest`) publishing signed releases and `latest.json`.

### Explicitly Out of Scope (v1)
- Private file mirror hosting (e.g., Cloudflare R2) — deferred, though `manifest.json` uses a tagged `source` union (`nexus` vs. `direct`) so it can be added without breaking schema compatibility.
- Nexus SSO WebSocket auth (requires Nexus staff approval for an application slug).
- In-app GitHub OAuth flow (uses a user-provided fine-grained GitHub PAT instead).

---

## 2. Technical Architecture

### 2.1 Stack
- **Desktop / Backend:** Tauri v2 (Rust), `tokio`, `reqwest`, `sha2`, `zip` / `sevenz-rust`, `tauri-plugin-single-instance` (registered **first** with `deep-link` feature), `tauri-plugin-deep-link` (without static `tauri.conf.json` `schemes`), `tauri-plugin-updater`, `tauri-plugin-process`.
- **Frontend:** React 19 + TypeScript + Vite + Tailwind CSS v4 + Lucide Icons + Zustand.

### 2.2 Platform Abstraction (`GamePlatform` Trait)
Isolate OS-specific operations so macOS development exercises the full app against a realistic mock game directory:
- **Steam discovery:** Windows parses `HKCU`/`HKLM` Steam path + `libraryfolders.vdf` + `appmanifest_*.acf`; macOS uses a configurable mock sandbox directory with a synthetic `appmanifest` file.
- **`nxm://` handler:** Windows reads/writes/snapshots `HKCU\Software\Classes\nxm\shell\open\command`; macOS provides a dev-mode "Simulate `nxm://` Link" trigger.
- **IRR Mod Merger:** Windows verifies `.NET 8.0` and spawns `irr-mod-merger.exe` in a visible console (`cmd /C start /WAIT ...` or `CREATE_NEW_CONSOLE`); macOS runs a mock merger shell script that touches `pakchunk999-irrmm_P.pak`.

### 2.3 Local Data Layout (`%AppData%/RedRiverSync/`)
```text
%AppData%/RedRiverSync/
├── archives/                  # Cached archives keyed by SHA-256
├── staged/<mod-id>/<version>/ # Extracted mod files
├── backups/
│   ├── pre-existing/          # Quarantined unmanaged files from first sync
│   └── configs/               # Timestamped backups prior to always_sync overwrites
├── ledger.json                # Deployment Ledger (every managed file path + hash + merge_fingerprint + locally_disabled_mods)
└── settings.json              # Game path, Nexus API key, manifest URL, optional GitHub PAT, curator_mode, nxm_backup
```

### 2.4 `manifest.json` Schema (v1)
- `schema_version`: `1`
- `pack_name`, `pack_version`, `tested_steam_build_id`
- `ue4ss`: `{ version, source: { type: "direct", url }, sha256, settings_override? }`
- `irr_mod_merger`: `{ required, nexus_mod_id, nexus_file_id, version }`
- `mods[]`:
  - `id`, `name`, `author`, `version`, `enabled`, `optional?` (defaults to `false`, `schema_version: 1`), `load_order`, `requires_merge`
  - `source`: `{ type: "nexus", game_domain, mod_id, file_id }` (or future `{ type: "direct", url }`)
  - `sha256`
  - `install_rules[]`: `{ from, to: "paks_mods" | "logic_mods" | "ue4ss_mods", enable_in_mods_txt?: boolean }` (`"paks_mods"` deploys `.pak`/`.ucas`/`.utoc` flat into `Content/Paks/` while keeping the v1 enum value unchanged)
  - `configs[]`: `{ repo_path, target_rel_path, policy: "always_sync" | "seed_once", sha256 }`

---

## 3. UI Structure (Variant B — Minimalist Focus Canvas)

- **Top Sticky Pill Header:** Brand mark (`Red River Sync`), centered 4-tab pill nav (`Sync`, `Mods`, `Curator` [when enabled], `Settings`), right-side **Vanilla Mode** toggle switch.
- **Sync View (Home):**
  - **Hero Status Banner:** Pack version + Steam build match indicator, clear headline (`"Your squad pack is up to date."` vs. `"2 mods need attention before co-op."`), primary CTA (**Launch Incursion Red River** / **Run IRR Mod Merger**), drag-and-drop archive overlay.
  - **Needs Attention Block:** Missing/outdated mods with direct **"Download on Nexus →"** button opening the exact file page (`https://www.nexusmods.com/{game_domain}/mods/{mod_id}?tab=files&file_id={file_id}`).
  - **Synced & Ready List:** Expandable rows showing mod description, type tags (`PAK`, `UE4SS`, `MERGE`), and **Synced Config** paths + policy pills (`always_sync` / `seed_once`).
- **Mods View:** Full searchable/filterable list of **Mod Entries** with per-mod local enable/disable toggles + UE4SS `mods.txt` load order inspection.
- **Curator View:** "Check Nexus Updates" button (respecting `x-rl-hourly-remaining` / `x-rl-daily-remaining` headers), pack-wide `enabled`/`optional` toggles, "Publish to GitHub" (one atomic commit via the Git Data API using a PAT), and "Export Squad Pack" (writes `manifest.json` + copies local configs to chosen folder).
- **Settings View:** Game path (auto-detected + browse), Personal API Key (+ link to Nexus API Keys page + "Verify Key"), opt-in **`nxm://` Handler** toggle (with prior-handler restore), IRR Mod Merger `.exe` path + `.NET 8.0` check, Squad Pack GitHub URL (+ optional PAT), Curator Mode toggle, and App Update check.
