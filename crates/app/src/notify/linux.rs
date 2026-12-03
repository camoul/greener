//! Linux : org.freedesktop.Notifications via notify-rust.
//! Pas encore testé sur un vrai bureau (voir le plan).

use super::{Action, Permission, handle_action, set_permission};
use notify_rust::{Notification, Timeout};

pub fn init() {
    match notify_rust::get_capabilities() {
        Ok(caps) if caps.iter().any(|c| c == "actions") => set_permission(Permission::Granted),
        Ok(_) => {
            eprintln!("[greener] le démon de notification ne gère pas les boutons");
            set_permission(Permission::Granted);
        }
        Err(e) => {
            eprintln!("[greener] pas de démon de notification : {e}");
            set_permission(Permission::Unavailable);
        }
    }
}

pub fn post(id: &str, title: &str, body: &str, with_actions: bool) {
    let mut n = Notification::new();
    n.appname("Greener").summary(title).body(body).action("default", greener_core::i18n::pick("Open", "Ouvrir"));
    if with_actions {
        n.action("approve", "Approve").action("mute", "Mute");
    }
    n.timeout(Timeout::Never);
    let handle = match n.show() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[greener] notification : {e}");
            return;
        }
    };
    let id = id.to_string();
    // wait_for_action bloque jusqu'au clic ou à la fermeture.
    std::thread::spawn(move || {
        handle.wait_for_action(|a| {
            let action = match a {
                "approve" => Action::Approve,
                "mute" => Action::Mute,
                "default" => Action::Open,
                _ => Action::Dismissed,
            };
            handle_action(&id, action);
        })
    });
}
