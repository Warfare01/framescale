// Glue between the interface, the settings, the hotkeys and the overlay.

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use crate::hotkeys::{HotkeyAction, HotkeyListener};
use crate::lang::{tr, Lang};
use crate::overlay::{Overlay, OverlayStatus};
use crate::settings::{self, preset_display, HotkeySet, PresetChoice, Profile, Settings};
use crate::win::{self, SavedWindowState, WinHandle, WindowRef};

/// How long the chosen game window may stay hidden (a display mode change, a
/// loading screen) before FrameScale looks for another window of the game. A
/// short hide keeps the same target: the overlay hides and waits for it.
const HIDDEN_GRACE: Duration = Duration::from_millis(1500);

/// Time let to the game, after a borderless change, to put its own frame back
/// if it does not accept the new style.
const BORDERLESS_SETTLE: Duration = Duration::from_millis(200);

/// Whether the overlay should leave the chosen window for another window of
/// the same game. A window that goes hidden for a moment stays the target.
/// Only a closed window, or one hidden for longer than `grace` while the game
/// shows another window, is replaced.
pub(crate) fn should_switch_window(
    valid: bool,
    shown: bool,
    hidden_for: Duration,
    grace: Duration,
    other_window: bool,
) -> bool {
    if valid && shown {
        return false;
    }
    if !other_window {
        return false;
    }
    !valid || hidden_for >= grace
}

/// Result of asking the game window to go borderless fullscreen.
enum BorderlessApply {
    /// FrameScale changed the window style.
    Changed,
    /// The window already filled its screen: it was left alone.
    AlreadyFullscreen,
}

pub struct Engine {
    pub settings: Settings,
    pub target: Option<WindowRef>,
    pub profile: Profile,
    pub message: String,
    overlay: Option<Overlay>,
    saved_window: Option<(WinHandle, SavedWindowState)>,
    hotkeys: Option<HotkeyListener>,
    hotkey_rx: Option<Receiver<HotkeyAction>>,
    bound_hotkeys: Option<HotkeySet>,
    /// True when the chosen game has not been started by auto-start yet.
    auto_start_armed: bool,
    /// Note from the last start (for example a refused borderless mode), kept
    /// to show it with a later capture error.
    start_note: Option<String>,
    /// When the chosen window was first seen hidden, if it is still hidden.
    hidden_since: Option<Instant>,
}

impl Engine {
    pub fn new() -> Self {
        let settings = settings::load();
        let message = tr(
            settings.language,
            "Choisis la fenetre du jeu, puis clique sur Demarrer.",
            "Choose the game window, then click Start.",
            "Elige la ventana del juego y pulsa Iniciar.",
            "Waehle das Spielfenster und klicke auf Start.",
        )
        .to_string();
        Self {
            settings,
            target: None,
            profile: Profile::default(),
            message,
            overlay: None,
            saved_window: None,
            hotkeys: None,
            hotkey_rx: None,
            bound_hotkeys: None,
            auto_start_armed: true,
            start_note: None,
            hidden_since: None,
        }
    }

    fn lang(&self) -> Lang {
        self.settings.language
    }

    pub fn select(&mut self, window: WindowRef) {
        self.stop();
        let mut profile = match self.settings.find(&window.exe).cloned() {
            Some(profile) => profile,
            None => {
                let mut profile = Profile {
                    exe: window.exe.clone(),
                    ..Profile::default()
                };
                // A game without a saved profile starts on the preset used
                // last time, so a named setting is not lost after a restart.
                if let Some(name) = self.settings.last_preset.clone() {
                    if let Some(choice) = self.settings.find_preset(&name) {
                        self.settings.apply_preset(&choice, &mut profile);
                    }
                }
                profile
            }
        };
        profile.exe = window.exe.clone();
        self.profile = profile;
        self.message = format!(
            "{}{} ({})",
            tr(
                self.lang(),
                "Fenetre choisie : ",
                "Window chosen: ",
                "Ventana elegida: ",
                "Fenster gewaehlt: ",
            ),
            window.title,
            window.exe
        );
        self.settings.last_exe = Some(window.exe.clone());
        if let Err(err) = settings::save(&self.settings) {
            settings::log(&format!("derniere fenetre non enregistree : {err:#}"));
        }
        self.target = Some(window);
        self.auto_start_armed = true;
        self.hidden_since = None;
        self.rebind_hotkeys();
    }

