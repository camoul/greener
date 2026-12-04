//! Greener : app de barre des menus (macOS) / zone de notification (Linux, Windows).
//!
//! - un poller interroge GitHub toutes les N secondes via `greener-core`
//! - l'icône affiche le nombre de PRs à revoir, un clic ouvre le popover
//! - les nouvelles PRs déclenchent une notification avec Approve / Mute

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod notify;
mod settings;
#[cfg(target_os = "macos")]
mod panel;

use chrono::{DateTime, Utc};
use greener_core::config::{Config, SortOrder};
use greener_core::github::{self, Client};
use greener_core::store::State;
use greener_core::i18n::{self, Lang, pick};
use greener_core::{PullRequest, auth, feed, tr};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Notify;

/// Délai pendant lequel une approbation lancée depuis le popover peut être annulée.
const UNDO_DELAY: Duration = Duration::from_secs(5);
/// Au-delà, une seule notification groupée.
const MAX_INDIVIDUAL_NOTIFS: usize = 3;
const POPOVER: &str = "popover";
const TRAY: &str = "main";

#[derive(Default)]
struct Inner {
    config: Config,
    state: State,
    visible: Vec<PullRequest>,
    muted: Vec<PullRequest>,
    login: Option<String>,
    last_sync: Option<DateTime<Utc>>,
    error: Option<String>,
    syncing: bool,
    /// Approbations en attente (fenêtre d'annulation), par ID de PR.
    pending: HashMap<String, Pending>,
    /// Les réglages ont élargi la recherche : la prochaine synchro ne notifie pas
    /// (sinon ajouter un repo favori déclencherait une notif par PR ouverte).
    silent_next_sync: bool,
}

struct Pending {
    pr: PullRequest,
    deadline: DateTime<Utc>,
    task: tauri::async_runtime::JoinHandle<()>,
}

struct AppState {
    inner: Mutex<Inner>,
    client: Mutex<Option<Client>>,
    refresh: Notify,
    /// Horodatage (ms) du dernier masquage du popover sur perte de focus.
    last_blur_hide: AtomicI64,
    /// Le popover a reçu le focus depuis son dernier affichage. Sous Linux, une
    /// fenêtre ouverte depuis le menu de l'icône peut perdre un focus qu'elle n'a
    /// jamais eu : on ne la masque sur perte de focus qu'après l'avoir eu.
    popover_focused: AtomicBool,
    /// Entrée « Show PRs (n) » du menu de l'icône, dont le compteur suit la liste.
    open_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    /// Rectangle de l'icône dans la barre des menus (pixels physiques), connu après un clic.
    tray_rect: Mutex<Option<TrayRect>>,
}

#[derive(Clone, Copy)]
struct TrayRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Serialize, Clone)]
struct PendingView {
    id: String,
    reference: String,
    deadline: DateTime<Utc>,
}

#[derive(Serialize, Clone)]
struct Snapshot {
    login: Option<String>,
    visible: Vec<PullRequest>,
    muted: Vec<PullRequest>,
    pending: Vec<PendingView>,
    last_sync: Option<DateTime<Utc>>,
    error: Option<String>,
    syncing: bool,
    notifications: notify::Permission,
    favorites: usize,
    lang: Lang,
    sort: SortOrder,
}

impl Inner {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            login: self.login.clone(),
            visible: self
                .visible
                .iter()
                .filter(|p| !self.pending.contains_key(&p.id))
                .cloned()
                .collect(),
            muted: self.muted.clone(),
            pending: self
                .pending
                .iter()
                .map(|(id, p)| PendingView { id: id.clone(), reference: p.pr.reference(), deadline: p.deadline })
                .collect(),
            last_sync: self.last_sync,
            error: self.error.clone(),
            syncing: self.syncing,
            notifications: notify::permission(),
            favorites: self.config.favorites.len(),
            lang: self.config.language,
            sort: self.config.sort,
        }
    }

    fn find(&self, id: &str) -> Option<PullRequest> {
        self.visible.iter().chain(&self.muted).find(|p| p.id == id).cloned()
    }
}

fn state(app: &AppHandle) -> &AppState {
    app.state::<AppState>().inner()
}

/// Pousse l'état courant vers le popover et met à jour le compteur de l'icône.
fn publish(app: &AppHandle) {
    let snap = state(app).inner.lock().unwrap().snapshot();
    if let Some(tray) = app.tray_by_id(TRAY) {
        let n = snap.visible.len();
        let _ = tray.set_title(if n > 0 { Some(n.to_string()) } else { None });
        let tip = match (&snap.error, n) {
            (Some(e), _) => format!("Greener: {e}"),
            (None, 0) => tr!("Greener: nothing to review", "Greener : rien à revoir"),
            (None, n) => tr!("Greener: {n} PR(s) to review", "Greener : {n} PR(s) à revoir"),
        };
        let _ = tray.set_tooltip(Some(tip));
    }
    if let Some(item) = state(app).open_item.lock().unwrap().as_ref() {
        let _ = item.set_text(open_label(snap.visible.len()));
    }
    let _ = app.emit("snapshot", snap);
}

