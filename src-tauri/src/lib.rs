mod commands;
mod credentials;
mod error;
mod gateway;
mod integrations;
mod models;
mod storage;

use std::sync::Arc;

use gateway::GatewayManager;
use storage::ConfigStore;

pub struct AppState {
    store: Arc<ConfigStore>,
    gateway: Arc<GatewayManager>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = Arc::new(ConfigStore::load().expect("failed to initialize KeyBridge config"));
    let gateway = Arc::new(GatewayManager::new(store.clone()));
    let autostart = store.snapshot().gateway.autostart;
    let startup_gateway = gateway.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState { store, gateway })
        .setup(move |_app| {
            if autostart {
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = startup_gateway.start().await {
                        eprintln!("KeyBridge gateway autostart failed: {error}");
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_dashboard,
            commands::save_profile,
            commands::delete_profile,
            commands::validate_profile,
            commands::configure_integration,
            commands::start_gateway,
            commands::stop_gateway,
            commands::launch_codex_account_login,
            commands::restore_claude_subscription,
            commands::open_cursor_settings,
            commands::copy_profile_key,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
