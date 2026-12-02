#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::image::Image;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Requests from agents waiting for the person, as last counted by `watch`.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Starts AnyBoard (devboard) as a desktop app: serves the board of the data root the CLI uses (`DEVBOARD_HOME`, else `~/.devboard`) on a free localhost port, opens it in a window (hidden when started with `--hidden`, as the system does at login), and adds a tray icon that counts the requests waiting for the person (see `watch`). Closing the window hides it to the tray; starting the app again brings the open window forward; links to other sites open in the default browser. Exits with a message when the server cannot start.
fn main() {
    let home = devboard::store::db::home();
    let port = match devboard::server::spawn(home.clone()) {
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
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle, home));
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

/// Shows the board window: restores it when minimized, makes it visible and gives it the focus; while requests wait for the person it opens the For you board.
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if WAITING.load(Ordering::Relaxed) > 0 {
            let _ = w.eval("location.hash = '#/for-you'");
        }
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Counts the open requests from agents to the person every 5 seconds and mirrors the count on the tray: the tooltip says how many wait, and the icon carries a red dot while at least one does. A data root that cannot be read counts as none.
fn watch(app: AppHandle, home: std::path::PathBuf) {
    let icon = tray_icon();
    let base = (icon.rgba().to_vec(), icon.width(), icon.height());
    let marked = dotted(&base.0, base.1, base.2);
    let mut shown = usize::MAX;
    loop {
        let n = devboard::store::db::Db::open_ro(&home)
            .ok()
            .flatten()
            .and_then(|db| devboard::special::userboard::requests(&db).ok())
            .map_or(0, |r| r.len());
        WAITING.store(n, Ordering::Relaxed);
        if n != shown {
            if let Some(t) = app.tray_by_id("main") {
                let rgba = if n > 0 { marked.clone() } else { base.0.clone() };
                let _ = t.set_icon(Some(Image::new_owned(rgba, base.1, base.2)));
                let _ = t.set_tooltip(Some(tooltip(n)));
            }
            shown = n;
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

/// Returns the tray tooltip for `n` waiting requests: `AnyBoard` alone at zero, else `AnyBoard — <n> request(s) waiting for you`, in Portuguese when `DEVBOARD_LANG` starts with `pt`.
fn tooltip(n: usize) -> String {
    if n == 0 {
        return "AnyBoard".into();
    }
    let pt = std::env::var("DEVBOARD_LANG").unwrap_or_default().to_lowercase().starts_with("pt");
    match (pt, n) {
        (true, 1) => "AnyBoard — 1 pergunta esperando você".into(),
        (true, _) => format!("AnyBoard — {n} perguntas esperando você"),
        (false, 1) => "AnyBoard — 1 request waiting for you".into(),
        (false, _) => format!("AnyBoard — {n} requests waiting for you"),
    }
}

/// Returns a copy of a `w`×`h` RGBA image with an opaque red dot in its top-right corner, a quarter of the width across, ringed in white so it reads on dark and light taskbars.
fn dotted(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let r = w as f32 * 0.22;
    let (cx, cy) = (w as f32 - r - 1.0, r + 1.0);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let px = if d <= r * 0.78 { [239, 68, 68, 255] } else if d <= r { [255, 255, 255, 255] } else { continue };
            let i = ((y * w + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{dotted, tooltip};

    #[test]
    fn dot_sits_in_the_top_right_corner() {
        let (w, h) = (32u32, 32u32);
        let out = dotted(&vec![0u8; (w * h * 4) as usize], w, h);
        let px = |x: u32, y: u32| out[((y * w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(px(w - 8, 8), vec![239, 68, 68, 255]);
        assert_eq!(px(2, h - 2), vec![0, 0, 0, 0]);
    }

    #[test]
    fn tooltip_counts_requests() {
        std::env::remove_var("DEVBOARD_LANG");
        assert_eq!(tooltip(0), "AnyBoard");
        assert_eq!(tooltip(1), "AnyBoard — 1 request waiting for you");
        assert_eq!(tooltip(3), "AnyBoard — 3 requests waiting for you");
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

/// Returns the tray icon as an `Image`: the white squares of the logo on a transparent background, 64×64 RGBA, embedded at compile time from `icons/tray.png`.
fn tray_icon() -> Image<'static> {
    tauri::include_image!("icons/tray.png")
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
    tray = tray.icon(tray_icon());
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