fn open_label(n: usize) -> String {
    match n {
        0 => pick("Show PRs", "Afficher les PRs").to_string(),
        n => tr!("Show PRs ({n})", "Afficher les PRs ({n})"),
    }
}

/// Menu de l'icône, dans la langue courante. Sous Linux, AppIndicator ne
/// transmet pas les clics sur l'icône : ce menu est le seul accès au popover.
fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let n = state(app).inner.lock().unwrap().visible.len();
    let open = MenuItem::with_id(app, "open", open_label(n), true, None::<&str>)?;
    *state(app).open_item.lock().unwrap() = Some(open.clone());
    let refresh = MenuItem::with_id(app, "refresh", pick("Refresh", "Actualiser"), true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", pick("Settings…", "Réglages…"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", pick("Quit Greener", "Quitter Greener"), true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    Menu::with_items(app, &[&open, &refresh, &settings, &sep, &quit])
}

/// Applique une nouvelle langue au processus, au menu de l'icône et aux fenêtres.
fn apply_lang(app: &AppHandle, lang: Lang) {
    i18n::set_lang(lang);
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY), tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
    settings::retitle(app);
}

/// Client GitHub en cache, créé au premier appel. Lire le token lance `gh` :
/// on le fait hors des threads async.
async fn client(app: &AppHandle) -> anyhow::Result<Client> {
    if let Some(c) = state(app).client.lock().unwrap().clone() {
        return Ok(c);
    }
    let token = tauri::async_runtime::spawn_blocking(auth::resolve_token).await??;
    let c = Client::new(token)?;
    *state(app).client.lock().unwrap() = Some(c.clone());
    Ok(c)
}

// ---------------------------------------------------------------------------
// Synchro
// ---------------------------------------------------------------------------

async fn sync_once(app: &AppHandle) {
    let cfg = {
        let mut inner = state(app).inner.lock().unwrap();
        inner.syncing = true;
        inner.config.clone()
    };
    publish(app);

    let result = async {
        let client = client(app).await?;
        let login_missing = state(app).inner.lock().unwrap().login.is_none();
        if login_missing {
            let login = client.viewer_login().await?;
            state(app).inner.lock().unwrap().login = Some(login);
        }
        feed::fetch(&client, &cfg).await
    }
    .await;

    let new = {
        let mut inner = state(app).inner.lock().unwrap();
        inner.syncing = false;
        match result {
            Ok(prs) => {
                let up = inner.state.apply(prs);
                if let Err(e) = inner.state.save() {
                    eprintln!("[greener] sauvegarde de l'état : {e:#}");
                }
                inner.visible = up.visible;
                inner.muted = up.muted;
                inner.last_sync = Some(Utc::now());
                inner.error = None;
                if std::mem::take(&mut inner.silent_next_sync) {
                    Vec::new()
                } else {
                    up.new.into_iter().filter(|p| !inner.pending.contains_key(&p.id)).collect()
                }
            }
            Err(e) => {
                // Token refusé : il sera relu au prochain tour (après `gh auth login`).
                if github::is_unauthorized(&e) {
                    *state(app).client.lock().unwrap() = None;
                }
                inner.error = Some(format!("{e:#}"));
                Vec::new()
            }
        }
    };
    publish(app);

    if new.len() > MAX_INDIVIDUAL_NOTIFS {
        notify::show_summary(new.len());
    } else {
        new.iter().for_each(notify::show_pr);
    }
}

