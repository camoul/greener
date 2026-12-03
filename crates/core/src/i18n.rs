//! Langue de l'interface : anglais par défaut, français en option.
//!
//! La langue est un réglage global du processus (`set_lang`), lu par la macro
//! [`tr!`](crate::tr) qui choisit entre deux chaînes au moment de l'appel :
//!
//! ```
//! # use greener_core::tr;
//! let n = 3;
//! let msg = tr!("{n} new PRs", "{n} nouvelles PRs");
//! ```

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Fr,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Fr,
        _ => Lang::En,
    }
}

pub fn is_fr() -> bool {
    lang() == Lang::Fr
}

/// `tr!("english {x}", "français {x}")` : un `String` dans la langue courante.
#[macro_export]
macro_rules! tr {
    ($en:literal, $fr:literal $(,)?) => {
        if $crate::i18n::is_fr() { format!($fr) } else { format!($en) }
    };
    ($en:literal, $fr:literal, $($arg:tt)+) => {
        if $crate::i18n::is_fr() { format!($fr, $($arg)+) } else { format!($en, $($arg)+) }
    };
}

/// Variante sans allocation pour les chaînes fixes.
pub fn pick(en: &'static str, fr: &'static str) -> &'static str {
    if is_fr() { fr } else { en }
}
