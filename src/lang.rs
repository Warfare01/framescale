// Languages of the interface: French, English, Spanish, German.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    Fr,
    En,
    Es,
    De,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::Fr, Lang::En, Lang::Es, Lang::De];

    /// Name of the language, written in that language.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Fr => "Francais",
            Lang::En => "English",
            Lang::Es => "Espanol",
            Lang::De => "Deutsch",
        }
    }
}

// The language in use. The tray icon and the warning boxes live outside the
// window loop and read it here.
static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_current(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::SeqCst);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::SeqCst) {
        1 => Lang::En,
        2 => Lang::Es,
        3 => Lang::De,
        _ => Lang::Fr,
    }
}

/// The text of the chosen language among the four given ones.
pub fn tr(lang: Lang, fr: &'static str, en: &'static str, es: &'static str, de: &'static str) -> &'static str {
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
        Lang::Es => es,
        Lang::De => de,
    }
}
