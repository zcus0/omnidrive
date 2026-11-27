//! Tauri v2 shell — thin command layer over `omnidrive-core`.
//!
//! The UI is React (apps/desktop/src); every action goes through the
//! commands in `commands.rs`.

// Release builds must not open a console window behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;

use omnidrive_core::license;
use state::AppState;
use std::sync::Arc;

/// Prepare the runtime before the webview starts.
///
/// * Tells the core where the bundled resources (rclone, smartctl) live.
/// * Makes sure `WebView2Loader.dll` sits next to the executable — with the
///   GNU toolchain it is not linked in, and the webview refuses to start
///   without it ("WebView2Loader.dll was not found").
fn prepare_runtime() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else { return };

    // Resource directory: on Windows it is the folder of the executable.
    let resource_dir = dir.join("resources");
    std::env::set_var("OMNIDRIVE_RESOURCE_DIR", &resource_dir);

    // Let Windows find DLLs that ship in the resource folder as well.
    add_dll_search_dir(&resource_dir);
    add_dll_search_dir(dir);

    let loader = dir.join("WebView2Loader.dll");
    if loader.exists() {
        return;
    }
    for candidate in [
        resource_dir.join("WebView2Loader.dll"),
        dir.join("WebView2Loader.dll"),
    ] {
        if candidate.is_file() {
            if let Err(e) = std::fs::copy(&candidate, &loader) {
                eprintln!("could not place WebView2Loader.dll next to the app: {e}");
            }
            return;
        }
    }
}

/// Add a folder to the DLL search path (Windows only, no-op elsewhere).
#[cfg(windows)]
fn add_dll_search_dir(path: &std::path::Path) {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetDllDirectoryW(lp_path_name: *const u16) -> i32;
    }
    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is NUL terminated.
    unsafe {
        SetDllDirectoryW(wide.as_ptr());
    }
}

#[cfg(not(windows))]
fn add_dll_search_dir(_path: &std::path::Path) {}

/// Keep the pools at their duplication level.
///
/// Files written through a merged mount land on one member disk; this tick
/// copies them to the others so the pool stays redundant like StableBit's
/// background duplication.
fn start_duplication_watcher() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(120));
        let store = omnidrive_core::pool::store::PoolStore::new();
        let _ = store.repair_all();
    });
}

fn main() {
    prepare_runtime();
    start_duplication_watcher();

    // First run: start the 14 day trial so the app is usable immediately.
    let dir = license::default_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let trial_path = dir.join("trial.json");
    if !trial_path.exists() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = license::trial_start(&trial_path, now);
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            use tauri::Manager;
            if let Ok(dir) = app.path().resource_dir() {
                std::env::set_var("OMNIDRIVE_RESOURCE_DIR", dir);
            }
            Ok(())
        })
        .manage(Arc::new(AppState::default()))
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::dashboard,
            commands::pool_list,
            commands::pool_get,
            commands::pool_create,
            commands::pool_delete,
            commands::pool_add_disk,
            commands::pool_remove_disk,
            commands::pool_set_quota,
            commands::pool_migrate_disk,
            commands::pool_mount_merged,
            commands::pool_unmount_merged,
            commands::winfsp_status,
            commands::winfsp_install,
            commands::pool_enforce_quotas,
            commands::pool_set_folder_rules,
            commands::pool_set_duplication,
            commands::pool_set_rules,
            commands::pool_files,
            commands::pool_verify,
            commands::pool_repair,
            commands::pool_rebalance,
            commands::pool_delete_file,
            commands::pool_import,
            commands::drive_list,
            commands::drive_mount,
            commands::drive_mount_pool,
            commands::drive_mount_member,
            commands::drive_unmount,
            commands::source_list,
            commands::source_add,
            commands::source_remove,
            commands::source_discover,
            commands::explorer_list,
            commands::explorer_mkdir,
            commands::explorer_delete,
            commands::explorer_rename,
            commands::explorer_copy,
            commands::cluster_list,
            commands::cluster_create,
            commands::cluster_add_member,
            commands::cluster_remove_member,
            commands::cluster_delete,
            commands::scanner_disks,
            commands::scanner_surface_start,
            commands::scanner_progress,
            commands::scanner_surface,
            commands::scanner_evacuate,
            commands::analyzer_run,
            commands::analyzer_remove_duplicates,
            commands::analyzer_remove_duplicate_paths,
            commands::sync_list,
            commands::sync_save,
            commands::sync_delete,
            commands::sync_run,
            commands::sync_history,
            commands::license_status,
            commands::activate_license,
            commands::check_update,
            commands::list_logs,
            commands::mount_kinds,
            commands::rclone_providers,
            commands::rclone_create_remote,
            commands::rclone_authorize_start,
            commands::rclone_authorize_status,
            commands::rclone_authorize_cancel,
            commands::open_url,
            commands::rclone_remotes,
            commands::tool_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniDrive desktop");
}