async fn sync_loop(app: AppHandle) {
    loop {
        sync_once(&app).await;
        let secs = state(&app).inner.lock().unwrap().config.poll_interval_secs;
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(secs)) => {}
            _ = state(&app).refresh.notified() => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Actions (popover et notifications)
// ---------------------------------------------------------------------------

/// Envoie l'approbation à GitHub. En cas d'échec, la PR revient dans la liste.
async fn send_approve(app: &AppHandle, pr: PullRequest) {
    let comment = state(app).inner.lock().unwrap().config.approve_comment.clone();
    let res = match client(app).await {
        Ok(c) => c.approve(&pr.id, comment.as_deref()).await,
        Err(e) => Err(e),
    };
    {
        let mut inner = state(app).inner.lock().unwrap();
        inner.pending.remove(&pr.id);
        match res {
            Ok(()) => inner.visible.retain(|p| p.id != pr.id),
            Err(e) => inner.error = Some(tr!("Approving {} failed: {e:#}", "Approbation de {} échouée : {e:#}", pr.reference())),
        }
    }
    publish(app);
}

/// Approbation directe, sans délai : utilisée par le bouton de la notification.
pub fn approve_now(app: &AppHandle, id: &str) {
    let Some(pr) = state(app).inner.lock().unwrap().find(id) else {
        eprintln!("[greener] approve : PR {id} inconnue");
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move { send_approve(&app, pr).await });
}

pub fn mute_now(app: &AppHandle, id: &str) {
    {
        let mut inner = state(app).inner.lock().unwrap();
        let Some(pr) = inner.visible.iter().find(|p| p.id == id).cloned() else { return };
        inner.state.mute(&pr);
        if let Err(e) = inner.state.save() {
            inner.error = Some(format!("{e:#}"));
        }
        inner.visible.retain(|p| p.id != id);
        inner.muted.push(pr);
    }
    publish(app);
}

#[tauri::command]
fn snapshot(app: AppHandle) -> Snapshot {
    state(&app).inner.lock().unwrap().snapshot()
}

#[tauri::command]
fn refresh(app: AppHandle) {
    state(&app).refresh.notify_one();
}

/// Approbation depuis le popover : part après UNDO_DELAY sauf annulation.
#[tauri::command]
fn approve(app: AppHandle, id: String) -> Result<(), String> {
    let mut inner = state(&app).inner.lock().unwrap();
    if inner.pending.contains_key(&id) {
        return Ok(());
    }
    let pr = inner.find(&id).ok_or_else(|| tr!("PR not found", "PR introuvable"))?;
    let app2 = app.clone();
    let pr2 = pr.clone();
    let task = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(UNDO_DELAY).await;
        send_approve(&app2, pr2).await;
    });
    let deadline = Utc::now() + chrono::Duration::from_std(UNDO_DELAY).unwrap();
    inner.pending.insert(id, Pending { pr, deadline, task });
    drop(inner);
    publish(&app);
    Ok(())
}

#[tauri::command]
fn cancel_approve(app: AppHandle, id: String) {
    if let Some(p) = state(&app).inner.lock().unwrap().pending.remove(&id) {
        p.task.abort();
    }
    publish(&app);
}

#[tauri::command]
fn mute(app: AppHandle, id: String) {
    mute_now(&app, &id);
}

#[tauri::command]
fn unmute(app: AppHandle, id: String) {
    {
        let mut inner = state(&app).inner.lock().unwrap();
        inner.state.unmute(&id);
        if let Err(e) = inner.state.save() {
            inner.error = Some(format!("{e:#}"));
        }
        if let Some(pos) = inner.muted.iter().position(|p| p.id == id) {
            // L'ordre d'affichage est calculé par le popover.
            let pr = inner.muted.remove(pos);
            inner.visible.push(pr);
        }
    }
    publish(&app);
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err(tr!("URL rejected", "URL refusée"));
    }
    hide_popover(&app);
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_settings(app: AppHandle) -> Result<(), String> {
    hide_popover(&app);
    settings::open(&app).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_notification_settings() {
    notify::open_system_settings();
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ---------------------------------------------------------------------------
// Popover
// ---------------------------------------------------------------------------

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn hide_popover(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(POPOVER) {
        let _ = w.hide();
    }
}

pub fn show_popover(app: &AppHandle) {
    // Peut être appelé depuis le thread des notifications : AppKit exige le thread principal.
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(w) = app2.get_webview_window(POPOVER) else { return };
        state(&app2).popover_focused.store(false, Ordering::Relaxed);
        position_popover(&app2, &w);
        #[cfg(target_os = "macos")]
        panel::show(&w);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = w.show();
            let _ = w.set_focus();
        }
        let _ = app2.emit("popover-shown", ());
    });
}

