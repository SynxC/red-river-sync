pub mod deploy;
pub mod diff;
pub mod github;
pub mod layout;
pub mod ledger;
pub mod manifest;
pub mod mods_txt;
pub mod platform;
pub mod quarantine;
pub mod staging;
pub mod vanilla;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();

    // Must be registered first so secondary Windows launches forward deep links
    // to the running instance (per Tauri v2 docs & ADR 0003).
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }

    builder
        .plugin(tauri_plugin_deep_link::init())
        .run(tauri::generate_context!())
        .expect("error while running Red River Sync");
}
