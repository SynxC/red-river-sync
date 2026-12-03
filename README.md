# <img src="public/logo.png" alt="Red River Sync" width="38" align="absmiddle" /> Red River Sync

**Red River Sync** is a lightweight Windows desktop application (Tauri v2 + Rust + React) that keeps a co-op squad on identical *Incursion Red River* **Mod Entries**, UE4SS setup, merged `.pak` assets, and tuned **Synced Configs**.

> Canonical terminology is defined in [GLOSSARY.md](GLOSSARY.md).

---

## Features

- **Zero-Server Squad Pack Sync:** Fetches a versioned `manifest.json` and **Synced Configs** (`always_sync` with automatic backup, or `seed_once`) directly from a GitHub repository (public by default, optional GitHub PAT for private repos).
- **Free-Account Nexus Mods Downloads:** Uses your Nexus Personal API Key with opt-in `nxm://` protocol registration (`HKCU\Software\Classes\nxm`, snapshotting and restoring any prior Vortex/MO2 handler on toggle-off), plus drag-and-drop `.zip` / `.7z` archive fallback verified by SHA-256.
- **Safe Staging Area & Deployment Ledger:** Extracts archives outside the Steam folder (`%AppData%/RedRiverSync/staged/`), tracks every deployed file in `ledger.json`, quarantines pre-existing unmanaged files to `backups/pre-existing/`, and manages UE4SS `mods.txt` cleanly.
- **One-Click Vanilla Mode:** Cleanly removes all ledger-tracked files from the game directory while keeping the **Staging Area** intact so you can restore your **Squad Pack** in seconds.
- **IRR Mod Merger & Merge Fingerprint:** Checks for `.NET 8.0 Runtime`, tracks a deterministic **Merge Fingerprint** across active **Merge Inputs**, launches `irr-mod-merger.exe` in a visible console, and verifies `pakchunk999-irrmm_P` on exit.
- **Steam Launch Guard:** Auto-detects the Steam game install (`Test_C` / `IncursionRedRiver`) and `appmanifest_2116120.acf` build ID, warns before launch on missing/outdated mods, config drift, stale merge, or Steam build mismatch (with a **"Launch Anyway"** override), and launches via `steam://rungameid/2116120`.
- **Curator Mode:** Opt-in tab for checking Nexus Mods for newer versions of tracked **Mod Entries** (respecting Nexus API rate-limit headers) and exporting updated `manifest.json` + `configs/` to a local Git folder.
- **Signed Auto-Updates:** Built-in updater (`tauri-plugin-updater`) checking signed Windows releases published to GitHub Releases (`latest.json`).

---

## Quick Start (Players)

1. Download either the Windows installer (`-setup.exe`, recommended for automatic updates) or the standalone portable executable (`Red-River-Sync-portable.exe`, no installation required) from [GitHub Releases](https://github.com/SynxC/red-river-sync/releases).
2. Open **Settings**:
   - Confirm your *Incursion Red River* Steam installation was auto-detected (or set a manual override path).
   - Paste your **Squad Pack** GitHub repository URL (and optional GitHub PAT if the repo is private).
   - Paste your **Nexus Mods Personal API Key** (from [Nexus API Access](https://www.nexusmods.com/users/myaccount?tab=api)) and click **Verify Key**.
   - *(Optional)* Enable the **Opt-in `nxm://` Protocol Handler** so clicking **"Mod Manager Download"** on Nexus sends archives straight into Red River Sync.
   - *(If your Squad Pack uses merged assets)* Set the path to `irr-mod-merger.exe` and verify `.NET 8.0` is detected.
3. Return to **Sync**:
   - Click **Download on Nexus** for any **Mod Entries** under **Needs Attention** (or drag-and-drop downloaded `.zip` / `.7z` archives onto the window).
   - Click **Sync Configs** and **Run IRR Mod Merger** if prompted.
   - Click **Launch Incursion Red River** when ready.

---

## Curator Workflow

1. Enable **Curator Mode** in **Settings** to reveal the **Curator** tab.
2. Click **Check Nexus Updates** to compare pinned **Mod Entry** versions against Nexus Mods (rate-limit aware).
3. After testing updated mods and tuning local configs in-game, use **Export Squad Pack** to snapshot local **Synced Configs**, recompute SHA-256 hashes, and write an updated `manifest.json` + `configs/` into your local **Squad Pack** Git repository for commit and push.

---

## Local Development

Red River Sync is developed on macOS against a built-in mock Steam sandbox and compiled for Windows via GitHub Actions.

### Prerequisites

- **Rust** (stable toolchain)
- **Node.js** 22+
- **pnpm** 12+

### Commands

```bash
# Install frontend dependencies
pnpm install

# Run the desktop app in dev mode (uses macOS mock Steam sandbox on macOS)
pnpm tauri dev

# Run all Rust unit and integration tests
cargo test --manifest-path src-tauri/Cargo.toml

# Type-check and build the React frontend
pnpm build
```

---

## Releases & CI

Windows installers (`.exe` / `.msi`) and signed updater metadata (`latest.json`) are built automatically on `windows-latest` via [.github/workflows/release.yml](.github/workflows/release.yml) whenever a version tag (`v*`) is pushed or the workflow is dispatched manually.

---

## Architecture & Docs

- [GLOSSARY.md](GLOSSARY.md) — Canonical project vocabulary
- [docs/SPEC.md](docs/SPEC.md) — v1 product & technical specification
- [docs/TICKETS.md](docs/TICKETS.md) — Implementation breakdown (T1–T9)
- [docs/adr/](docs/adr/) — Architecture Decision Records (ADRs 0001–0003)
- [docs/research/technical-foundations.md](docs/research/technical-foundations.md) — Primary-source research (Nexus API, UE4SS, IRR Mod Merger, Tauri v2)
