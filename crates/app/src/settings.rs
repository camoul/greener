//! Fenêtre de réglages : lecture et enregistrement de la config, vérification
//! des repos favoris, lancement au démarrage.

use crate::{notify, publish, state};
use greener_core::auth::{self, TokenSource};
use greener_core::config::{self, Config};
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;

const WINDOW: &str = "settings";

#[derive(Serialize)]
pub struct SettingsView {
    config: Config,
    login: Option<String>,
    token_source: Option<TokenSource>,
    token_error: Option<String>,
    autostart: bool,
    notifications: notify::Permission,
    config_path: String,
}

/// Ouvre la fenêtre de réglages, ou la ramène au premier plan si elle existe.
pub fn open(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(WINDOW) {
        w.show()?;
        return w.set_focus();
    }
    let w = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("settings.html".into()))
        .title("Réglages Greener")
        .inner_size(680.0, 500.0)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .center()
        .build()?;
    w.set_focus()
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> SettingsView {
    let (token_source, token_error) = match auth::resolve_token_with_source() {
        Ok((_, src)) => (Some(src), None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let inner = state(&app).inner.lock().unwrap();
    SettingsView {
        config: inner.config.clone(),
        login: inner.login.clone(),
        token_source,
        token_error,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        notifications: notify::permission(),
        config_path: Config::path().map(|p| p.display().to_string()).unwrap_or_default(),
    }
}

/// Enregistre la config envoyée par la fenêtre et relance une synchro si la
/// recherche a changé. Renvoie la config nettoyée (favoris normalisés, etc.).
#[tauri::command]
pub fn save_settings(app: AppHandle, config: Config) -> Result<Config, String> {
    let config = config.sanitized().map_err(|e| format!("{e:#}"))?;
    config.save().map_err(|e| format!("{e:#}"))?;
    let widened = {
        let mut inner = state(&app).inner.lock().unwrap();
        let widened = inner.config.widens_search(&config);
        let interval_changed = inner.config.poll_interval_secs != config.poll_interval_secs;
        inner.config = config.clone();
        if widened {
            inner.silent_next_sync = true;
        }
        widened || interval_changed
    };
    if widened {
        state(&app).refresh.notify_one();
    }
    publish(&app);
    Ok(config)
}

/// Vérifie qu'un repo existe et est accessible. Renvoie son nom exact (`Owner/Repo`).
#[tauri::command]
pub async fn check_repo(app: AppHandle, repo: String) -> Result<String, String> {
    let repo = config::normalize_repo(&repo).map_err(|e| format!("{e:#}"))?;
    let (owner, name) = repo.split_once('/').expect("normalisé");
    let client = crate::client(&app).map_err(|e| format!("{e:#}"))?;
    match client.repo_name(owner, name).await {
        Ok(Some(exact)) => Ok(exact),
        Ok(None) => Err(format!("{repo} introuvable, ou inaccessible avec ce compte GitHub.")),
        Err(e) => Err(format!("Vérification impossible : {e:#}")),
    }
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let al = app.autolaunch();
    let res = if enabled { al.enable() } else { al.disable() };
    res.map_err(|e| format!("{e}"))?;
    al.is_enabled().map_err(|e| format!("{e}"))
}

/// Oublie le token en cache (après `gh auth login` sur un autre compte, par exemple).
#[tauri::command]
pub fn reconnect(app: AppHandle) -> SettingsView {
    *state(&app).client.lock().unwrap() = None;
    state(&app).inner.lock().unwrap().login = None;
    state(&app).refresh.notify_one();
    get_settings(app)
}
