mod commands;
mod credentials;
mod error;
mod keyparse;
mod remotecfg;
mod tools;
mod validate;
mod writers;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            commands::parse_key,
            commands::get_snapshot,
            commands::setup_tools,
            commands::validate_current_key,
            commands::revert_tool,
            commands::remove_key,
            commands::set_relay_override,
            commands::set_advanced,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
