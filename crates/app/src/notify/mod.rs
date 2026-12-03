//! Notifications système avec boutons Approve / Mute.
//!
//! L'identifiant de chaque notification est l'ID GraphQL de la PR : c'est ce
//! qui revient quand l'utilisateur clique sur un bouton.

use greener_core::PullRequest;
use serde::Serialize;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use tauri::AppHandle;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Unknown,
    Granted,
    Denied,
    /// L'app tourne hors d'un bundle .app (`tauri dev`) : macOS refuse les notifications.
    Unavailable,
}

static PERMISSION: AtomicU8 = AtomicU8::new(0);
static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn permission() -> Permission {
    match PERMISSION.load(Ordering::Relaxed) {
        1 => Permission::Granted,
        2 => Permission::Denied,
        3 => Permission::Unavailable,
        _ => Permission::Unknown,
    }
}

pub(crate) fn set_permission(p: Permission) {
    let v = match p {
        Permission::Unknown => 0,
        Permission::Granted => 1,
        Permission::Denied => 2,
        Permission::Unavailable => 3,
    };
    let changed = PERMISSION.swap(v, Ordering::Relaxed) != v;
    if changed && let Some(app) = APP.get() {
        crate::publish(app);
    }
}

/// Ce que l'utilisateur a fait sur une notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Approve,
    Mute,
    Open,
    Dismissed,
}

pub(crate) fn handle_action(pr_id: &str, action: Action) {
    let Some(app) = APP.get() else { return };
    match action {
        Action::Approve => crate::approve_now(app, pr_id),
        Action::Mute => crate::mute_now(app, pr_id),
        Action::Open => crate::show_popover(app),
        Action::Dismissed => {}
    }
}

/// Identifiant de la notification groupée (« 5 nouvelles PRs »).
pub(crate) const SUMMARY_ID: &str = "greener-summary";

pub fn init(app: AppHandle) {
    let _ = APP.set(app);
    #[cfg(target_os = "macos")]
    mac::init();
    #[cfg(target_os = "linux")]
    linux::init();
}

pub fn show_pr(pr: &PullRequest) {
    let title = format!("{} · {}", pr.reference(), pr.primary_reason().label().to_lowercase());
    let subtitle = format!("@{} · +{} −{} · CI {}", pr.author, pr.additions, pr.deletions, pr.ci.symbol());
    #[cfg(target_os = "macos")]
    mac::post(&pr.id, &title, &subtitle, &pr.title, true);
    #[cfg(target_os = "linux")]
    linux::post(&pr.id, &title, &format!("{}\n{subtitle}", pr.title), true);
}

pub fn show_summary(count: usize) {
    let title = format!("{count} nouvelles PRs à revoir");
    #[cfg(target_os = "macos")]
    mac::post(SUMMARY_ID, &title, "", "Clique pour ouvrir la liste", false);
    #[cfg(target_os = "linux")]
    linux::post(SUMMARY_ID, &title, "Clique pour ouvrir la liste", false);
}

pub fn open_system_settings() {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
        .spawn();
}
