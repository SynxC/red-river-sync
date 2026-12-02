# Zero-Server Git Manifest and Free-Account nxm:// Downloads

We host the Squad Pack manifest and Synced Configs in a Git repository and resolve mod downloads on Nexus Mods free accounts via opt-in `nxm://` deep links (with drag-and-drop archive fallback), rather than running a backend server or private file mirror in v1. Free Nexus accounts cannot fetch direct CDN download links via the API without user interaction on the website, and avoiding file hosting keeps v1 zero-cost and fully aligned with Nexus Mods terms.

## Considered Options
- **Private Squad Mirror (e.g. Cloudflare R2)**: Deferred to keep v1 zero-infrastructure and avoid redistributing mod archives. The manifest `source` field uses a tagged union (`nexus` vs `direct`) so a private mirror can be added later without breaking the schema.

## Consequences
- Friends must complete a one-time Nexus auth setup (SSO or personal API key) and click "Mod Manager Download" on the Nexus file pages opened by the app when mods are missing or outdated.
- `nxm://` protocol registration must be opt-in so friends who use Vortex or MO2 for other games do not have their links hijacked.
