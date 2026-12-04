//! Notifications de fin de rip : bureau (notify-send) et webhook (POST JSON).

use discogre_config::NotificationsConfig;
use std::path::Path;

/// Envoie une notification sur le bureau.
/// Ne fait rien si `desktop` est désactivé (ou si l'outil est absent).
pub fn notify_desktop(config: &NotificationsConfig, summary: &str, output: &Path) {
    if !config.desktop {
        return;
    }
    show(summary, &format!("{summary}\n{}", output.display()));
}

#[cfg(unix)]
fn show(summary: &str, body: &str) {
    let Some(notify_send) = discogre_process::which("notify-send") else {
        tracing::debug!("notify-send absent — notification bureau ignorée");
        return;
    };
    let _ = std::process::Command::new(notify_send)
        .args(["discogre", summary, body])
        .spawn()
        .map(|mut c| c.wait());
}

/// Toast WinRT via Windows PowerShell. Les textes passent par l'environnement,
/// jamais par interpolation dans le script.
#[cfg_attr(not(windows), allow(dead_code))]
const TOAST_SCRIPT: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null
$x = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$t = $x.GetElementsByTagName('text')
$t.Item(0).AppendChild($x.CreateTextNode($env:DISCOGRE_TOAST_TITLE)) > $null
$t.Item(1).AppendChild($x.CreateTextNode($env:DISCOGRE_TOAST_BODY)) > $null
$app = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($app).Show([Windows.UI.Notifications.ToastNotification]::new($x))
"#;

/// Arguments de `powershell.exe` (avant le script). Pas de `-WindowStyle
/// Hidden` : PowerShell masquerait la console partagée de l'utilisateur ;
/// l'absence de fenêtre est obtenue par `CREATE_NO_WINDOW`.
#[cfg_attr(not(windows), allow(dead_code))]
const POWERSHELL_ARGS: [&str; 3] = ["-NoProfile", "-NonInteractive", "-Command"];

#[cfg(windows)]
fn show(_summary: &str, body: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let r = std::process::Command::new("powershell.exe")
        .args(POWERSHELL_ARGS)
        .arg(TOAST_SCRIPT)
        .creation_flags(CREATE_NO_WINDOW)
        .env("DISCOGRE_TOAST_TITLE", "discogre")
        .env("DISCOGRE_TOAST_BODY", body)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if !matches!(r, Ok(s) if s.success()) {
        tracing::debug!("notification Windows impossible : {r:?}");
    }
}

/// POST un JSON vers `webhook_url`. Ne fait rien si l'URL est vide.
pub fn notify_webhook(config: &NotificationsConfig, summary: &str, output: &Path, success: bool) {
    if config.webhook_url.is_empty() {
        return;
    }
    let payload = serde_json::json!({
        "event": if success { "rip_finished" } else { "rip_failed" },
        "summary": summary,
        "output": output.display().to_string(),
        "success": success,
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build();
    let Ok(client) = client else { return };
    let url = config.webhook_url.clone();
    let resp = client.post(&url).json(&payload).send();
    match resp {
        Ok(r) if r.status().is_success() => {
            tracing::debug!("webhook notifié : {url}");
        }
        Ok(r) => {
            tracing::warn!("webhook {url} a répondu {}", r.status());
        }
        Err(e) => {
            tracing::warn!("webhook {url} injoignable : {e}");
        }
    }
}

/// Envoie les notifications configurées (bureau + webhook) après un rip.
pub fn notify_rip_finished(
    config: &NotificationsConfig,
    summary: &str,
    output: &Path,
    success: bool,
) {
    notify_desktop(config, summary, output);
    notify_webhook(config, summary, output, success);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_disabled_is_noop() {
        let cfg = NotificationsConfig {
            desktop: false,
            webhook_url: String::new(),
        };
        // Ne doit pas paniquer.
        notify_desktop(&cfg, "test", Path::new("/tmp/x"));
    }

    #[test]
    fn webhook_empty_url_is_noop() {
        let cfg = NotificationsConfig {
            desktop: false,
            webhook_url: String::new(),
        };
        notify_webhook(&cfg, "test", Path::new("/tmp/x"), true);
    }

    #[test]
    fn toast_script_reads_env_only() {
        assert!(TOAST_SCRIPT.contains("$env:DISCOGRE_TOAST_TITLE"));
        assert!(TOAST_SCRIPT.contains("$env:DISCOGRE_TOAST_BODY"));
    }

    #[test]
    fn powershell_does_not_hide_shared_console() {
        assert!(!POWERSHELL_ARGS.contains(&"-WindowStyle"));
        assert_eq!(POWERSHELL_ARGS.last(), Some(&"-Command"));
    }
}
