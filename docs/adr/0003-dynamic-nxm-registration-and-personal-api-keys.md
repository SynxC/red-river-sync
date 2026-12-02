# Dynamic HKCU nxm:// Registration and Personal API Keys in v1

We intentionally omit `"schemes": ["nxm"]` from `tauri.conf.json` and instead manage `HKCU\Software\Classes\nxm` dynamically from Settings (snapshotting and restoring any prior handler on toggle-off), and we use Nexus Personal API Keys rather than Nexus SSO in v1. Declaring `schemes` in `tauri.conf.json` causes Tauri's Windows installer to unconditionally hijack `nxm://` from Vortex or MO2, and Nexus SSO requires a staff-approved application slug that is unnecessary for a private friend-group tool.

## Considered Options
- **Static `tauri.conf.json` `schemes` + Nexus SSO**: Rejected for v1 because static registration breaks Vortex/MO2 for friends who mod other games, and SSO blocks shipping until Nexus staff approves an application slug.
