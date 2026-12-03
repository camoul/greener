//! macOS : UNUserNotificationCenter (validé par spikes/notif).
//! Ne fonctionne que depuis un bundle .app signé (ad-hoc suffit).

use super::{Action, Permission, handle_action, set_permission};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSSet, NSString};
use objc2_user_notifications::*;

const CATEGORY_PR: &str = "PR_REVIEW";

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "GreenerNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            handler: &block2::DynBlock<dyn Fn()>,
        ) {
            let id = response.notification().request().identifier().to_string();
            let raw = response.actionIdentifier();
            let action = unsafe {
                if &*raw == UNNotificationDefaultActionIdentifier {
                    Action::Open
                } else if &*raw == UNNotificationDismissActionIdentifier {
                    Action::Dismissed
                } else if raw.to_string() == "approve" {
                    Action::Approve
                } else if raw.to_string() == "mute" {
                    Action::Mute
                } else {
                    Action::Dismissed
                }
            };
            handle_action(&id, action);
            handler.call(());
        }
    }
);

fn in_bundle() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

pub fn init() {
    if !in_bundle() {
        // `tauri dev` lance un binaire nu : UNUserNotificationCenter lèverait une exception.
        eprintln!("[greener] hors bundle .app : notifications désactivées (utilise `npm run build`)");
        set_permission(Permission::Unavailable);
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();

    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::class(), new] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // Le centre ne garde qu'une référence faible : le délégué vit aussi longtemps que l'app.
    std::mem::forget(delegate);

    let approve = UNNotificationAction::actionWithIdentifier_title_options(
        &NSString::from_str("approve"),
        &NSString::from_str("Approve"),
        UNNotificationActionOptions::empty(),
    );
    let mute = UNNotificationAction::actionWithIdentifier_title_options(
        &NSString::from_str("mute"),
        &NSString::from_str("Mute"),
        UNNotificationActionOptions::empty(),
    );
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(CATEGORY_PR),
        &NSArray::from_retained_slice(&[approve, mute]),
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));

    let auth = RcBlock::new(|granted: Bool, err: *mut NSError| {
        if let Some(err) = unsafe { err.as_ref() } {
            eprintln!("[greener] autorisation des notifications : {}", err.localizedDescription());
        }
        set_permission(if granted.as_bool() { Permission::Granted } else { Permission::Denied });
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &auth,
    );
}

pub fn post(id: &str, title: &str, subtitle: &str, body: &str, with_actions: bool) {
    if !in_bundle() {
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setSubtitle(&NSString::from_str(subtitle));
    content.setBody(&NSString::from_str(body));
    content.setThreadIdentifier(&NSString::from_str("greener-prs"));
    if with_actions {
        content.setCategoryIdentifier(&NSString::from_str(CATEGORY_PR));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(id),
        &content,
        None,
    );
    let id = id.to_string();
    let done = RcBlock::new(move |err: *mut NSError| {
        if let Some(err) = unsafe { err.as_ref() } {
            eprintln!("[greener] notification {id} : {}", err.localizedDescription());
            // Refus a posteriori (désactivé dans les Réglages)
            if err.code() == 1 {
                set_permission(Permission::Denied);
            }
        }
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
}
