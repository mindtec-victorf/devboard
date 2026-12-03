#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::image::Image;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Requests from agents waiting for the person, as last counted by `watch`.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Starts AnyBoard (devboard) as a desktop app: serves the board of the data root the CLI uses (`DEVBOARD_HOME`, else `~/.devboard`) on a free localhost port, opens it in a window (hidden when started with `--hidden`, as the system does at login), and adds a tray icon that counts the requests waiting for the person (see `watch`). Closing the window hides it to the tray; starting the app again brings the open window forward, or, with `--notice <route> <title> <body>`, shows that notice instead (see `toast`); links to other sites open in the default browser. Exits with a message when the server cannot start.
fn main() {
    if std::env::var("DEVBOARD_LANG").map_or(true, |l| l.trim().is_empty()) {
        if let Some(l) = system_lang() {
            std::env::set_var("DEVBOARD_LANG", l);
        }
    }
    let home = devboard::store::db::home();
    let port = match devboard::server::spawn(home.clone()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("devboard: the board server did not start: {}", e.message());
            std::process::exit(1);
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| match notice(&args) {
            Some((route, title, body)) => toast(app, route, title, body),
            None => show(app),
        }))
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
            let args: Vec<String> = std::env::args().collect();
            if let Some((route, title, body)) = notice(&args) {
                toast(app.handle(), route, title, body);
            }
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

/// Returns the notice asked for in `args`, the strings that follow `--notice`: (route, title, body); None without `--notice` or with fewer than three strings after it.
fn notice(args: &[String]) -> Option<(String, String, String)> {
    let i = args.iter().position(|a| a == "--notice")?;
    match &args[i + 1..] {
        [r, t, b, ..] => Some((r.clone(), t.clone(), b.clone())),
        _ => None,
    }
}

/// Returns the window hash for a notice `route` (`b/<board>/c/<card>`), `#/<route>`, or None when the route holds anything besides ASCII letters, digits, `/`, `-`, `_` and `.`.
fn hash_of(route: &str) -> Option<String> {
    route.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.')).then(|| format!("#/{route}"))
}

/// Shows the board window on `route` (see `hash_of`); an invalid route shows the window where it was.
fn open(app: &AppHandle, route: &str) {
    if let Some(w) = app.get_webview_window("main") {
        if let Some(h) = hash_of(route) {
            let _ = w.eval(format!("location.hash = '{h}'"));
        }
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Shows a system notice under the app's own name and icon (Windows toast for the app id), with the logo (written to `anyboard-logo.png` in the temp folder), `title`, `body` and an Open card button; clicking the notice or the button opens `route` in the window (see `open`) on the app's main thread. One thread, alive as long as the app, shows every notice and receives its clicks. On other systems it does nothing.
fn toast(app: &AppHandle, route: String, title: String, body: String) {
    #[cfg(windows)]
    {
        use std::sync::{mpsc, Mutex, OnceLock};
        static QUEUE: OnceLock<Mutex<mpsc::Sender<(String, String, String)>>> = OnceLock::new();
        let queue = QUEUE.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<(String, String, String)>();
            let handle = app.clone();
            let id = app.config().identifier.clone();
            let label = if labels()[0].starts_with("Abrir") { "Abrir card" } else { "Open card" };
            let logo = std::env::temp_dir().join("anyboard-logo.png");
            let _ = std::fs::write(&logo, include_bytes!("../icons/128x128.png"));
            std::thread::spawn(move || {
                for (route, title, body) in rx {
                    let (h, r) = (handle.clone(), route.clone());
                    let _ = tauri_winrt_notification::Toast::new(&id)
                        .icon(&logo, tauri_winrt_notification::IconCrop::Square, "AnyBoard")
                        .title(&title)
                        .text1(&body)
                        .add_button(label, &route)
                        .on_activated(move |_| {
                            let (h2, r2) = (h.clone(), r.clone());
                            let _ = h.run_on_main_thread(move || open(&h2, &r2));
                            Ok(())
                        })
                        .show();
                }
            });
            Mutex::new(tx)
        });
        if let Ok(tx) = queue.lock() {
            let _ = tx.send((route, title, body));
        }
    }
    #[cfg(not(windows))]
    let _ = (app, route, title, body);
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
    use super::{dotted, hash_of, notice, system_lang, tooltip};

    /// On Windows the session language reads as a tag such as `pt-BR`.
    #[cfg(windows)]
    #[test]
    fn system_lang_is_a_tag() {
        assert!(system_lang().is_some_and(|l| l.len() >= 2 && l.is_ascii()));
    }

    #[test]
    fn notice_args_and_route() {
        let a: Vec<String> = ["app", "--hidden", "--notice", "b/site/c/7", "Site", "#7 Login"].map(String::from).to_vec();
        assert_eq!(notice(&a), Some(("b/site/c/7".into(), "Site".into(), "#7 Login".into())));
        assert_eq!(notice(&a[..5]), None);
        assert_eq!(hash_of("b/site/c/7").as_deref(), Some("#/b/site/c/7"));
        assert_eq!(hash_of("b/x';alert(1)//"), None);
    }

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

/// Returns the language of the person's Windows session as a BCP 47 tag such as `pt-BR`, or None on other systems or when Windows does not give one. `main` sets it as `DEVBOARD_LANG` when that is unset, so the board, the tray menu and the notices follow the system language.
fn system_lang() -> Option<String> {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85];
        let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
    }
    #[cfg(not(windows))]
    None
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
