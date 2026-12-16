// Settings window (egui).

use std::time::Duration;

use eframe::egui;

use crate::d3d;
use crate::engine::Engine;
use crate::settings::{self, Hotkey, ScaleMode};
use crate::win::{self, WindowRef};

// Colours of the program, taken from the logo: night blue, cyan, mint green.
const BACKDROP: egui::Color32 = egui::Color32::from_rgb(0x0E, 0x12, 0x18);
const CARD: egui::Color32 = egui::Color32::from_rgb(0x17, 0x1C, 0x24);
const CARD_EDGE: egui::Color32 = egui::Color32::from_rgb(0x25, 0x2C, 0x37);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xE8, 0xED, 0xF3);
const CYAN: egui::Color32 = egui::Color32::from_rgb(0x22, 0xD3, 0xEE);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x6E, 0xE7, 0xB7);
const ALERT: egui::Color32 = egui::Color32::from_rgb(0xE0, 0x6A, 0x5A);

/// Dark theme with rounded cards, close to the logo.
fn apply_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BACKDROP;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = egui::Color32::from_rgb(0x0A, 0x0D, 0x11);
    visuals.faint_bg_color = egui::Color32::from_rgb(0x12, 0x17, 0x1E);
    visuals.override_text_color = Some(TEXT);
    visuals.hyperlink_color = CYAN;
    visuals.selection.bg_fill = egui::Color32::from_rgb(0x1C, 0x5C, 0x68);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, CYAN);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, CARD_EDGE);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(0x22, 0x29, 0x34);
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(0x22, 0x29, 0x34);
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, CARD_EDGE);
    visuals.widgets.inactive.rounding = egui::Rounding::same(7.0_f32);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(0x2C, 0x35, 0x43);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, CYAN);
    visuals.widgets.hovered.rounding = egui::Rounding::same(7.0_f32);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(0x1C, 0x5C, 0x68);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, CYAN);
    visuals.widgets.active.rounding = egui::Rounding::same(7.0_f32);
    visuals.widgets.open.rounding = egui::Rounding::same(7.0_f32);
    visuals.window_rounding = egui::Rounding::same(10.0_f32);
    visuals.menu_rounding = egui::Rounding::same(8.0_f32);
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(9.0, 5.0);
    style.spacing.interact_size.y = 22.0;
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(19.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(14.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(12.0),
    );
    ctx.set_style(style);
}

/// One section of the window, on its own rounded card.
fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0_f32, CARD_EDGE))
        .rounding(egui::Rounding::same(10.0_f32))
        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
        .show(ui, add);
}

/// Title of a section, in mint green, with a thin rule under it.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(17.0).strong().color(GREEN));
    ui.add_space(2.0);
}

pub struct FrameScaleApp {
    engine: Engine,
    windows: Vec<WindowRef>,
    monitors: Vec<win::MonitorRef>,
    selected: Option<usize>,
    hotkey_choices: Vec<(u32, String)>,
    start_with_windows: bool,
    adapters: Vec<d3d::AdapterInfo>,
    adlx: Option<crate::adlx::Monitor>,
    /// Name typed for a new preset.
    preset_name: String,
    /// Icon next to the clock. None when Windows refused it.
    tray: Option<win::TrayIcon>,
}

