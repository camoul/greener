//! macOS : transforme la fenêtre du popover en NSPanel « non activant ».
//!
//! Une fenêtre normale doit activer l'app pour prendre le clavier, et activer
//! l'app fait basculer macOS vers l'espace du bureau : par-dessus une app en
//! plein écran, le popover n'apparaissait donc pas. Un NSPanel non activant
//! prend le clavier sans activer l'app, comme Raycast ou Alfred.

use objc2::runtime::{AnyObject, NSObject};
use objc2::{ClassType, MainThreadOnly, define_class};
use objc2_app_kit::{
    NSPanel, NSPopUpMenuWindowLevel, NSResponder, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use tauri::WebviewWindow;

define_class!(
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GreenerPanel"]
    struct GreenerPanel;

    impl GreenerPanel {
        // Sans barre de titre, une fenêtre refuse le clavier par défaut.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

fn panel(w: &WebviewWindow) -> Option<&NSPanel> {
    let ptr = w.ns_window().ok()?;
    // SAFETY : après `convert`, l'objet est une instance de GreenerPanel (sous-classe de NSPanel).
    Some(unsafe { &*ptr.cast::<NSPanel>() })
}

/// À appeler une fois, sur le thread principal, avant le premier affichage.
pub fn convert(w: &WebviewWindow) {
    let Ok(ptr) = w.ns_window() else { return };
    // SAFETY : même technique que tauri-nspanel ; GreenerPanel n'ajoute aucune variable
    // d'instance, seul le comportement change. Appelé sur le thread principal.
    unsafe {
        objc2::ffi::object_setClass(ptr.cast::<AnyObject>(), GreenerPanel::class());
    }
    let Some(p) = panel(w) else { return };
    p.setStyleMask(p.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    p.setFloatingPanel(true);
    p.setHidesOnDeactivate(false);
    p.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    p.setLevel(NSPopUpMenuWindowLevel);
}

/// Affiche le panneau et lui donne le clavier, sans activer l'app.
/// Doit être appelé sur le thread principal.
pub fn show(w: &WebviewWindow) {
    if let Some(p) = panel(w) {
        p.orderFrontRegardless();
        p.makeKeyWindow();
    }
}
