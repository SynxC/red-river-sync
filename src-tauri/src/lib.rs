pub mod adopt;
pub mod commands;
pub mod curator;
pub mod curator_apply;
pub mod curator_draft;
pub mod deploy;
pub mod diff;
pub mod downloader;
pub mod downloads_watcher;
pub mod github;
pub mod intake;
pub mod launch;
pub mod layout;
pub mod ledger;
pub mod manifest;
pub mod merger;
pub mod mod_toggle;
pub mod mods_txt;
pub mod nexus;
pub mod nxm;
pub mod nxm_registry;
pub mod platform;
pub mod quarantine;
pub mod reconcile;
pub mod settings;
pub mod staging;
pub mod ue4ss_compat;
pub mod ue4ss_sync;
pub mod vanilla;

use tauri::{Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

use crate::nxm::{extract_nxm_links_from_args, NxmLink, PendingNxmLinks};

pub const NXM_LINK_RECEIVED_EVENT: &str = "nxm-link-received";

fn emit_nxm_link(app: &tauri::AppHandle, link: &NxmLink) {
    let _ = app.emit(NXM_LINK_RECEIVED_EVENT, link);
}

fn emit_nxm_urls<I, S>(app: &tauri::AppHandle, urls: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for raw in urls {
        if let Ok(link) = NxmLink::parse(raw.as_ref()) {
            emit_nxm_link(app, &link);
        }
    }
}

fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Dev-mode `nxm://` simulator command (primarily for macOS local development)
/// that parses an `nxm://` URL and emits `nxm-link-received` through the same
/// event channel as OS deep-link invocations.
#[tauri::command]
fn simulate_nxm_link(app: tauri::AppHandle, raw_url: String) -> Result<NxmLink, String> {
    let link = NxmLink::parse(&raw_url).map_err(|err| err.to_string())?;
    emit_nxm_link(&app, &link);
    Ok(link)
}

/// Drains any cold-start `nxm://` links captured from CLI arguments or
/// `tauri-plugin-deep-link` before the frontend mounted its event listener.
#[tauri::command]
fn take_pending_nxm_links(state: tauri::State<'_, PendingNxmLinks>) -> Vec<NxmLink> {
    state.drain()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();

    // Must be registered first so secondary Windows launches forward deep links
    // to the running instance (per Tauri v2 docs & ADR 0003).
    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
                focus_main_window(app);
                emit_nxm_urls(app, &args);
            }))
            .plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder
        .manage(PendingNxmLinks::default())
        .manage(commands::DevNxmRegistryState::default())
        .manage(commands::DownloadsWatcherState::default())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let pending = app.state::<PendingNxmLinks>();
            let dev_nxm = app.state::<commands::DevNxmRegistryState>();

            if let (Ok(layout), Ok(exe_path)) = (
                commands::app_data_layout(&handle),
                commands::current_exe_path_string(),
            ) {
                if let Ok(settings) = settings::AppSettings::load(&layout.settings_path()) {
                    nxm_registry::hydrate_dev_store_from_state(
                        &dev_nxm.0,
                        &exe_path,
                        &settings.nxm_registration,
                    );
                }
            }

            // Because static `schemes` are omitted from `tauri.conf.json` (ADR 0003),
            // capture cold-start `nxm://` URLs from both `std::env::args()` and
            // `deep_link().get_current()`, queuing them for the frontend to drain on mount.
            let cli_args: Vec<String> = std::env::args().collect();
            let mut startup_links = extract_nxm_links_from_args(&cli_args);
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                for url in urls {
                    if let Ok(link) = NxmLink::parse(url.as_str()) {
                        if !startup_links.contains(&link) {
                            startup_links.push(link);
                        }
                    }
                }
            }
            for link in startup_links {
                pending.push_unique(link.clone());
                emit_nxm_link(&handle, &link);
            }

            let listener_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                focus_main_window(&listener_handle);
                emit_nxm_urls(&listener_handle, event.urls().iter().map(|u| u.as_str()));
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            simulate_nxm_link,
            take_pending_nxm_links,
            commands::get_platform_info,
            commands::load_settings,
            commands::save_settings,
            commands::detect_game_install,
            commands::scan_unmanaged_files,
            commands::scan_existing_mods,
            commands::adopt_existing_mods,
            commands::quarantine_pre_existing_files,
            commands::get_directory_status,
            commands::open_known_directory,
            commands::restore_quarantined_files,
            commands::fetch_squad_pack,
            commands::seed_dev_sandbox,
            commands::compute_sync_diff,
            commands::sync_configs,
            commands::sync_ue4ss,
            commands::get_default_downloads_dir,
            commands::ingest_existing_local_archives,
            commands::start_downloads_watcher,
            commands::untrack_downloads_watcher_mod,
            commands::stop_downloads_watcher,
            commands::ingest_archive_file,
            commands::ingest_nxm_link,
            commands::verify_nexus_api_key,
            commands::get_nxm_handler_status,
            commands::register_nxm_handler,
            commands::unregister_nxm_handler,
            commands::check_dotnet_runtime,
            commands::run_merger,
            commands::read_mods_txt,
            commands::get_vanilla_mode,
            commands::set_vanilla_mode,
            commands::set_local_mod_enabled,
            commands::cleanup_disabled_mods,
            commands::clear_archive_cache,
            commands::reset_mod_tracking,
            commands::open_external_url,
            commands::check_curator_updates,
            commands::load_curator_draft,
            commands::save_curator_draft,
            commands::discard_curator_draft,
            commands::list_recent_downloads,
            commands::apply_curator_mod_update,
            commands::fetch_nexus_mod_info,
            commands::inspect_mod_archive,
            commands::add_mod_to_curator_draft,
            commands::remove_added_mod_from_curator_draft,
            commands::export_squad_pack,
            commands::publish_squad_pack_to_github,
            commands::check_launch_preflight,
            commands::launch_game,
            commands::get_app_version,
            commands::check_app_update,
            commands::download_and_install_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running Red River Sync");
}
