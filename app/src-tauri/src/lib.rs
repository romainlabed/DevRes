pub mod agent;
pub mod agents;
pub mod apps;
pub mod applog;
pub mod ai;
pub mod candidates;
pub mod collector;
pub mod commands;
pub mod cpu;
pub mod docker;
pub mod elevated;
pub mod gpu;
pub mod history;
pub mod mcp;
pub mod notify;
pub mod icons;
pub mod priority;
pub mod profiles;
pub mod programs;
pub mod rules;
pub mod scan;
pub mod settings;
pub mod tools;
pub mod util;
pub mod winsys;
pub mod wsl;

use collector::State;
use std::sync::atomic::Ordering;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

/// The window (and its WebView, ~250 MB) only exists while it is open: closing it to the tray
/// destroys it and leaves the ~15 MB backend collecting. Showing it builds it again.
pub(crate) fn show(app: &AppHandle) {
    let w = match app.get_webview_window("main") {
        Some(w) => Some(w),
        None => app.config().app.windows.first().and_then(|c| tauri::WebviewWindowBuilder::from_config(app, c).ok()?.build().ok()),
    };
    if let Some(w) = w {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    let st = app.state::<State>();
    st.visible.store(true, Ordering::Relaxed);
    st.wake();
}

pub fn run() {
    let mut builder = tauri::Builder::default();
    // a test instance (isolated DEVRES_DATA_DIR) may run next to the installed app
    if std::env::var_os("DEVRES_DATA_DIR").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)));
    }
    builder
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // DEVRES_DATA_DIR: isolated data (tests, screenshots) without touching the real profile
            let dir = match std::env::var_os("DEVRES_DATA_DIR") {
                Some(d) => std::path::PathBuf::from(d),
                None => app.path().app_data_dir()?,
            };
            let first_run = !settings::path(&dir).exists();
            if std::env::var_os("DEVRES_DATA_DIR").is_none() {
                ai::forget_api_keys();
            }
            applog::init(&dir);
            applog::write("INFO", "app", &format!("Atlas {} started", env!("CARGO_PKG_VERSION")));
            let st = State::new(dir);
            let s = st.settings.read().unwrap().clone();
            notify::init(&st);
            app.manage(st);

            if first_run && s.autostart {
                use tauri_plugin_autostart::ManagerExt;
                let _ = app.autolaunch().enable();
            }

            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Atlas")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    id => {
                        if let Some(p) = id.strip_prefix("profile:") {
                            profiles::trigger(app, p.into());
                        }
                    }
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show(tray.app_handle());
                    }
                })
                .build(app)?;
            profiles::refresh(app.handle());

            let minimized = std::env::args().any(|a| a == "--minimized") || s.start_minimized;
            if minimized {
                app.state::<State>().visible.store(false, Ordering::Relaxed);
            } else {
                show(app.handle());
            }
            collector::run(app.handle().clone());
            priority::run(app.handle().clone());
            mcp::run(app.handle().clone());
            Ok(())
        })
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { .. } = e {
                let app = w.app_handle();
                let st = app.state::<State>();
                if st.settings.read().unwrap().background {
                    st.visible.store(false, Ordering::Relaxed); // the window is destroyed, the app keeps running
                } else {
                    app.exit(0);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::set_visible,
            commands::get_settings,
            commands::save_settings,
            commands::history,
            commands::processes_at,
            commands::get_candidates,
            commands::log_cleanup,
            commands::cleanups,
            commands::drop_caches,
            commands::distro_terminate,
            commands::wsl_shutdown,
            commands::wslconfig_get,
            commands::wslconfig_set,
            commands::set_sparse,
            commands::fstrim,
            commands::compact_vhdx,
            commands::systemctl,
            commands::kill_process,
            commands::kill_windows,
            commands::clean_path,
            commands::docker_action,
            commands::docker_refresh_df,
            commands::trash_path,
            commands::open_path,
            commands::app_log,
            commands::get_logs,
            commands::scan,
            commands::scan_dir,
            commands::scanning,
            commands::get_scan,
            commands::ai_state,
            commands::ai_agents,
            commands::ai_send,
            commands::ai_answer,
            commands::ai_interrupt,
            commands::ai_reset,
            commands::ai_access,
            commands::mcp_info,
            commands::mcp_regen_token,
            commands::app_version,
            commands::apps_list,
            commands::cpu_history,
            commands::gpu_history,
            commands::mem_history,
            commands::profiles_state,
            commands::set_priority,
            commands::profile_plan,
            commands::profile_run,
            commands::profile_pending,
            commands::page_pending,
            commands::programs_list,
            commands::programs_measure,
            commands::program_icons,
            commands::programs_prefetch,
            commands::program_uninstall,
            commands::program_trash_leftover,
            commands::restore_point,
            commands::winget_check,
            commands::winget_upgrade,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Atlas")
        .run(|app, e| {
            if matches!(e, RunEvent::Exit) {
                ai::shutdown(&app.state::<State>());
                priority::restore(&app.state::<State>());
                notify::clear();
            }
            // closing the last window must not quit when collecting in the background
            if let RunEvent::ExitRequested { api, code: None, .. } = e {
                if app.state::<State>().settings.read().unwrap().background {
                    api.prevent_exit();
                }
            }
        });
}
