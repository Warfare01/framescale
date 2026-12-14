// Glue between the interface, the settings, the hotkeys and the overlay.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;


use crate::hotkeys::{HotkeyAction, HotkeyListener};
use crate::overlay::{Overlay, OverlayStatus};
use crate::settings::{self, HotkeySet, Profile, Settings};
use crate::win::{self, SavedWindowState, WinHandle, WindowRef};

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
}

impl Engine {
    pub fn new() -> Self {
        Self {
            settings: settings::load(),
            target: None,
            profile: Profile::default(),
            message: "Choisis la fenetre du jeu, puis clique sur Demarrer.".to_string(),
            overlay: None,
            saved_window: None,
            hotkeys: None,
            hotkey_rx: None,
            bound_hotkeys: None,
        }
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
        self.message = format!("Fenetre choisie : {} ({})", window.title, window.exe);
        self.settings.last_exe = Some(window.exe.clone());
        if let Err(err) = settings::save(&self.settings) {
            settings::log(&format!("derniere fenetre non enregistree : {err:#}"));
        }
        self.target = Some(window);
        self.rebind_hotkeys();
    }

    pub fn is_running(&self) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.is_running())
    }

    pub fn status(&self) -> Option<OverlayStatus> {
        self.overlay.as_ref().map(|o| o.status())
    }

    pub fn start(&mut self) {
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                self.message = "Aucune fenetre choisie.".to_string();
                return;
            }
        };
        if self.overlay.is_some() {
            return;
        }

        if self.profile.borderless {
            match win::enable_borderless(target.handle, self.profile.topmost) {
                Ok(saved) => {
                    self.saved_window = Some((target.handle, saved));
                    std::thread::sleep(Duration::from_millis(150));
                }
                Err(err) => {
                    self.message = format!("Plein ecran sans bordure impossible : {err}");
                    return;
                }
            }
        }

        match Overlay::start(target.handle, self.profile.clone()) {
            Ok(overlay) => {
                self.overlay = Some(overlay);
                self.message = format!(
                    "Capture de {} — {}",
                    target.exe,
                    self.profile.mode.label()
                );
            }
            Err(err) => {
                self.message = format!("Demarrage impossible : {err}");
                if let Some((handle, saved)) = self.saved_window.take() {
                    let _ = win::restore_window(handle, saved, self.profile.topmost);
                }
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut overlay) = self.overlay.take() {
            overlay.stop();
        }
        if let Some((handle, saved)) = self.saved_window.take() {
            if handle.is_valid() {
                let _ = win::restore_window(handle, saved, self.profile.topmost);
            }
        }
    }

    pub fn toggle_scaling(&mut self) {
        if self.overlay.is_some() {
            self.stop();
            self.message = "Mise a l'echelle arretee.".to_string();
        } else {
            self.start();
        }
    }

    pub fn toggle_borderless(&mut self) {
        if let Some((handle, saved)) = self.saved_window.take() {
            if handle.is_valid() {
                match win::restore_window(handle, saved, self.profile.topmost) {
                    Ok(()) => self.message = "Fenetre du jeu remise en mode fenetre.".to_string(),
                    Err(err) => self.message = format!("Retour en mode fenetre impossible : {err}"),
                }
            }
            self.profile.borderless = false;
            return;
        }
        let target = match &self.target {
            Some(target) => target.clone(),
            None => {
                self.message = "Aucune fenetre choisie.".to_string();
                return;
            }
        };
        match win::enable_borderless(target.handle, self.profile.topmost) {
            Ok(saved) => {
                self.saved_window = Some((target.handle, saved));
                self.profile.borderless = true;
                self.message = "Fenetre du jeu en plein ecran sans bordure.".to_string();
            }
            Err(err) => self.message = format!("Plein ecran sans bordure impossible : {err}"),
        }
    }

    /// Put the current window back on the default settings, without saving yet.
    pub fn reset_profile(&mut self) {
        let exe = self.profile.exe.clone();
        self.profile = Profile {
            exe,
            ..Profile::default()
        };
        self.message =
            "Reglages remis par defaut. Clique sur Enregistrer le profil pour les garder."
                .to_string();
    }

    pub fn save_profile(&mut self) {
        let exe = match &self.target {
            Some(target) => target.exe.clone(),
            None => {
                self.message = "Aucune fenetre choisie : pas de profil a enregistrer.".to_string();
                return;
            }
        };
        let mut profile = self.profile.clone();
        profile.exe = exe.clone();
        self.settings.upsert(profile.clone());
        self.profile = profile;
        match settings::save(&self.settings) {
            Ok(()) => self.message = format!("Profil enregistre pour {exe}."),
            Err(err) => self.message = format!("Enregistrement impossible : {err:#}"),
        }
    }

    pub fn delete_profile(&mut self) {
        let exe = match &self.target {
            Some(target) => target.exe.clone(),
            None => {
                self.message = "Aucune fenetre choisie.".to_string();
                return;
            }
        };
        if self.settings.find(&exe).is_none() {
            self.message = format!("Aucun profil enregistre pour {exe}.");
            return;
        }
        self.settings.remove(&exe);
        match settings::save(&self.settings) {
            Ok(()) => self.message = format!("Profil {exe} supprime."),
            Err(err) => self.message = format!("Suppression impossible : {err:#}"),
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
            self.stop();
            self.message = match error {
                Some(err) => format!("Mise a l'echelle arretee : {err}"),
                None => "Mise a l'echelle arretee.".to_string(),
            };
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
            self.message = format!("Preset {name} introuvable.");
            return;
        };
        self.settings.apply_preset(&choice, &mut self.profile);
        self.settings.last_preset = Some(name.to_string());
        self.remember_preset();
        self.message = format!("Preset applique : {name}.");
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
        self.message = format!("Preset : {name}");
        self.sync();
    }

    /// Keep the current picture settings under a name.
    pub fn save_preset(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.message = "Donne un nom au preset avant de l'enregistrer.".to_string();
            return;
        }
        let mut saved = self.profile.clone();
        saved.exe = String::new();
        saved.preset = None;
        self.settings.upsert_preset(name, &saved);
        self.profile.preset = Some(name.to_string());
        self.settings.last_preset = Some(name.to_string());
        match settings::save(&self.settings) {
            Ok(()) => self.message = format!("Preset {name} enregistre."),
            Err(err) => self.message = format!("Enregistrement du preset impossible : {err:#}"),
        }
    }

    pub fn delete_preset(&mut self, name: &str) {
        if self
            .settings
            .presets
            .iter()
            .all(|p| !p.name.eq_ignore_ascii_case(name))
        {
            self.message = format!("Aucun preset {name} enregistre.");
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
            Ok(()) => self.message = format!("Preset {name} supprime."),
            Err(err) => self.message = format!("Suppression impossible : {err:#}"),
        }
    }

    /// Pass to the next upscaling filter, to compare them while a game runs.
    pub fn cycle_mode(&mut self) {
        let all = crate::settings::ScaleMode::ALL;
        let index = all.iter().position(|m| *m == self.profile.mode).unwrap_or(0);
        self.profile.mode = all[(index + 1) % all.len()];
        self.message = format!("Filtre : {}", self.profile.mode.label());
    }

    /// Show or hide the counter window over the game.
    pub fn toggle_stats(&mut self) {
        self.profile.show_stats = !self.profile.show_stats;
        self.message = if !self.profile.show_stats {
            "Compteurs caches.".to_string()
        } else if self.overlay.is_some() {
            "Compteurs affiches.".to_string()
        } else {
            // The panel belongs to the overlay window: it needs the processing.
            "Compteurs allumes. Ils apparaitront au demarrage de la mise a l'echelle."
                .to_string()
        };
    }

    /// Start by itself when the chosen game comes to the front.
    pub fn poll_auto_start(&mut self) {
        if !self.settings.auto_start || self.overlay.is_some() {
            return;
        }
        let target = match &self.target {
            Some(target) => target,
            None => return,
        };
        if !target.handle.is_valid() {
            return;
        }
        if let Some(exe) = win::foreground_exe() {
            if exe.eq_ignore_ascii_case(&target.exe) {
                self.start();
            }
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