impl FrameScaleApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_style(&cc.egui_ctx);
        let tray = match win::TrayIcon::create() {
            Ok(tray) => Some(tray),
            Err(err) => {
                settings::log(&format!("tray : {err:#}"));
                None
            }
        };
        let mut app = Self {
            engine: Engine::new(),
            windows: Vec::new(),
            monitors: Vec::new(),
            selected: None,
            hotkey_choices: win::hotkey_choices(),
            start_with_windows: win::start_with_windows(),
            adapters: d3d::list_adapters(),
            adlx: crate::adlx::Monitor::start(),
            preset_name: String::new(),
            tray,
        };
        app.refresh_windows();
        app.restore_last_target();
        app.engine.rebind_hotkeys();
        app
    }

    /// Select the game that was chosen last time, if its window is open.
    fn restore_last_target(&mut self) {
        if let Some(exe) = self.engine.settings.last_exe.clone() {
            if let Some(index) = self
                .windows
                .iter()
                .position(|w| w.exe.eq_ignore_ascii_case(&exe))
            {
                self.select_index(index);
            }
        }
    }

    fn refresh_windows(&mut self) {
        self.windows = win::list_windows();
        self.monitors = win::list_monitors();
    }

    fn select_index(&mut self, index: usize) {
        if let Some(window) = self.windows.get(index).cloned() {
            self.selected = Some(index);
            self.engine.select(window);
        }
    }

    fn window_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "Fenetre cible");
        ui.label("Mets le jeu en mode fenetre, puis choisis sa fenetre ici.");
        ui.add_space(4.0);

        let current = self
            .selected
            .and_then(|i| self.windows.get(i))
            .map(|w| w.label())
            .unwrap_or_else(|| "(aucune fenetre choisie)".to_string());

        let mut chosen: Option<usize> = None;
        let mut refresh = false;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("target-window")
                .selected_text(current)
                .width(430.0)
                .show_ui(ui, |ui| {
                    for (index, window) in self.windows.iter().enumerate() {
                        if ui
                            .selectable_label(self.selected == Some(index), window.label())
                            .clicked()
                        {
                            chosen = Some(index);
                        }
                    }
                });
            if ui.button("Rafraichir").clicked() {
                refresh = true;
            }
            if ui.button("Fenetre au premier plan").clicked() {
                if let Some(handle) = win::foreground_window() {
                    if let Some(index) = self
                        .windows
                        .iter()
                        .position(|window| window.handle == handle)
                    {
                        chosen = Some(index);
                    } else {
                        self.refresh_windows();
                        if let Some(index) = self
                            .windows
                            .iter()
                            .position(|window| window.handle == handle)
                        {
                            chosen = Some(index);
                        }
                    }
                }
            }
        });

        if refresh {
            self.refresh_windows();
        }
        if let Some(index) = chosen {
            self.select_index(index);
        }
    }

    /// Choose a preset, or keep the current settings as a new one.
    fn preset_ui(&mut self, ui: &mut egui::Ui) {
        ui.label("Prereglage").on_hover_text(
            "Un reglage pret a l'emploi. Le jeu, les raccourcis, l'ecran et la carte ne changent pas.",
        );

        let choices = self.engine.settings.preset_choices();
        let labels: Vec<String> = choices
            .iter()
            .map(|choice| self.engine.settings.preset_name(choice))
            .collect();
        let current = self
            .engine
            .profile
            .preset
            .clone()
            .unwrap_or_else(|| "Personnalise".to_string());

        let mut chosen: Option<String> = None;
        egui::ComboBox::from_id_salt("preset")
            .selected_text(current.clone())
            .width(240.0)
            .show_ui(ui, |ui| {
                for label in &labels {
                    if ui
                        .selectable_label(current.as_str() == label.as_str(), label)
                        .clicked()
                    {
                        chosen = Some(label.clone());
                    }
                }
            });
        if let Some(name) = chosen {
            self.engine.apply_preset(&name);
        }
        if let Some(choice) = self.engine.settings.find_preset(&current) {
            if let Some(help) = self.engine.settings.preset_help(&choice) {
                ui.small(help);
            }
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.preset_name)
                    .hint_text("Nom du preset")
                    .desired_width(170.0),
            );
            if ui
                .button("Enregistrer ce preset")
                .on_hover_text(
                    "Garde les reglages de l'image sous ce nom. Tu le retrouves dans la liste.",
                )
                .clicked()
            {
                let name = self.preset_name.clone();
                self.engine.save_preset(&name);
                if !name.trim().is_empty() {
                    self.preset_name.clear();
                }
            }
            let saved = self
                .engine
                .settings
                .presets
                .iter()
                .any(|p| Some(&p.name) == self.engine.profile.preset.as_ref());
            if ui
                .add_enabled(saved, egui::Button::new("Supprimer ce preset"))
                .clicked()
            {
                if let Some(name) = self.engine.profile.preset.clone() {
                    self.engine.delete_preset(&name);
                }
            }
        });
        ui.small("Le raccourci Preset suivant passe d'un reglage a l'autre.");
        ui.add_space(4.0);
    }

    fn scaling_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "Mise a l'echelle");
        self.preset_ui(ui);
        let monitors = self.monitors.clone();
        let adapters = self.adapters.clone();
        let profile = &mut self.engine.profile;

        ui.horizontal(|ui| {
            ui.label("Methode")
                .on_hover_text("Facon d'agrandir l'image du jeu.");
            egui::ComboBox::from_id_salt("scale-mode")
                .selected_text(profile.mode.label())
                .width(220.0)
                .show_ui(ui, |ui| {
                    for mode in ScaleMode::ALL {
                        ui.selectable_value(&mut profile.mode, mode, mode.label())
                            .on_hover_text(mode.help());
                    }
                });
        });
        ui.small(profile.mode.help());

        if profile.mode.needs_sharpness() {
            ui.add(
                egui::Slider::new(&mut profile.sharpness, 0.0..=1.0)
                    .text("Nettete")
                    .fixed_decimals(2),
            )
            .on_hover_text("Affutage du filtre. 0 = doux, 1 = tres net.");
        } else {
            ui.label("Le mode entier n'utilise pas de nettete.");
        }

        ui.add_space(6.0);
        ui.checkbox(
            &mut profile.frame_gen,
            "Generer une image entre deux images (experimental)",
        )
        .on_hover_text(
            "Ajoute une image entre deux images capturees, quand le jeu est plus lent que l'ecran. Sur les mouvements rapides, l'image reelle est repetee pour eviter le dedoublement.",
        );
        if profile.frame_gen {
            ui.label(
                "Fondu pour l'instant, pas de modele. Baisse la frequence du jeu un peu sous la moitie de l'ecran.",
            );
            ui.small(
                "AMD Fluid Motion Frames et NVIDIA Smooth Motion font la meme chose dans le pilote, avec leurs propres algorithmes. Ici c'est un fondu, pas le leur.",
            );
        }
        ui.checkbox(
            &mut profile.borderless,
            "Plein ecran sans bordure sur la fenetre du jeu",
        )
        .on_hover_text(
            "Retire les bordures de la fenetre du jeu et l'etire sur l'ecran. L'overlay lit cette fenetre.",
        );
        ui.checkbox(
            &mut profile.topmost,
            "Garder la fenetre du jeu au premier plan",
        )
        .on_hover_text("La fenetre du jeu reste devant les autres fenetres.");
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut profile.show_stats,
                "Afficher les compteurs sur le jeu",
            )
            .on_hover_text(
                "Petit cadre noir en haut a droite : images du jeu, images generees, frequence de l'ecran. Le raccourci fait la meme chose.",
            );
            // Second path to the same switch, for when the keys do not answer.
            if ui
                .button("Basculer maintenant")
                .on_hover_text("Meme chose que le raccourci des compteurs, sans le clavier.")
                .clicked()
            {
                profile.show_stats = !profile.show_stats;
            }
        });
        ui.checkbox(&mut profile.vsync, "Synchronisation verticale")
            .on_hover_text("Attend le rafraichissement de l'ecran. Pas d'image dechiree, un peu plus de latence.");
        if !profile.vsync {
            ui.checkbox(
                &mut profile.allow_tearing,
                "Autoriser le tearing (image qui peut se dechirer)",
            )
            .on_hover_text("Affiche sans attendre l'ecran. Latence plus basse, mais l'image peut se dechirer.");
        }

        ui.horizontal(|ui| {
            ui.label("Carte graphique")
                .on_hover_text("Carte qui fait le calcul de l'image.");
            let current = match profile.adapter {
                index if index >= 0 => adapters
                    .iter()
                    .find(|a| a.index == index)
                    .map(|a| a.label())
                    .unwrap_or_else(|| "Carte par defaut".to_string()),
                _ => "Carte par defaut".to_string(),
            };
            egui::ComboBox::from_id_salt("gpu-adapter")
                .selected_text(current)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut profile.adapter, -1, "Carte par defaut")
                        .on_hover_text("La carte choisie par Windows.");
                    for adapter in &adapters {
                        ui.selectable_value(&mut profile.adapter, adapter.index, adapter.label());
                    }
                });
            ui.small("(redemarrer)");
        });
        if adapters.len() > 1 {
            ui.small("Prends la carte dediee, pas la puce integree, si le jeu est sur la puce.");
        }

        if profile.mode.uses_aspect_mode() {
            ui.horizontal(|ui| {
                ui.label("Cadrage");
                egui::ComboBox::from_id_salt("aspect-mode")
                    .selected_text(profile.aspect.label())
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for aspect in crate::settings::AspectMode::ALL {
                            ui.selectable_value(&mut profile.aspect, aspect, aspect.label());
                        }
                    });
            });
        }

        ui.horizontal(|ui| {
            ui.label("Ecran de sortie");
            let current = match profile.output_monitor {
                index if index >= 0 => monitors
                    .iter()
                    .find(|m| m.index == index)
                    .map(|m| m.label())
                    .unwrap_or_else(|| "Ecran du jeu".to_string()),
                _ => "Ecran du jeu".to_string(),
            };
            egui::ComboBox::from_id_salt("output-monitor")
                .selected_text(current)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut profile.output_monitor, -1, "Ecran du jeu");
                    for monitor in &monitors {
                        ui.selectable_value(
                            &mut profile.output_monitor,
                            monitor.index,
                            monitor.label(),
                        );
                    }
                });
            ui.label("(redemarrer pour appliquer)");
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if self.engine.is_running() {
                if ui.button("Arreter").clicked() {
                    self.engine.stop();
                }
            } else if ui.button("Demarrer").clicked() {
                self.engine.start();
            }
            ui.label(if self.engine.is_running() {
                "En cours"
            } else {
                "Arrete"
            });
        });
    }

    fn hotkeys_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "Raccourcis");
        let choices = self.hotkey_choices.clone();
        let mut changed = false;
        changed |= hotkey_row(
            ui,
            "Demarrer / arreter",
            &mut self.engine.profile.toggle_scale,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            "Plein ecran sans bordure",
            &mut self.engine.profile.toggle_borderless,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            "Filtre suivant",
            &mut self.engine.profile.cycle_mode,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            "Afficher / cacher les compteurs",
            &mut self.engine.profile.toggle_stats,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            "Prereglage suivant",
            &mut self.engine.profile.cycle_preset,
            &choices,
        );
        if changed {
            self.engine.rebind_hotkeys();
        }
        ui.label("Un raccourci sans Ctrl, Alt ou Shift n'est pas enregistre.");
        for state in self.engine.hotkey_states() {
            if state.registered {
                ui.small(format!("{} : pret", state.label));
            } else {
                ui.small(format!(
                    "{} : deja pris par un autre programme, surveille au clavier",
                    state.label
                ));
            }
        }
    }

    fn profile_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "Profil par jeu");
        let exe = self
            .engine
            .target
            .as_ref()
            .map(|t| t.exe.clone())
            .unwrap_or_else(|| "(aucune fenetre)".to_string());
        ui.label(format!("Fichier du jeu : {exe}"));

        let has_profile = self.engine.settings.find(&exe).is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.engine.target.is_some(), egui::Button::new("Enregistrer le profil"))
                .clicked()
            {
                self.engine.save_profile();
            }
            if ui
                .add_enabled(has_profile, egui::Button::new("Supprimer le profil"))
                .clicked()
            {
                self.engine.delete_profile();
            }
            if ui.button("Reglages par defaut").clicked() {
                self.engine.reset_profile();
            }
            if ui.button("Ouvrir le dossier des profils").clicked() {
                let dir = crate::settings::data_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
            }
            if ui
                .button("Ouvrir le journal")
                .on_hover_text("Fichier log.txt : erreurs et messages de l'application.")
                .clicked()
            {
                let path = settings::log_file();
                let _ = std::fs::create_dir_all(settings::data_dir());
                let _ = std::process::Command::new("notepad").arg(path).spawn();
            }
        });

        let count = self.engine.settings.profiles.len();
        if count == 0 {
            ui.label("Aucun profil enregistre.");
        } else {
            ui.label(format!("{count} profil(s) enregistre(s) :"));
            let profiles = self.engine.settings.profiles.clone();
            let mut load: Option<String> = None;
            egui::ScrollArea::vertical()
                .max_height(130.0)
                .show(ui, |ui| {
                    for profile in &profiles {
                        ui.horizontal(|ui| {
                            ui.label(format!("• {} — {}", profile.exe, profile.mode.label()));
                            if ui.small_button("Charger").clicked() {
                                load = Some(profile.exe.clone());
                            }
                        });
                    }
                });
            if let Some(exe) = load {
                if let Some(index) = self
                    .windows
                    .iter()
                    .position(|w| w.exe.eq_ignore_ascii_case(&exe))
                {
                    self.select_index(index);
                } else if let Some(profile) = profiles.iter().find(|p| p.exe.eq_ignore_ascii_case(&exe)) {
                    self.engine.profile = profile.clone();
                    self.engine.message =
                        format!("Profil {exe} charge. Lance le jeu pour l'appliquer.");
                }
            }
        }
    }

    fn amd_ui(&mut self, ui: &mut egui::Ui) {
        ui.label("AMD Software")
            .on_hover_text("AMD Software n'a pas d'API pour les autres programmes. FrameScale le detecte et peut l'ouvrir.");
        match win::amd_software() {
            Some(amd) => {
                let version = if amd.version.is_empty() {
                    String::new()
                } else {
                    format!(", version {}", amd.version)
                };
                ui.label(format!(
                    "{} detecte{} (pilote {}).",
                    amd.edition, version, amd.driver
                ));
                if ui.button("Ouvrir AMD Software").clicked() {
                    match amd.open() {
                        Ok(()) => self.engine.message = "AMD Software lance.".to_string(),
                        Err(err) => self.engine.message = format!("AMD Software : {err}"),
                    }
                }
            }
            None => {
                ui.label("AMD Software non detecte sur ce PC.");
            }
        }

        match &self.adlx {
            Some(monitor) => match monitor.latest() {
                Some(metrics) => {
                    ui.label(format!("Compteurs AMD : {}.", metrics.summary()));
                }
                None => {
                    ui.small("Compteurs AMD : lecture en cours...");
                }
            },
            None => {
                ui.small("Compteurs AMD indisponibles (ADLX). Voir le journal.");
            }
        }
    }

    fn app_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "Application");
        self.amd_ui(ui);
        ui.add_space(4.0);
        if ui
            .checkbox(
                &mut self.engine.settings.auto_start,
                "Demarrer quand le jeu choisi passe au premier plan",
            )
            .changed()
        {
            if let Err(err) = crate::settings::save(&self.engine.settings) {
                self.engine.message = format!("Enregistrement impossible : {err:#}");
            }
        }

        let mut startup = self.start_with_windows;
        if ui
            .checkbox(&mut startup, "Lancer au demarrage de Windows")
            .changed()
        {
            match win::set_start_with_windows(startup) {
                Ok(()) => {
                    self.start_with_windows = startup;
                    self.engine.message = if startup {
                        "Ajoute au demarrage de Windows.".to_string()
                    } else {
                        "Retire du demarrage de Windows.".to_string()
                    };
                }
                Err(err) => {
                    self.engine.message = format!("Demarrage Windows : {err}");
                }
            }
        }
    }

    fn help_ui(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Aide : que fait chaque reglage ?", |ui| {
            for mode in ScaleMode::ALL {
                ui.label(format!("• {} : {}", mode.label(), mode.help()));
            }
            ui.add_space(4.0);
            ui.label("• Nettete : affutage du filtre. 0 = doux, 1 = tres net.");
            ui.label(
                "• Generer une image : ajoute une image entre deux images capturees. Fondu simple pour l'instant.",
            );
            ui.label(
                "• Plein ecran sans bordure : retire les bordures de la fenetre du jeu et l'etire sur l'ecran.",
            );
            ui.label("• Garder au premier plan : la fenetre du jeu reste devant les autres.");
            ui.label(
                "• Compteurs : petit cadre sombre en haut a droite, avec les images par seconde, le temps d'une image et une courbe. Raccourci Ctrl+Alt+O.",
            );
            ui.label(
                "• Prereglages : la liste des reglages prets. Le raccourci Ctrl+Alt+P passe de l'un a l'autre.",
            );
            ui.label(
                "• Enregistrer ce preset : garde tes reglages d'image sous un nom, dans le meme fichier que les profils. Supprimer ce preset les retire.",
            );
            ui.label(
                "• Premier plan : l'image agrandie et les compteurs se remettent devant les autres fenetres, meme si le jeu change le sien. La souris et le clavier traversent l'image et le panneau : le jeu les garde.",
            );
            ui.label(
                "• Synchronisation verticale : pas d'image dechiree, un peu plus de latence.",
            );
            ui.label(
                "• Tearing : affichage sans attente. Latence plus basse, image qui peut se dechirer.",
            );
            ui.label("• Cadrage : remplir deforme un peu. Conserver le ratio met des bandes noires.");
            ui.label("• Ecran de sortie : ecran ou s'affiche l'overlay.");
            ui.label(
                "• Carte graphique : celle qui fait le calcul. Prends la carte dediee si le jeu tourne sur la puce integree.",
            );
            ui.label(
                "• Profil par jeu : les reglages sont gardes par nom de fichier du jeu, et recharges quand tu choisis ce jeu.",
            );
            ui.label(
                "• Voir le resultat sans jeu : lance `framescale.exe --demo`. Une fenetre de test defile, l'agrandissement s'affiche en plein ecran, et Echap ferme tout.",
            );
            ui.label(
                "• Reglages par defaut : remet FSR 1, nettete 0,35 et la synchronisation verticale, sans enregistrer.",
            );
            ui.label(
                "• Fermer la fenetre : FrameScale reste dans la zone de notification, a cote de l'heure, et continue de traiter le jeu. Un clic sur l'icone rouvre la fenetre, un clic droit propose Ouvrir ou Quitter.",
            );
        });
    }

    fn status_ui(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(&self.engine.message);
        if let Some(status) = self.engine.status() {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Capture {}x{}  →  {}x{}",
                    status.src_size.0, status.src_size.1, status.dst_size.0, status.dst_size.1
                ));
                ui.label(format!(
                    "• jeu {:.0} • generees {:.0} • total {:.0} images/s • {:.1} ms par image",
                    status.base_fps, status.generated_fps, status.fps, status.frame_ms
                ));
                if status.hz > 0 {
                    ui.label(format!("• ecran {} Hz", status.hz));
                }
                ui.label(format!("• {} images", status.frames));
                if status.generated > 0 {
                    ui.label(format!("• {} generees", status.generated));
                }
                if status.doubling {
                    ui.label("• doublee");
                }
            });
            if let Some(error) = status.error {
                ui.colored_label(ALERT, error);
            }
        }
    }
}

