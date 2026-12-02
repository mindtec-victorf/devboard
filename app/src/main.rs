#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Starts AnyBoard (devboard) as a desktop app: serves the board of the data root the CLI uses (`DEVBOARD_HOME`, else `~/.devboard`) on a free localhost port, opens it in a window (hidden when started with `--hidden`, as the system does at login), and adds a tray icon. Closing the window hides it to the tray; starting the app again brings the open window forward; links to other sites open in the default browser. Exits with a message when the server cannot start.
fn main() {
    let port = match devboard::server::spawn(devboard::store::db::home()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("devboard: the board server did not start: {}", e.message());
            std::process::exit(1);
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .setup(move |app| {
            let url = format!("http://127.0.0.1:{port}/").parse()?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("AnyBoard")
                .inner_size(1440.0, 900.0)
                .min_inner_size(800.0, 560.0)
                .visible(!std::env::args().any(|a| a == "--hidden"))
                .on_navigation(move |u| {
                    let local = u.host_str() == Some("127.0.0.1") && u.port() == Some(port);
                    if !local {
                        devboard::server::open_browser(u.as_str());
                    }
                    local
                })
                .build()?;
            tray(app.handle())?;
            Ok(())
        })
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("devboard app");
}

/// Shows the board window: restores it when minimized, makes it visible and gives it the focus.
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Returns the tray menu labels (open, start with the system, quit) in Portuguese when `DEVBOARD_LANG` starts with `pt`, else in English.
fn labels() -> [&'static str; 3] {
    if std::env::var("DEVBOARD_LANG").unwrap_or_default().to_lowercase().starts_with("pt") {
        ["Abrir o AnyBoard", "Iniciar com o sistema", "Sair"]
    } else {
        ["Open AnyBoard", "Start with the system", "Quit"]
    }
}

/// Adds the tray icon: a left click opens the board; its menu opens the board, turns starting at login on or off (the check mark follows the system setting) and quits the app.
fn tray(app: &AppHandle) -> tauri::Result<()> {
    let [open_l, auto_l, quit_l] = labels();
    let open = MenuItem::with_id(app, "open", open_l, true, None::<&str>)?;
    let at_login = app.autolaunch().is_enabled().unwrap_or(false);
    let auto = CheckMenuItem::with_id(app, "autostart", auto_l, true, at_login, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit_l, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &auto, &PredefinedMenuItem::separator(app)?, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("AnyBoard").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(move |app, ev| match ev.id().as_ref() {
        "open" => show(app),
        "autostart" => {
            let l = app.autolaunch();
            let on = l.is_enabled().unwrap_or(false);
            let _ = if on { l.disable() } else { l.enable() };
            let _ = auto.set_checked(l.is_enabled().unwrap_or(!on));
        }
        "quit" => app.exit(0),
        _ => {}
    })
    .on_tray_icon_event(|t, ev| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
            show(t.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}
