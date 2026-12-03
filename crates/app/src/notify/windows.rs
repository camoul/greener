//! Windows : toasts WinRT avec boutons Approve / Mute.
//!
//! Windows n'affiche un toast que si son AppUserModelID correspond à un
//! raccourci du menu Démarrer. Les installeurs Tauri (NSIS et MSI) créent ce
//! raccourci avec l'identifiant du bundle. En `tauri dev` il n'existe pas :
//! on emprunte alors l'ID de PowerShell, comme le recommande la crate.

use super::{Action, Permission, handle_action, set_permission};
use tauri_winrt_notification::{Duration, Toast};

const APP_ID: &str = if cfg!(debug_assertions) { Toast::POWERSHELL_APP_ID } else { "com.camoul.greener" };

pub fn init() {
    // Pas d'API simple pour lire l'autorisation : on la suppose accordée,
    // l'utilisateur peut couper les toasts dans les paramètres Windows.
    set_permission(Permission::Granted);
}

pub fn post(id: &str, title: &str, line1: &str, line2: &str, with_actions: bool) {
    let mut toast = Toast::new(APP_ID).title(title).text1(line1).duration(Duration::Long);
    if !line2.is_empty() {
        toast = toast.text2(line2);
    }
    if with_actions {
        toast = toast.add_button("Approve", "approve").add_button("Mute", "mute");
    }
    let id = id.to_string();
    // Clic sur un bouton : son action ; clic sur le corps du toast : aucune.
    let toast = toast.on_activated(move |action| {
        let action = match action.as_deref() {
            Some("approve") => Action::Approve,
            Some("mute") => Action::Mute,
            _ => Action::Open,
        };
        handle_action(&id, action);
        Ok(())
    });
    if let Err(e) = toast.show() {
        eprintln!("[greener] notification : {e}");
    }
}

pub fn open_settings() {
    let _ = std::process::Command::new("explorer").arg("ms-settings:notifications").spawn();
}
