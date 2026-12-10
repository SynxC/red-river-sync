# Zero-Server Git Manifest and Free-Account nxm:// Downloads

We host the Squad Pack manifest and Synced Configs in a Git repository and resolve mod downloads on Nexus Mods free accounts via opt-in `nxm://` deep links (with drag-and-drop archive fallback), rather than running a backend server or private file mirror in v1. Free Nexus accounts cannot fetch direct CDN download links via the API without user interaction on the website, and avoiding file hosting keeps v1 zero-cost and fully aligned with Nexus Mods terms.

## Considered Options
- **Private Squad Mirror (e.g. Cloudflare R2)**: Deferred to keep v1 zero-infrastructure and avoid redistributing mod archives. The manifest `source` field uses a tagged union (`nexus` vs `direct`) so a private mirror can be added later without breaking the schema.

## Consequences
- Friends must complete a one-time Nexus auth setup (SSO or personal API key) for Curator update checks, and download missing or outdated mods from the Nexus file pages opened by the app.
- `nxm://` protocol registration must be opt-in so friends who use Vortex or MO2 for other games do not have their links hijacked.

## Amendment (Incursion Red River Manual Download + Downloads Watcher)
Nexus Mods disables **Mod Manager Download (`nxm://`)** on the website for games without official Vortex support, including *Incursion Red River* (`incursionredriver`), leaving **Manual Download** as the only working browser download option for free accounts.
- **Primary free-account flow:** The app opens each missing/outdated Mod Entry's Nexus file page for **Manual Download** and automatically watches the user's `Downloads` folder during an **Update Queue** session (in addition to window drag-and-drop), matching completed `.zip`/`.7z`/`.rar` archives by SHA-256.
- **`nxm://` retained:** Existing `nxm://` deep-link handling and opt-in protocol registration remain supported so they work automatically if Nexus Mods enables Vortex/Mod Manager downloads for *Incursion Red River* in the future.
