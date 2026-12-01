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

/// Shows a desktop notice to the person, fire and forget: returns false without doing anything when DEVBOARD_NOTIFY is 0, off, false or no (any case, surrounding spaces ignored) or when no notifier exists or it fails to start; otherwise starts the notifier with DEVBOARD_NOTIFY_TITLE = `devboard · <title>` (120 characters at most) and DEVBOARD_NOTIFY_BODY = `body` (300 at most), never waits for it, and returns true.
pub fn user(title: &str, body: &str) -> bool {
    let flag = std::env::var("DEVBOARD_NOTIFY").unwrap_or_else(|_| "1".into()).trim().to_lowercase();
    if ["0", "off", "false", "no"].contains(&flag.as_str()) {
        return false;
    }
    let Some(mut cmd) = command() else { return false };
    let t: String = format!("devboard · {title}").chars().take(120).collect();
    let b: String = body.chars().take(300).collect();
    cmd.env("DEVBOARD_NOTIFY_TITLE", t).env("DEVBOARD_NOTIFY_BODY", b);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().is_ok()
}

/// Tells the person that an agent handed them a card: the notice title is the board title (else its id) and the body is `#<card> <card title>` plus `: <text>` when there is text; writes by `human` stay silent.
pub fn tell_user(board_title: &str, cid: &str, card_title: &str, text: Option<&str>, by: &str) -> bool {
    if by == "human" {
        return false;
    }
    let body = format!("#{cid} {card_title}") + &text.filter(|t| !t.is_empty()).map(|t| format!(": {t}")).unwrap_or_default();
    user(board_title, &body)
}
