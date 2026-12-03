//! Spike : une notification système avec deux boutons (Approve / Mute) qui
//! renvoient un callback à l'app, sur macOS et sur Linux.
//!
//! Aucune requête GitHub ici : on affiche une fausse PR et on loggue l'action reçue.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Approve,
    Mute,
    /// Clic sur le corps de la notif (→ ouvrir la PR / le popover)
    Open,
    /// Notif fermée sans action
    Dismissed,
}

pub struct FakePr {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub body: &'static str,
}

pub const SAMPLES: &[FakePr] = &[
    FakePr {
        id: "botify/crawler#1842",
        title: "botify/crawler#1842 · revue demandée",
        subtitle: "@jdupont · +12 −4 · CI ✓",
        body: "Bump crawler timeout to 45s for JS rendering",
    },
    FakePr {
        id: "botify/infra-ci#77",
        title: "botify/infra-ci#77 · tu es mentionné",
        subtitle: "@asaid · +240 −198 · CI ✗",
        body: "Migrate deploy workflow to reusable actions",
    },
];

pub fn log(pr_id: &str, action: Action) {
    println!("[greener-spike] {pr_id} -> {action:?}");
}

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
    #[cfg(target_os = "linux")]
    linux::run();
}

// ---------------------------------------------------------------------------
// macOS : UNUserNotificationCenter (nécessite un .app bundle signé, cf. bundle.sh)
// ---------------------------------------------------------------------------
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{ClassType, define_class, msg_send};
    use objc2_foundation::{NSArray, NSDate, NSError, NSRunLoop, NSSet, NSString};
    use objc2_user_notifications::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const CATEGORY: &str = "PR_REVIEW";
    static RESPONSES: AtomicUsize = AtomicUsize::new(0);

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "GreenerNotifDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            // Afficher la bannière même si l'app est au premier plan.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                handler: &block2::DynBlock<dyn Fn()>,
            ) {
                let pr_id = response.notification().request().identifier().to_string();
                let raw = response.actionIdentifier();
                let action = unsafe {
                    if &*raw == UNNotificationDefaultActionIdentifier {
                        Action::Open
                    } else if &*raw == UNNotificationDismissActionIdentifier {
                        Action::Dismissed
                    } else if raw.to_string() == "approve" {
                        Action::Approve
                    } else {
                        Action::Mute
                    }
                };
                log(&pr_id, action);
                RESPONSES.fetch_add(1, Ordering::SeqCst);
                handler.call(());
            }
        }
    );

    fn new_delegate() -> Retained<Delegate> {
        unsafe { msg_send![Delegate::class(), new] }
    }

    fn post(center: &UNUserNotificationCenter, pr: &FakePr) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(pr.title));
        content.setSubtitle(&NSString::from_str(pr.subtitle));
        content.setBody(&NSString::from_str(pr.body));
        content.setCategoryIdentifier(&NSString::from_str(CATEGORY));
        content.setThreadIdentifier(&NSString::from_str("greener-prs"));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(pr.id),
            &content,
            None,
        );
        let id = pr.id;
        let done = RcBlock::new(move |err: *mut NSError| {
            if let Some(err) = unsafe { err.as_ref() } {
                eprintln!("[greener-spike] post {id} failed: {err:?}");
            } else {
                println!("[greener-spike] posted {id}");
            }
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }

    pub fn run() {
        let timeout = Duration::from_secs(
            std::env::var("SPIKE_TIMEOUT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(180),
        );
        let center = UNUserNotificationCenter::currentNotificationCenter();

        // Le centre garde une référence faible : `delegate` doit vivre jusqu'à la fin.
        let delegate = new_delegate();
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        let approve = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str("approve"),
            &NSString::from_str("Approve"),
            UNNotificationActionOptions::empty(), // traité en arrière-plan, sans ouvrir l'app
        );
        let mute = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str("mute"),
            &NSString::from_str("Mute"),
            UNNotificationActionOptions::empty(),
        );
        let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            &NSString::from_str(CATEGORY),
            &NSArray::from_retained_slice(&[approve, mute]),
            &NSArray::new(),
            UNNotificationCategoryOptions::CustomDismissAction,
        );
        center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));

        let auth = RcBlock::new(|granted: Bool, err: *mut NSError| {
            if let Some(err) = unsafe { err.as_ref() } {
                eprintln!("[greener-spike] authorization error: {err:?}");
            }
            println!("[greener-spike] authorization granted = {}", granted.as_bool());
            if granted.as_bool() {
                let center = UNUserNotificationCenter::currentNotificationCenter();
                for pr in SAMPLES {
                    post(&center, pr);
                }
            }
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &auth,
        );

        println!(
            "[greener-spike] waiting for clicks ({}s max, stops after {} responses)",
            timeout.as_secs(),
            SAMPLES.len()
        );
        let start = Instant::now();
        let run_loop = NSRunLoop::mainRunLoop();
        while start.elapsed() < timeout && RESPONSES.load(Ordering::SeqCst) < SAMPLES.len() {
            run_loop.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.25));
        }
        println!(
            "[greener-spike] exit: {} response(s) received",
            RESPONSES.load(Ordering::SeqCst)
        );
        drop(delegate);
    }
}

// ---------------------------------------------------------------------------
// Linux : org.freedesktop.Notifications via notify-rust (D-Bus)
// ---------------------------------------------------------------------------
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use notify_rust::{Notification, Timeout};

    pub fn run() {
        let caps = notify_rust::get_capabilities().unwrap_or_default();
        println!("[greener-spike] server capabilities: {caps:?}");
        if !caps.iter().any(|c| c == "actions") {
            eprintln!("[greener-spike] WARNING: ce démon de notification ne supporte pas les boutons");
        }

        let handles: Vec<_> = SAMPLES
            .iter()
            .map(|pr| {
                let h = Notification::new()
                    .appname("Greener")
                    .summary(pr.title)
                    .body(&format!("{}\n{}", pr.body, pr.subtitle))
                    .action("default", "Ouvrir") // clic sur le corps
                    .action("approve", "Approve")
                    .action("mute", "Mute")
                    .timeout(Timeout::Never)
                    .show()
                    .expect("cannot show notification");
                println!("[greener-spike] posted {}", pr.id);
                (pr.id, h)
            })
            .collect();

        // wait_for_action bloque : un thread par notif.
        let threads: Vec<_> = handles
            .into_iter()
            .map(|(id, h)| {
                std::thread::spawn(move || {
                    h.wait_for_action(|a| {
                        let action = match a {
                            "approve" => Action::Approve,
                            "mute" => Action::Mute,
                            "default" => Action::Open,
                            _ => Action::Dismissed, // "__closed"
                        };
                        log(id, action);
                    })
                })
            })
            .collect();
        for t in threads {
            let _ = t.join();
        }
    }
}