impl eframe::App for FrameScaleApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // The close button hides the window: FrameScale keeps running in the
        // notification area. Only `Quitter` in its menu ends the program.
        if ctx.input(|input| input.viewport().close_requested())
            && self.tray.is_some()
            && !win::quit_requested()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide_main_window();
        }
        self.engine.poll();
        self.engine.poll_auto_start();
        self.engine.sync();

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(CARD)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("FrameScale").size(23.0).strong().color(CYAN));
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Mise a l'echelle d'une fenetre de jeu, en plein ecran")
                            .size(13.0)
                            .color(egui::Color32::from_rgb(0x96, 0xA1, 0xB2)),
                    );
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BACKDROP)
                    .inner_margin(egui::Margin::symmetric(14.0, 12.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    card(ui, |ui| self.window_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.scaling_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.hotkeys_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.profile_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.app_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.help_ui(ui));
                    ui.add_space(10.0);
                    card(ui, |ui| self.status_ui(ui));
                });
            });

        ctx.request_repaint_after(Duration::from_millis(200));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.shutdown();
    }
}

fn hotkey_row(
    ui: &mut egui::Ui,
    label: &str,
    hotkey: &mut Hotkey,
    choices: &[(u32, String)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed |= ui.checkbox(&mut hotkey.ctrl, "Ctrl").changed();
        changed |= ui.checkbox(&mut hotkey.alt, "Alt").changed();
        changed |= ui.checkbox(&mut hotkey.shift, "Shift").changed();
        let current = win::key_name(hotkey.key);
        egui::ComboBox::from_id_salt(format!("hotkey-{label}"))
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (vk, name) in choices {
                    if ui.selectable_label(hotkey.key == *vk, name).clicked() {
                        hotkey.key = *vk;
                        changed = true;
                    }
                }
            });
        ui.label(format!("({})", hotkey.label()));
    });
    changed
}
