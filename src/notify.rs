use std::path::PathBuf;
use std::process::{Command, Stdio};

const WIN_TOAST: &str = "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null;$t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02);$x = $t.GetElementsByTagName('text');$x.Item(0).AppendChild($t.CreateTextNode($env:DEVBOARD_NOTIFY_TITLE)) > $null;$x.Item(1).AppendChild($t.CreateTextNode($env:DEVBOARD_NOTIFY_BODY)) > $null;[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($t))";
const MAC_SCRIPT: &str = "display notification (system attribute \"DEVBOARD_NOTIFY_BODY\") with title (system attribute \"DEVBOARD_NOTIFY_TITLE\")";

/// Returns whether a program can be found on PATH.
fn which(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(program);
        p.is_file() || (cfg!(windows) && d.join(format!("{program}.exe")).is_file())
    })
}

/// Returns the command that shows a desktop notice on this machine: `DEVBOARD_NOTIFY_CMD` run through the shell when set; else a Windows toast through PowerShell, the macOS Notification Center through osascript, or notify-send; None when none is available. The notice text never appears in the command: it travels in DEVBOARD_NOTIFY_TITLE and DEVBOARD_NOTIFY_BODY.
fn command() -> Option<Command> {
    if let Some(custom) = std::env::var("DEVBOARD_NOTIFY_CMD").ok().filter(|c| !c.is_empty()) {
        let mut c = if cfg!(windows) { Command::new("cmd.exe") } else { Command::new("/bin/sh") };
        c.arg(if cfg!(windows) { "/c" } else { "-c" }).arg(custom);
        return Some(c);
    }
    if cfg!(windows) && which("powershell") {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", WIN_TOAST]);
        return Some(c);
    }
    if cfg!(target_os = "macos") && which("osascript") {
        let mut c = Command::new("osascript");
        c.args(["-e", MAC_SCRIPT]);
        return Some(c);
    }
    if which("notify-send") {
        let mut c = Command::new("sh");
        c.args(["-c", "notify-send \"$DEVBOARD_NOTIFY_TITLE\" \"$DEVBOARD_NOTIFY_BODY\""]);
        return Some(c);
    }
    None
}

/// Returns the AnyBoard desktop app that shows the notices on Windows: `DEVBOARD_APP` when set and not blank, else `%LOCALAPPDATA%\AnyBoard\devboard-app.exe` when that file exists; None on other systems.
fn app() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    if let Some(p) = std::env::var("DEVBOARD_APP").ok().filter(|p| !p.trim().is_empty()) {
        return Some(PathBuf::from(p));
    }
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("AnyBoard").join("devboard-app.exe");
    p.is_file().then_some(p)
}

/// Returns the arguments that ask the AnyBoard app to show a notice: `--hidden --notice <route> <title> <body>`. The app starts in the tray when it is not running, shows the notice under its own name and icon, and opens `route` (a page route such as `b/<board>/c/<card>`) in its window when the notice is clicked.
pub fn app_args(route: &str, title: &str, body: &str) -> Vec<String> {
    vec!["--hidden".into(), "--notice".into(), route.into(), title.into(), body.into()]
}

/// Shows a desktop notice to the person, fire and forget: returns false without doing anything when DEVBOARD_NOTIFY is 0, off, false or no (any case, surrounding spaces ignored) or when no notifier exists or it fails to start; otherwise starts the notifier with DEVBOARD_NOTIFY_TITLE = `devboard · <title>` (120 characters at most) and DEVBOARD_NOTIFY_BODY = `body` (300 at most), never waits for it, and returns true.
pub fn user(title: &str, body: &str) -> bool {
    notice(title, body, None)
}

/// Shows a notice like `user`. With a `route` and no `DEVBOARD_NOTIFY_CMD`, the AnyBoard app (see `app`) shows it with `app_args(route, title, body)` (title and body cut to the same lengths, without the `devboard · ` prefix); without the app, the system notifier of `user` shows it.
fn notice(title: &str, body: &str, route: Option<&str>) -> bool {
    let flag = std::env::var("DEVBOARD_NOTIFY").unwrap_or_else(|_| "1".into()).trim().to_lowercase();
    if ["0", "off", "false", "no"].contains(&flag.as_str()) {
        return false;
    }
    let t: String = format!("devboard · {title}").chars().take(120).collect();
    let b: String = body.chars().take(300).collect();
    let custom = std::env::var("DEVBOARD_NOTIFY_CMD").is_ok_and(|c| !c.is_empty());
    let via_app = match (route, app()) {
        (Some(r), Some(a)) if !custom => {
            let mut c = Command::new(a);
            c.args(app_args(r, &title.chars().take(120).collect::<String>(), &b));
            Some(c)
        }
        _ => None,
    };
    #[cfg(windows)]
    let long_lived = via_app.is_some();
    let Some(mut cmd) = via_app.or_else(command) else { return false };
    cmd.env("DEVBOARD_NOTIFY_TITLE", t).env("DEVBOARD_NOTIFY_BODY", b);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        if long_lived {
            own_std_handles();
        }
    }
    cmd.spawn().is_ok()
}

/// Makes this process's standard input, output and error handles non-inheritable, so a long-lived program it starts holds none of them and whoever reads this process's output sees it end when this process ends.
#[cfg(windows)]
fn own_std_handles() {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe {
            SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0);
        }
    }
}

/// Tells the person that an agent handed them card `cid` of board `board`: the notice title is the board title (else its id) and the body is `#<card> <card title>` plus `: <text>` when there is text; a click on the notice opens the card (route `b/<board>/c/<card>`) when the AnyBoard app shows it; writes by `human` stay silent.
pub fn tell_user(board_title: &str, board: &str, cid: &str, card_title: &str, text: Option<&str>, by: &str) -> bool {
    if by == "human" {
        return false;
    }
    let body = format!("#{cid} {card_title}") + &text.filter(|t| !t.is_empty()).map(|t| format!(": {t}")).unwrap_or_default();
    notice(board_title, &body, Some(&format!("b/{board}/c/{cid}")))
}
