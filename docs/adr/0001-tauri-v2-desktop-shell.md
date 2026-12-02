# Use Tauri v2 (Rust + React) for the Desktop Shell

We chose Tauri v2 (Rust backend with a React/TypeScript frontend) over Electron + Rust for the Windows desktop client. Tauri gives us a full web UI stack for a polished GUI while keeping the installer small (~10 MB) and memory footprint low (~40 MB) alongside Unreal Engine, with native Rust IPC and no N-API/sidecar bridge.

## Considered Options
- **Electron + Rust**: Rejected because bundling Chromium and Node.js adds ~150–200 MB to the installer and significant RAM overhead, plus extra glue code to call Rust from Node.

## Consequences
- Windows builds will be compiled via GitHub Actions (`windows-latest`) since primary development happens on macOS.
- Windows-specific OS calls (Steam registry, `nxm://` protocol registration, `.exe` execution) must sit behind a platform abstraction so the app remains runnable in a mock sandbox on macOS.