    pub fn is_running(&self) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.is_running())
    }

    pub fn status(&self) -> Option<OverlayStatus> {
        self.overlay.as_ref().map(|o| o.status())
    }

    /// Give the game window back its own style, if FrameScale changed it.
    fn restore_saved(&mut self) {
        if let Some((handle, saved)) = self.saved_window.take() {
            if handle.is_valid() {
                let _ = win::restore_window(handle, saved);
            }
        }
    }

    /// Put the game window in borderless fullscreen. A window that already
    /// fills its screen is left alone. A game that puts its own frame back
    /// during the check is treated as a refusal and its window is restored,
    /// so FrameScale does not fight it on every start.
    fn apply_borderless(&mut self, handle: WinHandle) -> Result<BorderlessApply, String> {
        // Start from the game's own window state, even if FrameScale put it in
        // a window before.
        self.restore_saved();
        if win::fills_monitor(handle) {
            // Borderless fullscreen or fullscreen already fills the screen
            // (Windowed Fullscreen in Fortnite). Touching its style is useless,
            // and some games answer by switching display mode again and again.
            settings::log("fenetre du jeu deja en plein ecran : style inchange");
            return Ok(BorderlessApply::AlreadyFullscreen);
        }
        // The game window stays in the normal z-order: the overlay is the one
        // kept on top, so the game cannot cover it by taking focus.
        match win::enable_borderless(handle, false) {
            Ok(saved) => {
                self.saved_window = Some((handle, saved));
                std::thread::sleep(BORDERLESS_SETTLE);
                if !win::fills_monitor(handle) {
                    self.restore_saved();
                    settings::log(
                        "fenetre : le jeu a remis son cadre, plein ecran sans bordure abandonne",
                    );
                    return Err(
                        "le jeu a remis sa propre fenetre : choisis Plein ecran fenetre dans ses options"
                            .to_string(),
                    );
                }
                Ok(BorderlessApply::Changed)
            }
            Err(err) => Err(err.to_string()),
        }
    }

    pub fn start(&mut self) {
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                self.message = tr(
                    self.lang(),
                    "Aucune fenetre choisie.",
                    "No window chosen.",
                    "Ninguna ventana elegida.",
                    "Kein Fenster gewaehlt.",
                )
                .to_string();
                return;
            }
        };
        if self.overlay.is_some() {
            return;
        }
        self.hidden_since = None;

        let mut borderless_note: Option<String> = None;
        if self.profile.borderless {
            if let Err(note) = self.apply_borderless(target.handle) {
                // Some games keep their own window mode. Scaling the window as
                // it is still works, so go on with a warning.
                borderless_note = Some(note);
                self.profile.borderless = false;
            }
        }

        self.start_note = borderless_note.clone();
        match Overlay::start(target.handle, self.profile.clone()) {
            Ok(overlay) => {
                self.overlay = Some(overlay);
                self.auto_start_armed = false;
                let note = borderless_note
                    .map(|note| format!(" {note}."))
                    .unwrap_or_default();
                self.message = format!(
                    "{}{} — {}.{note}",
                    tr(
                        self.lang(),
                        "Capture de ",
                        "Capturing ",
                        "Capturando ",
                        "Aufnahme von ",
                    ),
                    target.exe,
                    self.profile.mode.label_in(self.lang())
                );
            }
            Err(err) => {
                self.message = format!(
                    "{}{err}",
                    tr(
                        self.lang(),
                        "Demarrage impossible : ",
                        "Start not possible: ",
                        "Inicio imposible: ",
                        "Start nicht moeglich: ",
                    )
                );
                self.restore_saved();
            }
        }
    }

    pub fn stop(&mut self) {
        self.start_note = None;
        self.hidden_since = None;
        if let Some(mut overlay) = self.overlay.take() {
            overlay.stop();
        }
        self.restore_saved();
    }

    pub fn toggle_scaling(&mut self) {
        if self.overlay.is_some() {
            self.stop();
            self.message = tr(
                self.lang(),
                "Mise a l'echelle arretee.",
                "Scaling stopped.",
                "Escalado detenido.",
                "Skalierung gestoppt.",
            )
            .to_string();
        } else {
            self.start();
        }
    }

    pub fn toggle_borderless(&mut self) {
        if let Some((handle, saved)) = self.saved_window.take() {
            if handle.is_valid() {
                match win::restore_window(handle, saved) {
                    Ok(()) => {
                        self.message = tr(
                            self.lang(),
                            "Fenetre du jeu remise en mode fenetre.",
                            "Game window back to windowed mode.",
                            "Ventana del juego de vuelta en modo ventana.",
                            "Spielfenster wieder im Fenstermodus.",
                        )
                        .to_string()
                    }
                    Err(err) => {
                        self.message = format!(
                            "{}{err}",
                            tr(
                                self.lang(),
                                "Retour en mode fenetre impossible : ",
                                "Back to windowed mode not possible: ",
                                "Vuelta al modo ventana imposible: ",
                                "Zurueck in den Fenstermodus nicht moeglich: ",
                            )
                        )
                    }
                }
            }
            self.profile.borderless = false;
            return;
        }
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                self.message = tr(
                    self.lang(),
                    "Aucune fenetre choisie.",
                    "No window chosen.",
                    "Ninguna ventana elegida.",
                    "Kein Fenster gewaehlt.",
                )
                .to_string();
                return;
            }
        };
        match self.apply_borderless(target.handle) {
            Ok(BorderlessApply::Changed) => {
                self.profile.borderless = true;
                self.message = tr(
                    self.lang(),
                    "Fenetre du jeu en plein ecran sans bordure.",
                    "Game window in borderless fullscreen.",
                    "Ventana del juego en pantalla completa sin bordes.",
                    "Spielfenster im randlosen Vollbild.",
                )
                .to_string();
            }
            Ok(BorderlessApply::AlreadyFullscreen) => {
                self.message = tr(
                    self.lang(),
                    "La fenetre du jeu est deja en plein ecran.",
                    "The game window is already fullscreen.",
                    "La ventana del juego ya esta a pantalla completa.",
                    "Das Spielfenster ist bereits im Vollbild.",
                )
                .to_string();
            }
            Err(err) => {
                self.message = format!(
                    "{}{err}",
                    tr(
                        self.lang(),
                        "Plein ecran sans bordure impossible : ",
                        "Borderless fullscreen not possible: ",
                        "Pantalla completa sin bordes imposible: ",
                        "Randloser Vollbild nicht moeglich: ",
                    )
                )
            }
        }
    }

    /// Put the game window in a normal window, or put it back as it was.
    /// Some games lock their display mode in fullscreen: this gives them a
    /// window that FrameScale can capture and upscale.
    pub fn toggle_windowed(&mut self) {
        let mut make_window = true;
        if let Some((handle, saved)) = self.saved_window.take() {
            // The window was changed by FrameScale. Put it back first, so a
            // new change always starts from the game's own window state.
            if handle.is_valid() {
                if let Err(err) = win::restore_window(handle, saved) {
                    self.saved_window = Some((handle, saved));
                    self.message = format!(
                        "{}{err}",
                        tr(
                            self.lang(),
                            "Retour en arriere impossible : ",
                            "Put back not possible: ",
                            "Restauracion imposible: ",
                            "Zuruecksetzen nicht moeglich: ",
                        )
                    );
                    return;
                }
            }
            if !self.profile.borderless {
                // It was already a window made by FrameScale: this click puts
                // it back the way it was.
                make_window = false;
                self.message = tr(
                    self.lang(),
                    "Fenetre du jeu remise comme avant.",
                    "Game window put back as it was.",
                    "Ventana del juego restaurada como antes.",
                    "Spielfenster wieder wie vorher.",
                )
                .to_string();
            }
            self.profile.borderless = false;
        }
        if !make_window {
            return;
        }
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                self.message = tr(
                    self.lang(),
                    "Aucune fenetre choisie.",
                    "No window chosen.",
                    "Ninguna ventana elegida.",
                    "Kein Fenster gewaehlt.",
                )
                .to_string();
                return;
            }
        };
        match win::make_windowed(target.handle) {
            Ok(saved) => {
                self.saved_window = Some((target.handle, saved));
                self.profile.borderless = false;
                self.message = tr(
                    self.lang(),
                    "Fenetre du jeu mise en mode fenetre. Choisis un prereglage puis Demarrer.",
                    "Game window put in windowed mode. Choose a preset then Start.",
                    "Ventana del juego en modo ventana. Elige un ajuste y pulsa Iniciar.",
                    "Spielfenster in den Fenstermodus gesetzt. Waehle eine Voreinstellung und starte.",
                )
                .to_string();
            }
            Err(err) => {
                self.message = format!(
                    "{}{err}",
                    tr(
                        self.lang(),
                        "Mode fenetre impossible : ",
                        "Windowed mode not possible: ",
                        "Modo ventana imposible: ",
                        "Fenstermodus nicht moeglich: ",
                    )
                )
            }
        }
    }

    /// Put the current window back on the default settings, without saving yet.
    pub fn reset_profile(&mut self) {
        let exe = self.profile.exe.clone();
        self.profile = Profile {
            exe,
            ..Profile::default()
        };
        self.message = tr(
            self.lang(),
            "Reglages remis par defaut. Clique sur Enregistrer le profil pour les garder.",
            "Settings back to default. Click Save profile to keep them.",
            "Ajustes restablecidos. Pulsa Guardar perfil para conservarlos.",
            "Einstellungen zurueckgesetzt. Klicke auf Profil speichern, um sie zu behalten.",
        )
        .to_string();
    }

    pub fn save_profile(&mut self) {
        let exe = match &self.target {
            Some(target) => target.exe.clone(),
            None => {
                self.message = tr(
                    self.lang(),
                    "Aucune fenetre choisie : pas de profil a enregistrer.",
                    "No window chosen: no profile to save.",
                    "Ninguna ventana elegida: no hay perfil que guardar.",
                    "Kein Fenster gewaehlt: kein Profil zu speichern.",
                )
                .to_string();
                return;
            }
        };
        let mut profile = self.profile.clone();
        profile.exe = exe.clone();
        self.settings.upsert(profile.clone());
        self.profile = profile;
        match settings::save(&self.settings) {
            Ok(()) => {
                self.message = format!(
                    "{}{exe}.",
                    tr(
                        self.lang(),
                        "Profil enregistre pour ",
                        "Profile saved for ",
                        "Perfil guardado para ",
                        "Profil gespeichert fuer ",
                    )
                )
            }
            Err(err) => {
                self.message = format!(
                    "{}{err:#}",
                    tr(
                        self.lang(),
                        "Enregistrement impossible : ",
                        "Save not possible: ",
                        "Guardado imposible: ",
                        "Speichern nicht moeglich: ",
                    )
                )
            }
        }
    }

    pub fn delete_profile(&mut self) {
        let exe = match &self.target {
            Some(target) => target.exe.clone(),
            None => {
                self.message = tr(
                    self.lang(),
                    "Aucune fenetre choisie.",
                    "No window chosen.",
                    "Ninguna ventana elegida.",
                    "Kein Fenster gewaehlt.",
                )
                .to_string();
                return;
            }
        };
        if self.settings.find(&exe).is_none() {
            self.message = format!(
                "{}{exe}.",
                tr(
                    self.lang(),
                    "Aucun profil enregistre pour ",
                    "No saved profile for ",
                    "Ningun perfil guardado para ",
                    "Kein gespeichertes Profil fuer ",
                )
            );
            return;
        }
        self.settings.remove(&exe);
        match settings::save(&self.settings) {
            Ok(()) => {
                self.message = format!(
                    "{}{exe}.",
                    tr(
                        self.lang(),
                        "Profil supprime : ",
                        "Profile deleted: ",
                        "Perfil eliminado: ",
                        "Profil geloescht: ",
                    )
                )
            }
            Err(err) => {
                self.message = format!(
                    "{}{err:#}",
                    tr(
                        self.lang(),
                        "Suppression impossible : ",
                        "Delete not possible: ",
                        "Supresion imposible: ",
                        "Loeschen nicht moeglich: ",
                    )
                )
            }
        }
    }

    /// Push the edited profile to the running overlay and refresh the hotkeys.
    pub fn sync(&mut self) {
        if let Some(overlay) = &self.overlay {
            overlay.set_profile(self.profile.clone());
            if let Some(window) = overlay.window() {
                win::set_topmost(window, self.profile.topmost);
            }
        }
        self.rebind_hotkeys();
    }

    pub fn poll(&mut self) {
        // The overlay stops by itself when the game closes or hides its window.
        // Take the news here, so the picture and the panel leave for good.
        if self.overlay.is_some() && !self.is_running() {
            let error = self.status().and_then(|status| status.error);
            let note = self.start_note.take();
            self.stop();
            // The chosen window closed (a splash screen, a restart, a change
            // of display mode). If the game already shows another window, take
            // it and start again at once; start() then tells how it went.
            let handled = error.is_some() && self.retry_with_new_window();
            if !handled {
                let note = note
                    .map(|note| format!(" {note}."))
                    .unwrap_or_default();
                self.message = match error {
                    Some(err) => format!(
                        "{}{err}.{note}",
                        tr(
                            self.lang(),
                            "Mise a l'echelle arretee : ",
                            "Scaling stopped: ",
                            "Escalado detenido: ",
                            "Skalierung gestoppt: ",
                        )
                    ),
                    None => tr(
                        self.lang(),
                        "Mise a l'echelle arretee.",
                        "Scaling stopped.",
                        "Escalado detenido.",
                        "Skalierung gestoppt.",
                    )
                    .to_string(),
                };
            }
        } else if self.overlay.is_some() {
            // The chosen window can go hidden for a moment (a display mode
            // change, a loading screen). Keep it as the target and let the
            // overlay wait: switching window on every hide restarts the capture
            // and, with borderless on, fights games like Fortnite. Only a closed
            // window, or one hidden for good while the game shows another
            // window, is replaced.
            if let Some(target) = self.target.clone() {
                let valid = target.handle.is_valid();
                let shown = valid && win::is_shown(target.handle.hwnd());
                if shown {
                    self.hidden_since = None;
                } else {
                    let since = *self.hidden_since.get_or_insert_with(Instant::now);
                    let other = win::largest_window_of(&target.exe)
                        .is_some_and(|window| window.handle != target.handle);
                    if should_switch_window(valid, shown, since.elapsed(), HIDDEN_GRACE, other) {
                        settings::log(&format!(
                            "fenetre : {} fermee ou cachee durablement, recherche d'une autre fenetre",
                            target.exe
                        ));
                        self.stop();
                        self.retry_with_new_window();
                    }
                }
            }
        }

        let mut actions = Vec::new();
        if let Some(rx) = &self.hotkey_rx {
            while let Ok(action) = rx.try_recv() {
                actions.push(action);
            }
        }
        for action in actions {
            match action {
                HotkeyAction::ToggleScaling => self.toggle_scaling(),
                HotkeyAction::ToggleBorderless => self.toggle_borderless(),
                HotkeyAction::CycleMode => self.cycle_mode(),
                HotkeyAction::ToggleStats => self.toggle_stats(),
                HotkeyAction::NextPreset => self.cycle_preset(),
            }
        }
    }

    /// Apply one preset of the list on the current profile.
    pub fn apply_preset(&mut self, name: &str) {
        let Some(choice) = self.settings.find_preset(name) else {
            self.message = format!(
                "{}{name}.",
                tr(
                    self.lang(),
                    "Preset introuvable : ",
                    "Preset not found: ",
                    "Ajuste no encontrado: ",
                    "Voreinstellung nicht gefunden: ",
                )
            );
            return;
        };
        self.settings.apply_preset(&choice, &mut self.profile);
        self.settings.last_preset = Some(name.to_string());
        self.remember_preset();
        self.message = format!(
            "{}{}.",
            tr(
                self.lang(),
                "Preset applique : ",
                "Preset applied: ",
                "Ajuste aplicado: ",
                "Voreinstellung angewendet: ",
            ),
            preset_display(name, self.lang())
        );
        self.sync();
    }

    /// Keep the name of the preset in use on disk, to find it again later.
    fn remember_preset(&mut self) {
        if let Err(err) = settings::save(&self.settings) {
            settings::log(&format!("preset courant non enregistre : {err:#}"));
        }
    }

    /// Pass to the next preset: ready-made ones first, then the saved ones.
    pub fn cycle_preset(&mut self) {
        let choices = self.settings.preset_choices();
        if choices.is_empty() {
            return;
        }
        let current = self.profile.preset.clone();
        let position = current.as_ref().and_then(|name| {
            choices
                .iter()
                .position(|choice| self.settings.preset_name(choice).eq_ignore_ascii_case(name))
        });
        let next = match position {
            Some(index) => (index + 1) % choices.len(),
            None => 0,
        };
        let name = self.settings.preset_name(&choices[next]);
        self.settings.apply_preset(&choices[next], &mut self.profile);
        self.settings.last_preset = Some(name.clone());
        self.remember_preset();
        let lang = self.lang();
        let shown = match &choices[next] {
            PresetChoice::Builtin(preset) => preset.label_in(lang).to_string(),
            PresetChoice::Saved(_) => name.clone(),
        };
        self.message = format!(
            "{}{shown}",
            tr(self.lang(), "Preset : ", "Preset: ", "Ajuste: ", "Voreinstellung: ")
        );
        self.sync();
    }

    /// Keep the current picture settings under a name.
    pub fn save_preset(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.message = tr(
                self.lang(),
                "Donne un nom au preset avant de l'enregistrer.",
                "Give the preset a name before saving it.",
                "Da un nombre al ajuste antes de guardarlo.",
                "Gib der Voreinstellung einen Namen, bevor du sie speicherst.",
            )
            .to_string();
            return;
        }
        let mut saved = self.profile.clone();
        saved.exe = String::new();
        saved.preset = None;
        self.settings.upsert_preset(name, &saved);
        self.profile.preset = Some(name.to_string());
        self.settings.last_preset = Some(name.to_string());
        match settings::save(&self.settings) {
            Ok(()) => {
                self.message = format!(
                    "{}{name}.",
                    tr(
                        self.lang(),
                        "Preset enregistre : ",
                        "Preset saved: ",
                        "Ajuste guardado: ",
                        "Voreinstellung gespeichert: ",
                    )
                )
            }
            Err(err) => {
                self.message = format!(
                    "{}{err:#}",
                    tr(
                        self.lang(),
                        "Enregistrement du preset impossible : ",
                        "Preset save not possible: ",
                        "Guardado del ajuste imposible: ",
                        "Speichern der Voreinstellung nicht moeglich: ",
                    )
                )
            }
        }
    }

    pub fn delete_preset(&mut self, name: &str) {
        if self
            .settings
            .presets
            .iter()
            .all(|p| !p.name.eq_ignore_ascii_case(name))
        {
            self.message = format!(
                "{}{name}.",
                tr(
                    self.lang(),
                    "Aucun preset enregistre : ",
                    "No saved preset: ",
                    "Ningun ajuste guardado: ",
                    "Keine gespeicherte Voreinstellung: ",
                )
            );
            return;
        }
        self.settings.remove_preset(name);
        if self
            .profile
            .preset
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(name))
        {
            self.profile.preset = None;
        }
        match settings::save(&self.settings) {
            Ok(()) => {
                self.message = format!(
                    "{}{name}.",
                    tr(
                        self.lang(),
                        "Preset supprime : ",
                        "Preset deleted: ",
                        "Ajuste eliminado: ",
                        "Voreinstellung geloescht: ",
                    )
                )
            }
            Err(err) => {
                self.message = format!(
                    "{}{err:#}",
                    tr(
                        self.lang(),
                        "Suppression impossible : ",
                        "Delete not possible: ",
                        "Supresion imposible: ",
                        "Loeschen nicht moeglich: ",
                    )
                )
            }
        }
    }

    /// Pass to the next upscaling filter, to compare them while a game runs.
    pub fn cycle_mode(&mut self) {
        let all = crate::settings::ScaleMode::ALL;
        let index = all.iter().position(|m| *m == self.profile.mode).unwrap_or(0);
        self.profile.mode = all[(index + 1) % all.len()];
        let lang = self.lang();
        self.message = format!(
            "{}{}",
            tr(lang, "Filtre : ", "Filter: ", "Filtro: ", "Filter: "),
            self.profile.mode.label_in(lang)
        );
    }

    /// Show or hide the counter window over the game.
    pub fn toggle_stats(&mut self) {
        self.profile.show_stats = !self.profile.show_stats;
        let lang = self.lang();
        self.message = if !self.profile.show_stats {
            tr(
                lang,
                "Compteurs caches.",
                "Counters hidden.",
                "Contadores ocultos.",
                "Zaehler ausgeblendet.",
            )
            .to_string()
        } else if self.overlay.is_some() {
            tr(
                lang,
                "Compteurs affiches.",
                "Counters shown.",
                "Contadores mostrados.",
                "Zaehler angezeigt.",
            )
            .to_string()
        } else {
            // The panel belongs to the overlay window: it needs the processing.
            tr(
                lang,
                "Compteurs allumes. Ils apparaitront au demarrage de la mise a l'echelle.",
                "Counters on. They will show when scaling starts.",
                "Contadores encendidos. Apareceran al iniciar el escalado.",
                "Zaehler an. Sie erscheinen, wenn die Skalierung startet.",
            )
            .to_string()
        };
    }

    /// When the chosen window is closed or hidden and the same executable
    /// shows another window (an Unreal splash screen leaving place to the
    /// game, a restart), take the biggest one and start again. True when a new
    /// window was tried: the message then says whether the start worked.
    fn retry_with_new_window(&mut self) -> bool {
        let Some(target) = self.target.clone() else {
            return false;
        };
        if target.handle.is_valid() && win::is_shown(target.handle.hwnd()) {
            return false;
        }
        let Some(next) = win::largest_window_of(&target.exe) else {
            return false;
        };
        if next.handle == target.handle {
            return false;
        }
        self.target = Some(next.clone());
        self.start();
        if self.overlay.is_some() {
            self.message = format!(
                "{}{} ({})",
                tr(
                    self.lang(),
                    "Nouvelle fenetre du jeu : ",
                    "New game window: ",
                    "Nueva ventana del juego: ",
                    "Neues Spielfenster: ",
                ),
                next.title,
                next.exe
            );
        }
        true
    }

    /// Start by itself when the chosen game comes to the front. The start
    /// happens once per visit to the front: after a manual stop, the game
    /// stays stopped until it goes to the back and comes back.
    pub fn poll_auto_start(&mut self) {
        if !self.settings.auto_start {
            self.auto_start_armed = true;
            return;
        }
        if self.overlay.is_some() {
            return;
        }
        let target = match &self.target {
            Some(target) => target,
            None => return,
        };
        if !target.handle.is_valid() {
            return;
        }
        let Some(exe) = win::foreground_exe() else {
            return;
        };
        if !exe.eq_ignore_ascii_case(&target.exe) {
            self.auto_start_armed = true;
            return;
        }
        if self.auto_start_armed {
            self.auto_start_armed = false;
            self.start();
        }
    }

    pub fn rebind_hotkeys(&mut self) {
        let wanted = HotkeySet::of(&self.profile);
        if self.bound_hotkeys.as_ref() == Some(&wanted) {
            return;
        }
        if let Some(mut listener) = self.hotkeys.take() {
            listener.stop();
        }
        let (tx, rx) = channel();
        self.hotkey_rx = Some(rx);
        self.hotkeys = Some(HotkeyListener::start(&self.profile, tx));
        self.bound_hotkeys = Some(wanted);
    }

    /// What the shortcut thread did with each combination, for the interface.
    pub fn hotkey_states(&self) -> Vec<crate::hotkeys::HotkeyState> {
        self.hotkeys.as_ref().map(|h| h.report()).unwrap_or_default()
    }

    pub fn shutdown(&mut self) {
        self.stop();
        if let Some(mut listener) = self.hotkeys.take() {
            listener.stop();
        }
    }
}