/// Place le popover juste sous l'icône, centré, sans déborder de l'écran.
/// Un panneau au niveau « menu » n'est pas repoussé sous la barre des menus par
/// macOS : la position doit donc être juste. Sans position d'icône connue
/// (Linux/AppIndicator, ou ouverture depuis une notification) : coin haut droit,
/// bas droit sous Windows.
fn position_popover(app: &AppHandle, w: &tauri::WebviewWindow) {
    const GAP: f64 = 6.0; // points
    let Ok(size) = w.outer_size() else { return };
    let (ww, wh) = (size.width as f64, size.height as f64);
    let tray = *state(app).tray_rect.lock().unwrap();

    let monitor = tray
        .and_then(|t| {
            app.available_monitors().ok()?.into_iter().find(|m| {
                let (p, s) = (m.position(), m.size());
                let cx = t.x + t.w / 2.0;
                cx >= p.x as f64 && cx < p.x as f64 + s.width as f64
            })
        })
        .or_else(|| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return };
    let scale = monitor.scale_factor();
    let gap = GAP * scale;
    let wa = monitor.work_area();
    let (left, top) = (wa.position.x as f64, wa.position.y as f64);
    let right = left + wa.size.width as f64;
    let bottom = top + wa.size.height as f64;

    // Barre en haut (macOS, GNOME) : sous l'icône. Barre des tâches en bas
    // (Windows, KDE) : au-dessus de l'icône.
    let mid = monitor.position().y as f64 + monitor.size().height as f64 / 2.0;
    let (x, y) = match tray {
        Some(t) if t.y > mid => (t.x + t.w / 2.0 - ww / 2.0, (t.y - wh - gap).min(bottom - wh - gap)),
        Some(t) => (t.x + t.w / 2.0 - ww / 2.0, (t.y + t.h + gap).max(top + gap)),
        None if cfg!(windows) => (right - ww - gap * 2.0, bottom - wh - gap),
        None => (right - ww - gap * 2.0, top + gap),
    };
    let x = x.clamp(left + gap, (right - ww - gap).max(left + gap));
    let y = y.min((bottom - wh).max(top));
    let _ = w.set_position(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

fn toggle_popover(app: &AppHandle) {
    let Some(w) = app.get_webview_window(POPOVER) else { return };
    // Cliquer sur l'icône pendant que le popover est ouvert lui fait d'abord
    // perdre le focus (donc il se masque) : on ne le rouvre pas dans la foulée.
    let just_hidden = now_ms() - state(app).last_blur_hide.load(Ordering::Relaxed) < 300;
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
    } else if !just_hidden {
        show_popover(app);
    }
}

// ---------------------------------------------------------------------------

fn main() {
    let config = Config::load().unwrap_or_else(|e| {
        eprintln!("[greener] config ignorée : {e:#}");
        Config::default()
    });
    i18n::set_lang(config.language);
    let saved = State::load().unwrap_or_else(|e| {
        eprintln!("[greener] état ignoré : {e:#}");
        State::default()
    });

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(AppState {
            inner: Mutex::new(Inner { config, state: saved, ..Default::default() }),
            client: Mutex::new(None),
            refresh: Notify::new(),
            last_blur_hide: AtomicI64::new(0),
            popover_focused: AtomicBool::new(false),
            open_item: Mutex::new(None),
            tray_rect: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            refresh,
            approve,
            cancel_approve,
            mute,
            unmute,
            open_url,
            open_settings,
            open_notification_settings,
            settings::get_settings,
            settings::save_settings,
            settings::check_repo,
            settings::set_autostart,
            settings::reconnect,
            quit
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();

            let menu = tray_menu(&handle)?;

            // macOS : silhouette monochrome adaptée au thème de la barre des menus.
            // Linux : icône couleur, une silhouette noire disparaîtrait sur un panneau sombre.
            #[cfg(target_os = "macos")]
            let tray = TrayIconBuilder::with_id(TRAY)
                .icon_templated(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?);
            #[cfg(not(target_os = "macos"))]
            let tray = TrayIconBuilder::with_id(TRAY)
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?);
            tray
                .tooltip("Greener")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { rect, .. } | TrayIconEvent::Enter { rect, .. } = &event {
                        let scale = tray
                            .app_handle()
                            .get_webview_window(POPOVER)
                            .and_then(|w| w.scale_factor().ok())
                            .unwrap_or(1.0);
                        let p = rect.position.to_physical::<f64>(scale);
                        let s = rect.size.to_physical::<f64>(scale);
                        *state(tray.app_handle()).tray_rect.lock().unwrap() =
                            Some(TrayRect { x: p.x, y: p.y, w: s.width, h: s.height });
                    }
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_popover(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => toggle_popover(app),
                    "refresh" => state(app).refresh.notify_one(),
                    "settings" => {
                        let _ = open_settings(app.clone());
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            if let Some(w) = app.get_webview_window(POPOVER) {
                #[cfg(target_os = "macos")]
                panel::convert(&w);
                let h = handle.clone();
                w.on_window_event(move |e| match e {
                    WindowEvent::Focused(true) => state(&h).popover_focused.store(true, Ordering::Relaxed),
                    WindowEvent::Focused(false) => {
                        // macOS : le panneau prend toujours le focus, on masque directement.
                        let had_focus = cfg!(target_os = "macos")
                            || state(&h).popover_focused.swap(false, Ordering::Relaxed);
                        if had_focus && let Some(w) = h.get_webview_window(POPOVER) {
                            let _ = w.hide();
                            state(&h).last_blur_hide.store(now_ms(), Ordering::Relaxed);
                        }
                    }
                    _ => {}
                });
            }

            notify::init(handle.clone());
            tauri::async_runtime::spawn(sync_loop(handle));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("impossible de démarrer Greener");

    app.run(|_app, event| {
        // L'app vit dans la barre des menus : masquer le popover ne la quitte pas.
        if let RunEvent::ExitRequested { api, code: None, .. } = event {
            api.prevent_exit();
        }
    });
}
