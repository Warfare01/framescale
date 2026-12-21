// Settings window (egui).

use std::time::Duration;

use eframe::egui;

use crate::d3d;
use crate::engine::Engine;
use crate::lang::{self, tr, Lang};
use crate::settings::{self, preset_display, Hotkey, PresetChoice, ScaleMode};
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
        lang::set_current(app.engine.settings.language);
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
        let l = self.engine.settings.language;
        section(ui, tr(l, "Fenetre cible", "Target window", "Ventana objetivo", "Zielfenster"));
        ui.label(tr(
            l,
            "Mets le jeu en mode fenetre, puis choisis sa fenetre ici.",
            "Put the game in windowed mode, then choose its window here.",
            "Pon el juego en modo ventana y elige su ventana aquí.",
            "Stelle das Spiel auf Fenstermodus und wähle hier sein Fenster.",
        ));
        ui.add_space(4.0);

        let current = self
            .selected
            .and_then(|i| self.windows.get(i))
            .map(|w| w.label())
            .unwrap_or_else(|| {
                tr(
                    l,
                    "(aucune fenetre choisie)",
                    "(no window chosen)",
                    "(ninguna ventana elegida)",
                    "(kein Fenster gewählt)",
                )
                .to_string()
            });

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
            if ui.button(tr(l, "Rafraichir", "Refresh", "Actualizar", "Aktualisieren")).clicked() {
                refresh = true;
            }
            if ui
                .button(tr(
                    l,
                    "Fenetre au premier plan",
                    "Foreground window",
                    "Ventana en primer plano",
                    "Fenster im Vordergrund",
                ))
                .clicked()
            {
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
        let l = self.engine.settings.language;
        ui.label(tr(
            l,
            "Prereglage",
            "Preset",
            "Ajuste",
            "Voreinstellung",
        ))
        .on_hover_text(tr(
            l,
            "Un reglage pret a l'emploi. Le jeu, les raccourcis, l'ecran et la carte ne changent pas.",
            "A ready-made setting. The game, the hotkeys, the screen and the card do not change.",
            "Un ajuste listo para usar. El juego, los atajos, la pantalla y la tarjeta no cambian.",
            "Eine fertige Einstellung. Spiel, Tastenkürzel, Bildschirm und Karte bleiben gleich.",
        ));

        let choices = self.engine.settings.preset_choices();
        let labels: Vec<(String, String)> = choices
            .iter()
            .map(|choice| {
                let internal = self.engine.settings.preset_name(choice);
                let shown = match choice {
                    PresetChoice::Builtin(preset) => preset.label_in(l).to_string(),
                    PresetChoice::Saved(_) => internal.clone(),
                };
                (internal, shown)
            })
            .collect();
        let key = self.engine.profile.preset.clone();
        let current = key
            .as_deref()
            .map(|name| preset_display(name, l))
            .unwrap_or_else(|| {
                tr(l, "Personnalise", "Custom", "Personalizado", "Benutzerdefiniert").to_string()
            });

        let mut chosen: Option<String> = None;
        egui::ComboBox::from_id_salt("preset")
            .selected_text(current.clone())
            .width(240.0)
            .show_ui(ui, |ui| {
                for (internal, shown) in &labels {
                    let selected = key
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(internal));
                    if ui.selectable_label(selected, shown).clicked() {
                        chosen = Some(internal.clone());
                    }
                }
            });
        if let Some(name) = chosen {
            self.engine.apply_preset(&name);
        }
        if let Some(name) = &key {
            if let Some(PresetChoice::Builtin(preset)) = self.engine.settings.find_preset(name) {
                ui.small(preset.help_in(l));
            }
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.preset_name)
                    .hint_text(tr(
                        l,
                        "Nom du preset",
                        "Preset name",
                        "Nombre del ajuste",
                        "Name der Voreinstellung",
                    ))
                    .desired_width(170.0),
            );
            if ui
                .button(tr(
                    l,
                    "Enregistrer ce preset",
                    "Save this preset",
                    "Guardar este ajuste",
                    "Voreinstellung speichern",
                ))
                .on_hover_text(tr(
                    l,
                    "Garde les reglages de l'image sous ce nom. Tu le retrouves dans la liste.",
                    "Keeps the picture settings under this name. You find it in the list.",
                    "Guarda los ajustes de imagen con este nombre. Lo encuentras en la lista.",
                    "Speichert die Bildeinstellungen unter diesem Namen. Du findest sie in der Liste.",
                ))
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
                .add_enabled(
                    saved,
                    egui::Button::new(tr(
                        l,
                        "Supprimer ce preset",
                        "Delete this preset",
                        "Eliminar este ajuste",
                        "Voreinstellung löschen",
                    )),
                )
                .clicked()
            {
                if let Some(name) = self.engine.profile.preset.clone() {
                    self.engine.delete_preset(&name);
                }
            }
        });
        ui.small(tr(
            l,
            "Le raccourci Preset suivant passe d'un reglage a l'autre.",
            "The Next preset hotkey passes from one setting to the next.",
            "El atajo Siguiente ajuste pasa de un ajuste a otro.",
            "Das Tastenkürzel Nächste Voreinstellung wechselt von einer Einstellung zur nächsten.",
        ));
        ui.add_space(4.0);
    }

    fn scaling_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        section(ui, tr(l, "Mise a l'echelle", "Scaling", "Escalado", "Skalierung"));
        self.preset_ui(ui);
        let monitors = self.monitors.clone();
        let adapters = self.adapters.clone();
        let mut toggle_windowed = false;
        let profile = &mut self.engine.profile;

        ui.horizontal(|ui| {
            ui.label(tr(l, "Methode", "Method", "Método", "Methode"))
                .on_hover_text(tr(
                    l,
                    "Facon d'agrandir l'image du jeu.",
                    "How to enlarge the game picture.",
                    "Forma de ampliar la imagen del juego.",
                    "Art, das Spielbild zu vergrößern.",
                ));
            egui::ComboBox::from_id_salt("scale-mode")
                .selected_text(profile.mode.label_in(l))
                .width(220.0)
                .show_ui(ui, |ui| {
                    for mode in ScaleMode::ALL {
                        ui.selectable_value(&mut profile.mode, mode, mode.label_in(l))
                            .on_hover_text(mode.help_in(l));
                    }
                });
        });
        ui.small(profile.mode.help_in(l));

        if profile.mode.needs_sharpness() {
            ui.add(
                egui::Slider::new(&mut profile.sharpness, 0.0..=1.0)
                    .text(tr(l, "Nettete", "Sharpness", "Nitidez", "Schärfe"))
                    .fixed_decimals(2),
            )
            .on_hover_text(tr(
                l,
                "Affutage du filtre. 0 = doux, 1 = tres net.",
                "Filter sharpening. 0 = soft, 1 = very sharp.",
                "Nitidez del filtro. 0 = suave, 1 = muy nítido.",
                "Schärfung des Filters. 0 = weich, 1 = sehr scharf.",
            ));
        } else {
            ui.label(tr(
                l,
                "Ce mode n'utilise pas de nettete.",
                "This mode does not use sharpness.",
                "Este modo no usa nitidez.",
                "Dieser Modus nutzt keine Schärfe.",
            ));
        }

        ui.add_space(6.0);
        ui.checkbox(
            &mut profile.frame_gen,
            tr(
                l,
                "Generer une image entre deux images (experimental)",
                "Generate a frame between two frames (experimental)",
                "Generar una imagen entre dos imágenes (experimental)",
                "Ein Bild zwischen zwei Bildern erzeugen (experimentell)",
            ),
        )
        .on_hover_text(tr(
            l,
            "Ajoute une image entre deux images capturees, quand le jeu est plus lent que l'ecran. Sur les mouvements rapides, l'image reelle est repetee pour eviter le dedoublement.",
            "Adds a frame between two captured frames, when the game is slower than the screen. On fast moves, the real frame is repeated to avoid ghosting.",
            "Añade una imagen entre dos imágenes capturadas, cuando el juego es más lento que la pantalla. En movimientos rápidos, la imagen real se repite para evitar el doble contorno.",
            "Fügt ein Bild zwischen zwei aufgenommenen Bildern ein, wenn das Spiel langsamer ist als der Bildschirm. Bei schnellen Bewegungen wird das echte Bild wiederholt, um Doppelkonturen zu vermeiden.",
        ));
        if profile.frame_gen {
            ui.label(tr(
                l,
                "Fondu pour l'instant, pas de modele. Baisse la frequence du jeu un peu sous la moitie de l'ecran.",
                "A blend for now, no model. Lower the game frame rate a bit below half of the screen.",
                "De momento es una mezcla, sin modelo. Baja la frecuencia del juego un poco por debajo de la mitad de la pantalla.",
                "Vorerst eine Mischung, kein Modell. Stelle die Bildrate des Spiels etwas unter die Hälfte des Bildschirms.",
            ));
            ui.small(tr(
                l,
                "AMD Fluid Motion Frames et NVIDIA Smooth Motion font la meme chose dans le pilote, avec leurs propres algorithmes. Ici c'est un fondu, pas le leur.",
                "AMD Fluid Motion Frames and NVIDIA Smooth Motion do the same in the driver, with their own algorithms. Here it is a blend, not theirs.",
                "AMD Fluid Motion Frames y NVIDIA Smooth Motion hacen lo mismo en el controlador, con sus propios algoritmos. Aquí es una mezcla, no la suya.",
                "AMD Fluid Motion Frames und NVIDIA Smooth Motion machen dasselbe im Treiber, mit ihren eigenen Algorithmen. Hier ist es eine Mischung, nicht ihre.",
            ));
        }
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut profile.borderless,
                tr(
                    l,
                    "Plein ecran sans bordure sur la fenetre du jeu",
                    "Borderless fullscreen on the game window",
                    "Pantalla completa sin bordes en la ventana del juego",
                    "Randloses Vollbild für das Spielfenster",
                ),
            )
            .on_hover_text(tr(
                l,
                "Retire les bordures de la fenetre du jeu et l'etire sur l'ecran. L'overlay lit cette fenetre. Si la fenetre remplit deja l'ecran sans bordure, elle n'est pas changee.",
                "Removes the borders of the game window and stretches it over the screen. The overlay reads this window. If the window already fills the screen without a border, it is left alone.",
                "Quita los bordes de la ventana del juego y la estira por la pantalla. El overlay lee esta ventana. Si la ventana ya llena la pantalla sin bordes, no se cambia.",
                "Entfernt die Ränder des Spielfensters und dehnt es über den Bildschirm. Das Overlay liest dieses Fenster. Füllt das Fenster den Bildschirm schon randlos, bleibt es unverändert.",
            ));
            if ui
                .button(tr(
                    l,
                    "Mettre le jeu en fenetre",
                    "Put the game in a window",
                    "Poner el juego en ventana",
                    "Spiel ins Fenster setzen",
                ))
                .on_hover_text(tr(
                    l,
                    "Pour un jeu bloque en plein ecran : FrameScale le met dans une grande fenetre 16:9, proche de la taille de l'ecran, pour garder un maximum de pixels. Clique encore pour remettre comme avant.",
                    "For a game stuck in fullscreen: FrameScale puts it in a large 16:9 window, close to the screen size, to keep as many pixels as possible. Click again to put it back.",
                    "Para un juego bloqueado en pantalla completa: FrameScale lo pone en una ventana grande 16:9, cerca del tamaño de la pantalla, para conservar el máximo de píxeles. Pulsa otra vez para volver atrás.",
                    "Fuer ein Spiel, das im Vollbild festhaengt: FrameScale setzt es in ein grosses 16:9-Fenster nahe der Bildschirmgroesse, damit moeglichst viele Pixel bleiben. Nochmal klicken setzt es zurueck.",
                ))
                .clicked()
            {
                toggle_windowed = true;
            }
        });
        ui.checkbox(
            &mut profile.topmost,
            tr(
                l,
                "Garder la fenetre du jeu au premier plan",
                "Keep the game window on top",
                "Mantener la ventana del juego al frente",
                "Spielfenster im Vordergrund halten",
            ),
        )
        .on_hover_text(tr(
            l,
            "La fenetre du jeu reste devant les autres fenetres.",
            "The game window stays in front of other windows.",
            "La ventana del juego sigue delante de otras ventanas.",
            "Das Spielfenster bleibt vor anderen Fenstern.",
        ));
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut profile.show_stats,
                tr(
                    l,
                    "Afficher les compteurs sur le jeu",
                    "Show counters over the game",
                    "Mostrar contadores sobre el juego",
                    "Zähler über dem Spiel anzeigen",
                ),
            )
            .on_hover_text(tr(
                l,
                "Petit cadre noir en haut a droite : images du jeu, images generees, frequence de l'ecran. Le raccourci fait la meme chose.",
                "Small black box at the top right: game frames, generated frames, screen refresh rate. The hotkey does the same.",
                "Pequeño recuadro negro arriba a la derecha: imágenes del juego, imágenes generadas, frecuencia de la pantalla. El atajo hace lo mismo.",
                "Kleiner schwarzer Kasten oben rechts: Bilder des Spiels, erzeugte Bilder, Bildwiederholrate des Bildschirms. Das Tastenkürzel macht dasselbe.",
            ));
            // Second path to the same switch, for when the keys do not answer.
            if ui
                .button(tr(l, "Basculer maintenant", "Switch now", "Cambiar ahora", "Jetzt umschalten"))
                .on_hover_text(tr(
                    l,
                    "Meme chose que le raccourci des compteurs, sans le clavier.",
                    "Same as the counter hotkey, without the keyboard.",
                    "Lo mismo que el atajo de contadores, sin el teclado.",
                    "Dasselbe wie das Zähler-Tastenkürzel, ohne Tastatur.",
                ))
                .clicked()
            {
                profile.show_stats = !profile.show_stats;
            }
        });
        ui.checkbox(
            &mut profile.vsync,
            tr(
                l,
                "Synchronisation verticale",
                "Vertical sync",
                "Sincronización vertical",
                "Vertikale Synchronisation",
            ),
        )
        .on_hover_text(tr(
            l,
            "Attend le rafraichissement de l'ecran. Pas d'image dechiree, un peu plus de latence.",
            "Waits for the screen refresh. No torn picture, a bit more latency.",
            "Espera al refresco de la pantalla. Sin imagen rasgada, un poco más de latencia.",
            "Wartet auf die Bildwiederholung des Bildschirms. Kein zerrissenes Bild, etwas mehr Latenz.",
        ));
        if !profile.vsync {
            ui.checkbox(
                &mut profile.allow_tearing,
                tr(
                    l,
                    "Autoriser le tearing (image qui peut se dechirer)",
                    "Allow tearing (picture may tear)",
                    "Permitir tearing (la imagen puede rasgarse)",
                    "Tearing erlauben (Bild kann reißen)",
                ),
            )
            .on_hover_text(tr(
                l,
                "Affiche sans attendre l'ecran. Latence plus basse, mais l'image peut se dechirer.",
                "Shows without waiting for the screen. Lower latency, but the picture may tear.",
                "Muestra sin esperar a la pantalla. Menos latencia, pero la imagen puede rasgarse.",
                "Zeigt ohne auf den Bildschirm zu warten. Geringere Latenz, aber das Bild kann reißen.",
            ));
        }

        ui.horizontal(|ui| {
            ui.label(tr(l, "Carte graphique", "Graphics card", "Tarjeta gráfica", "Grafikkarte"))
                .on_hover_text(tr(
                    l,
                    "Carte qui fait le calcul de l'image.",
                    "Card that does the picture compute.",
                    "Tarjeta que hace el cálculo de la imagen.",
                    "Karte, die das Bild berechnet.",
                ));
            let default_card = tr(l, "Carte par defaut", "Default card", "Tarjeta predeterminada", "Standardskarte");
            let current = match profile.adapter {
                index if index >= 0 => adapters
                    .iter()
                    .find(|a| a.index == index)
                    .map(|a| a.label())
                    .unwrap_or_else(|| default_card.to_string()),
                _ => default_card.to_string(),
            };
            egui::ComboBox::from_id_salt("gpu-adapter")
                .selected_text(current)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut profile.adapter, -1, default_card)
                        .on_hover_text(tr(
                            l,
                            "La carte choisie par Windows.",
                            "The card chosen by Windows.",
                            "La tarjeta elegida por Windows.",
                            "Die von Windows gewählte Karte.",
                        ));
                    for adapter in &adapters {
                        ui.selectable_value(&mut profile.adapter, adapter.index, adapter.label());
                    }
                });
            ui.small(tr(l, "(redemarrer)", "(restart)", "(reiniciar)", "(neu starten)"));
        });
        if adapters.len() > 1 {
            ui.small(tr(
                l,
                "Prends la carte dediee, pas la puce integree, si le jeu est sur la puce.",
                "Pick the dedicated card, not the integrated chip, if the game runs on the chip.",
                "Elige la tarjeta dedicada, no el chip integrado, si el juego corre en el chip.",
                "Nimm die dedizierte Karte, nicht den integrierten Chip, wenn das Spiel auf dem Chip läuft.",
            ));
        }

        let framing = ui.horizontal(|ui| {
            ui.label(tr(l, "Cadrage", "Framing", "Encuadre", "Bildlage"));
            egui::ComboBox::from_id_salt("aspect-mode")
                .selected_text(profile.aspect.label_in(l))
                .width(190.0)
                .show_ui(ui, |ui| {
                    for aspect in crate::settings::AspectMode::ALL {
                        ui.selectable_value(&mut profile.aspect, aspect, aspect.label_in(l));
                    }
                });
        });
        framing.response.on_hover_text(tr(
            l,
            "Remplir l'ecran etire l'image sur tout l'ecran. Conserver le ratio garde la forme du jeu, avec des bandes noires. Avec Integer, Conserver le ratio garde des blocs egaux ; Remplir l'ecran peut donner des blocs inegaux.",
            "Fill the screen stretches the picture over the whole screen. Keep the ratio keeps the shape of the game, with black bars. With Integer, Keep the ratio keeps equal blocks; Fill the screen may give uneven blocks.",
            "Llenar la pantalla estira la imagen por toda la pantalla. Mantener la proporcion conserva la forma del juego, con barras negras. Con Integer, Mantener la proporcion conserva bloques iguales; Llenar la pantalla puede dar bloques desiguales.",
            "Bildschirm fuellen streckt das Bild ueber den ganzen Bildschirm. Verhaeltnis halten behaelt die Form des Spiels, mit schwarzen Balken. Mit Integer behaelt Verhaeltnis halten gleiche Bloecke; Bildschirm fuellen kann ungleiche Bloecke geben.",
        ));

        ui.horizontal(|ui| {
            ui.label(tr(l, "Ecran de sortie", "Output screen", "Pantalla de salida", "Ausgabebildschirm"));
            let game_screen = tr(l, "Ecran du jeu", "Game screen", "Pantalla del juego", "Bildschirm des Spiels");
            let current = match profile.output_monitor {
                index if index >= 0 => monitors
                    .iter()
                    .find(|m| m.index == index)
                    .map(|m| m.label())
                    .unwrap_or_else(|| game_screen.to_string()),
                _ => game_screen.to_string(),
            };
            egui::ComboBox::from_id_salt("output-monitor")
                .selected_text(current)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut profile.output_monitor, -1, game_screen);
                    for monitor in &monitors {
                        ui.selectable_value(
                            &mut profile.output_monitor,
                            monitor.index,
                            monitor.label(),
                        );
                    }
                });
            ui.label(tr(
                l,
                "(redemarrer pour appliquer)",
                "(restart to apply)",
                "(reiniciar para aplicar)",
                "(neu starten, um es anzuwenden)",
            ));
        });

        if toggle_windowed {
            self.engine.toggle_windowed();
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if self.engine.is_running() {
                if ui.button(tr(l, "Arreter", "Stop", "Detener", "Stoppen")).clicked() {
                    self.engine.stop();
                }
            } else if ui.button(tr(l, "Demarrer", "Start", "Iniciar", "Starten")).clicked() {
                self.engine.start();
            }
            ui.label(if self.engine.is_running() {
                tr(l, "En cours", "Running", "En marcha", "Läuft")
            } else {
                tr(l, "Arrete", "Stopped", "Detenido", "Gestoppt")
            });
        });
    }

    fn hotkeys_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        section(ui, tr(l, "Raccourcis", "Hotkeys", "Atajos", "Tastenkürzel"));
        let choices = self.hotkey_choices.clone();
        let mut changed = false;
        changed |= hotkey_row(
            ui,
            tr(l, "Demarrer / arreter", "Start / stop", "Iniciar / detener", "Starten / stoppen"),
            &mut self.engine.profile.toggle_scale,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            tr(
                l,
                "Plein ecran sans bordure",
                "Borderless fullscreen",
                "Pantalla completa sin bordes",
                "Randloses Vollbild",
            ),
            &mut self.engine.profile.toggle_borderless,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            tr(l, "Filtre suivant", "Next filter", "Filtro siguiente", "Nächster Filter"),
            &mut self.engine.profile.cycle_mode,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            tr(
                l,
                "Afficher / cacher les compteurs",
                "Show / hide counters",
                "Mostrar / ocultar contadores",
                "Zähler zeigen / verbergen",
            ),
            &mut self.engine.profile.toggle_stats,
            &choices,
        );
        changed |= hotkey_row(
            ui,
            tr(
                l,
                "Prereglage suivant",
                "Next preset",
                "Siguiente ajuste",
                "Nächste Voreinstellung",
            ),
            &mut self.engine.profile.cycle_preset,
            &choices,
        );
        if changed {
            self.engine.rebind_hotkeys();
        }
        ui.label(tr(
            l,
            "Un raccourci sans Ctrl, Alt ou Shift n'est pas enregistre.",
            "A hotkey without Ctrl, Alt or Shift is not registered.",
            "Un atajo sin Ctrl, Alt o Shift no se registra.",
            "Ein Tastenkürzel ohne Ctrl, Alt oder Shift wird nicht registriert.",
        ));
        for state in self.engine.hotkey_states() {
            if state.registered {
                ui.small(format!(
                    "{}{}",
                    state.label,
                    tr(l, " : pret", " : ready", " : listo", " : bereit")
                ));
            } else {
                ui.small(format!(
                    "{}{}",
                    state.label,
                    tr(
                        l,
                        " : deja pris par un autre programme, surveille au clavier",
                        " : already taken by another program, watched in the keyboard",
                        " : ya usado por otro programa, vigilado en el teclado",
                        " : schon von einem anderen Programm belegt, wird über die Tastatur überwacht",
                    )
                ));
            }
        }
    }

    fn profile_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        section(ui, tr(l, "Profil par jeu", "Profile per game", "Perfil por juego", "Profil pro Spiel"));
        let exe = self
            .engine
            .target
            .as_ref()
            .map(|t| t.exe.clone())
            .unwrap_or_else(|| {
                tr(l, "(aucune fenetre)", "(no window)", "(ninguna ventana)", "(kein Fenster)").to_string()
            });
        ui.label(format!(
            "{}{exe}",
            tr(l, "Fichier du jeu : ", "Game file: ", "Archivo del juego: ", "Spieldatei: ")
        ));

        let has_profile = self.engine.settings.find(&exe).is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.engine.target.is_some(),
                    egui::Button::new(tr(l, "Enregistrer le profil", "Save profile", "Guardar perfil", "Profil speichern")),
                )
                .clicked()
            {
                self.engine.save_profile();
            }
            if ui
                .add_enabled(
                    has_profile,
                    egui::Button::new(tr(l, "Supprimer le profil", "Delete profile", "Eliminar perfil", "Profil löschen")),
                )
                .clicked()
            {
                self.engine.delete_profile();
            }
            if ui
                .button(tr(
                    l,
                    "Reglages par defaut",
                    "Default settings",
                    "Ajustes predeterminados",
                    "Standardeinstellungen",
                ))
                .clicked()
            {
                self.engine.reset_profile();
            }
            if ui
                .button(tr(
                    l,
                    "Ouvrir le dossier des profils",
                    "Open the profile folder",
                    "Abrir la carpeta de perfiles",
                    "Profilordner öffnen",
                ))
                .clicked()
            {
                let dir = crate::settings::data_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
            }
            if ui
                .button(tr(l, "Ouvrir le journal", "Open the log", "Abrir el registro", "Protokoll öffnen"))
                .on_hover_text(tr(
                    l,
                    "Fichier log.txt : erreurs et messages de l'application.",
                    "log.txt file: errors and messages of the application.",
                    "Archivo log.txt: errores y mensajes de la aplicación.",
                    "Datei log.txt: Fehler und Meldungen der Anwendung.",
                ))
                .clicked()
            {
                let path = settings::log_file();
                let _ = std::fs::create_dir_all(settings::data_dir());
                let _ = std::process::Command::new("notepad").arg(path).spawn();
            }
        });

        let count = self.engine.settings.profiles.len();
        if count == 0 {
            ui.label(tr(
                l,
                "Aucun profil enregistre.",
                "No saved profile.",
                "Ningún perfil guardado.",
                "Kein gespeichertes Profil.",
            ));
        } else {
            ui.label(format!(
                "{count}{}",
                tr(
                    l,
                    " profil(s) enregistre(s) :",
                    " saved profile(s):",
                    " perfil(es) guardado(s):",
                    " gespeicherte(s) Profil(e):",
                )
            ));
            let profiles = self.engine.settings.profiles.clone();
            let mut load: Option<String> = None;
            egui::ScrollArea::vertical()
                .max_height(130.0)
                .show(ui, |ui| {
                    for profile in &profiles {
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "• {} — {}",
                                profile.exe,
                                profile.mode.label_in(l)
                            ));
                            if ui
                                .small_button(tr(l, "Charger", "Load", "Cargar", "Laden"))
                                .clicked()
                            {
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
                    self.engine.message = format!(
                        "{}{exe}{}",
                        tr(l, "Profil ", "Profile ", "Perfil ", "Profil "),
                        tr(
                            l,
                            " charge. Lance le jeu pour l'appliquer.",
                            " loaded. Start the game to apply it.",
                            " cargado. Inicia el juego para aplicarlo.",
                            " geladen. Starte das Spiel, um es anzuwenden.",
                        )
                    );
                }
            }
        }
    }

    fn amd_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        ui.label("AMD Software").on_hover_text(tr(
            l,
            "AMD Software n'a pas d'API pour les autres programmes. FrameScale le detecte et peut l'ouvrir.",
            "AMD Software has no API for other programs. FrameScale detects it and can open it.",
            "AMD Software no tiene API para otros programas. FrameScale lo detecta y puede abrirlo.",
            "AMD Software hat keine API für andere Programme. FrameScale erkennt es und kann es öffnen.",
        ));
        match win::amd_software() {
            Some(amd) => {
                let version = if amd.version.is_empty() {
                    String::new()
                } else {
                    format!(", version {}", amd.version)
                };
                ui.label(format!(
                    "{}{}{} ({}{}).",
                    amd.edition,
                    tr(l, " detecte", " detected", " detectado", " erkannt"),
                    version,
                    tr(l, "pilote ", "driver ", "controlador ", "Treiber "),
                    amd.driver
                ));
                if ui
                    .button(tr(l, "Ouvrir AMD Software", "Open AMD Software", "Abrir AMD Software", "AMD Software öffnen"))
                    .clicked()
                {
                    match amd.open() {
                        Ok(()) => {
                            self.engine.message = tr(
                                l,
                                "AMD Software lance.",
                                "AMD Software started.",
                                "AMD Software iniciado.",
                                "AMD Software gestartet.",
                            )
                            .to_string()
                        }
                        Err(err) => self.engine.message = format!("AMD Software : {err}"),
                    }
                }
            }
            None => {
                ui.label(tr(
                    l,
                    "AMD Software non detecte sur ce PC.",
                    "AMD Software not detected on this PC.",
                    "AMD Software no detectado en este PC.",
                    "AMD Software auf diesem PC nicht erkannt.",
                ));
            }
        }

        match &self.adlx {
            Some(monitor) => match monitor.latest() {
                Some(metrics) => {
                    ui.label(format!(
                        "{}{}.",
                        tr(l, "Compteurs AMD : ", "AMD counters: ", "Contadores AMD: ", "AMD-Zähler: "),
                        metrics.summary()
                    ));
                }
                None => {
                    ui.small(tr(
                        l,
                        "Compteurs AMD : lecture en cours...",
                        "AMD counters: reading...",
                        "Contadores AMD: leyendo...",
                        "AMD-Zähler: wird gelesen...",
                    ));
                }
            },
            None => {
                ui.small(tr(
                    l,
                    "Compteurs AMD indisponibles (ADLX). Voir le journal.",
                    "AMD counters not available (ADLX). See the log.",
                    "Contadores AMD no disponibles (ADLX). Ver el registro.",
                    "AMD-Zähler nicht verfügbar (ADLX). Siehe Protokoll.",
                ));
            }
        }
    }

    fn app_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        section(ui, tr(l, "Application", "Application", "Aplicación", "Anwendung"));

        ui.horizontal(|ui| {
            ui.label(tr(l, "Langue", "Language", "Idioma", "Sprache"));
            let mut chosen = l;
            egui::ComboBox::from_id_salt("language")
                .selected_text(l.label())
                .width(160.0)
                .show_ui(ui, |ui| {
                    for option in Lang::ALL {
                        ui.selectable_value(&mut chosen, option, option.label());
                    }
                });
            if chosen != l {
                self.engine.settings.language = chosen;
                lang::set_current(chosen);
                self.engine.message = format!(
                    "{}{}.",
                    tr(chosen, "Langue : ", "Language: ", "Idioma: ", "Sprache: "),
                    chosen.label()
                );
                if let Err(err) = crate::settings::save(&self.engine.settings) {
                    self.engine.message = format!(
                        "{}{err:#}",
                        tr(
                            chosen,
                            "Enregistrement impossible : ",
                            "Save not possible: ",
                            "Guardado imposible: ",
                            "Speichern nicht möglich: ",
                        )
                    );
                }
            }
        });
        ui.add_space(4.0);

        self.amd_ui(ui);
        ui.add_space(4.0);
        if ui
            .checkbox(
                &mut self.engine.settings.auto_start,
                tr(
                    l,
                    "Demarrer quand le jeu choisi passe au premier plan",
                    "Start when the chosen game comes to the foreground",
                    "Iniciar cuando el juego elegido pasa al primer plano",
                    "Starten, wenn das gewählte Spiel in den Vordergrund kommt",
                ),
            )
            .changed()
        {
            if let Err(err) = crate::settings::save(&self.engine.settings) {
                self.engine.message = format!(
                    "{}{err:#}",
                    tr(
                        l,
                        "Enregistrement impossible : ",
                        "Save not possible: ",
                        "Guardado imposible: ",
                        "Speichern nicht möglich: ",
                    )
                );
            }
        }

        let mut startup = self.start_with_windows;
        if ui
            .checkbox(
                &mut startup,
                tr(
                    l,
                    "Lancer au demarrage de Windows",
                    "Start with Windows",
                    "Iniciar al arrancar Windows",
                    "Mit Windows starten",
                ),
            )
            .changed()
        {
            match win::set_start_with_windows(startup) {
                Ok(()) => {
                    self.start_with_windows = startup;
                    self.engine.message = if startup {
                        tr(
                            l,
                            "Ajoute au demarrage de Windows.",
                            "Added to Windows startup.",
                            "Añadido al inicio de Windows.",
                            "Zum Windows-Start hinzugefügt.",
                        )
                        .to_string()
                    } else {
                        tr(
                            l,
                            "Retire du demarrage de Windows.",
                            "Removed from Windows startup.",
                            "Quitado del inicio de Windows.",
                            "Vom Windows-Start entfernt.",
                        )
                        .to_string()
                    };
                }
                Err(err) => {
                    self.engine.message = format!(
                        "{}{err}",
                        tr(l, "Demarrage Windows : ", "Windows startup: ", "Inicio de Windows: ", "Windows-Start: ")
                    );
                }
            }
        }
    }

    fn help_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        ui.collapsing(
            tr(
                l,
                "Aide : que fait chaque reglage ?",
                "Help: what does each setting do?",
                "Ayuda: ¿qué hace cada ajuste?",
                "Hilfe: Was macht jede Einstellung?",
            ),
            |ui| {
                for mode in ScaleMode::ALL {
                    ui.label(format!("• {} : {}", mode.label_in(l), mode.help_in(l)));
                }
                ui.add_space(4.0);
                ui.label(tr(
                    l,
                    "• Nettete : affutage du filtre. 0 = doux, 1 = tres net.",
                    "• Sharpness: filter sharpening. 0 = soft, 1 = very sharp.",
                    "• Nitidez: ajuste del filtro. 0 = suave, 1 = muy nítido.",
                    "• Schärfe: Schärfung des Filters. 0 = weich, 1 = sehr scharf.",
                ));
                ui.label(tr(
                    l,
                    "• Generer une image : ajoute une image entre deux images capturees. Fondu simple pour l'instant.",
                    "• Generate a frame: adds a frame between two captured frames. Simple blend for now.",
                    "• Generar una imagen: añade una imagen entre dos imágenes capturadas. Mezcla simple por ahora.",
                    "• Bild erzeugen: fügt ein Bild zwischen zwei aufgenommenen Bildern ein. Vorerst eine einfache Mischung.",
                ));
                ui.label(tr(
                    l,
                    "• Plein ecran sans bordure : retire les bordures de la fenetre du jeu et l'etire sur l'ecran.",
                    "• Borderless fullscreen: removes the borders of the game window and stretches it over the screen.",
                    "• Pantalla completa sin bordes: quita los bordes de la ventana del juego y la estira por la pantalla.",
                    "• Randloses Vollbild: entfernt die Ränder des Spielfensters und dehnt es über den Bildschirm.",
                ));
                ui.label(tr(
                    l,
                    "• Garder au premier plan : la fenetre du jeu reste devant les autres.",
                    "• Keep on top: the game window stays in front of the others.",
                    "• Mantener al frente: la ventana del juego sigue delante de las demás.",
                    "• Im Vordergrund halten: das Spielfenster bleibt vor den anderen.",
                ));
                ui.label(tr(
                    l,
                    "• Compteurs : petit cadre sombre en haut a droite, avec les images par seconde, le temps d'une image et une courbe. Raccourci Ctrl+Alt+O.",
                    "• Counters: small dark box at the top right, with frames per second, frame time and a curve. Hotkey Ctrl+Alt+O.",
                    "• Contadores: pequeño recuadro oscuro arriba a la derecha, con las imágenes por segundo, el tiempo de una imagen y una curva. Atajo Ctrl+Alt+O.",
                    "• Zähler: kleiner dunkler Kasten oben rechts, mit Bildern pro Sekunde, Bildzeit und einer Kurve. Tastenkürzel Ctrl+Alt+O.",
                ));
                ui.label(tr(
                    l,
                    "• Prereglages : la liste des reglages prets. Le raccourci Ctrl+Alt+P passe de l'un a l'autre.",
                    "• Presets: the list of ready-made settings. The Ctrl+Alt+P hotkey passes from one to the next.",
                    "• Ajustes: la lista de ajustes listos. El atajo Ctrl+Alt+P pasa de uno a otro.",
                    "• Voreinstellungen: die Liste der fertigen Einstellungen. Das Tastenkürzel Ctrl+Alt+P wechselt von einer zur nächsten.",
                ));
                ui.label(tr(
                    l,
                    "• Enregistrer ce preset : garde tes reglages d'image sous un nom, dans le meme fichier que les profils. Supprimer ce preset les retire.",
                    "• Save this preset: keeps your picture settings under a name, in the same file as the profiles. Delete this preset removes them.",
                    "• Guardar este ajuste: guarda tus ajustes de imagen con un nombre, en el mismo archivo que los perfiles. Eliminar este ajuste los quita.",
                    "• Voreinstellung speichern: speichert deine Bildeinstellungen unter einem Namen, in derselben Datei wie die Profile. Voreinstellung löschen entfernt sie.",
                ));
                ui.label(tr(
                    l,
                    "• Premier plan : l'image agrandie et les compteurs se remettent devant les autres fenetres, meme si le jeu change le sien. La souris et le clavier traversent l'image et le panneau : le jeu les garde.",
                    "• On top: the enlarged picture and the counters go back in front of other windows, even if the game changes its own. The mouse and keyboard go through the picture and the panel: the game keeps them.",
                    "• Al frente: la imagen ampliada y los contadores se ponen delante de otras ventanas, aunque el juego cambie la suya. El ratón y el teclado atraviesan la imagen y el panel: el juego los conserva.",
                    "• Im Vordergrund: das vergrößerte Bild und die Zähler kommen vor andere Fenster, auch wenn das Spiel sein eigenes ändert. Maus und Tastatur gehen durch Bild und Panel: das Spiel behält sie.",
                ));
                ui.label(tr(
                    l,
                    "• Synchronisation verticale : pas d'image dechiree, un peu plus de latence.",
                    "• Vertical sync: no torn picture, a bit more latency.",
                    "• Sincronización vertical: sin imagen rasgada, un poco más de latencia.",
                    "• Vertikale Synchronisation: kein zerrissenes Bild, etwas mehr Latenz.",
                ));
                ui.label(tr(
                    l,
                    "• Tearing : affichage sans attente. Latence plus basse, image qui peut se dechirer.",
                    "• Tearing: shows without waiting. Lower latency, picture may tear.",
                    "• Tearing: muestra sin esperar. Menos latencia, la imagen puede rasgarse.",
                    "• Tearing: zeigt ohne Warten. Geringere Latenz, das Bild kann reißen.",
                ));
                ui.label(tr(
                    l,
                    "• Cadrage : remplir etire l'image sur tout l'ecran. Conserver le ratio met des bandes noires. Avec Integer, remplir garde des pixels nets, parfois de largeur inegale.",
                    "• Framing: fill stretches the picture over the whole screen. Keep the ratio puts black bars. With Integer, fill keeps hard pixels, sometimes of uneven width.",
                    "• Encuadre: llenar estira la imagen por toda la pantalla. Mantener la proporción pone barras negras. Con Integer, llenar mantiene píxeles nítidos, a veces de ancho desigual.",
                    "• Bildlage: Füllen streckt das Bild über den ganzen Bildschirm. Verhältnis halten bringt schwarze Balken. Mit Integer behält Füllen harte Pixel, teils mit ungleicher Breite.",
                ));
                ui.label(tr(
                    l,
                    "• Ecran de sortie : ecran ou s'affiche l'overlay.",
                    "• Output screen: screen where the overlay shows.",
                    "• Pantalla de salida: pantalla donde se muestra el overlay.",
                    "• Ausgabebildschirm: Bildschirm, auf dem das Overlay erscheint.",
                ));
                ui.label(tr(
                    l,
                    "• Carte graphique : celle qui fait le calcul. Prends la carte dediee si le jeu tourne sur la puce integree.",
                    "• Graphics card: the one that does the compute. Pick the dedicated card if the game runs on the integrated chip.",
                    "• Tarjeta gráfica: la que hace el cálculo. Elige la tarjeta dedicada si el juego corre en el chip integrado.",
                    "• Grafikkarte: die rechnet. Nimm die dedizierte Karte, wenn das Spiel auf dem integrierten Chip läuft.",
                ));
                ui.label(tr(
                    l,
                    "• Profil par jeu : les reglages sont gardes par nom de fichier du jeu, et recharges quand tu choisis ce jeu.",
                    "• Profile per game: settings are kept by game file name, and loaded again when you choose this game.",
                    "• Perfil por juego: los ajustes se guardan por nombre de archivo del juego, y se recargan al elegir ese juego.",
                    "• Profil pro Spiel: Einstellungen werden nach Spieldateiname gespeichert und geladen, wenn du dieses Spiel wählst.",
                ));
                ui.label(tr(
                    l,
                    "• Voir le resultat sans jeu : lance `framescale.exe --demo`. Une fenetre de test defile, l'agrandissement s'affiche en plein ecran, et Echap ferme tout.",
                    "• See the result without a game: run `framescale.exe --demo`. A test window scrolls, the upscale shows fullscreen, and Esc closes all.",
                    "• Ver el resultado sin juego: ejecuta `framescale.exe --demo`. Una ventana de prueba se mueve, la ampliación se muestra a pantalla completa y Esc cierra todo.",
                    "• Ergebnis ohne Spiel sehen: starte `framescale.exe --demo`. Ein Testfenster läuft, die Vergrößerung erscheint im Vollbild, und Esc schließt alles.",
                ));
                ui.label(tr(
                    l,
                    "• Reglages par defaut : remet FSR 1, nettete 0,35 et la synchronisation verticale, sans enregistrer.",
                    "• Default settings: puts back FSR 1, sharpness 0.35 and vertical sync, without saving.",
                    "• Ajustes predeterminados: vuelve a poner FSR 1, nitidez 0,35 y sincronización vertical, sin guardar.",
                    "• Standardeinstellungen: setzt FSR 1, Schärfe 0,35 und vertikale Synchronisation zurück, ohne zu speichern.",
                ));
                ui.label(tr(
                    l,
                    "• Fermer la fenetre : FrameScale reste dans la zone de notification, a cote de l'heure, et continue de traiter le jeu. Un clic sur l'icone rouvre la fenetre, un clic droit propose Ouvrir ou Quitter.",
                    "• Close the window: FrameScale stays in the notification area, next to the clock, and keeps processing the game. A click on the icon reopens the window, a right click offers Open or Quit.",
                    "• Cerrar la ventana: FrameScale sigue en el área de notificación, junto al reloj, y sigue procesando el juego. Un clic en el icono reabre la ventana, un clic derecho ofrece Abrir o Salir.",
                    "• Fenster schließen: FrameScale bleibt im Infobereich neben der Uhr und verarbeitet das Spiel weiter. Ein Klick auf das Symbol öffnet das Fenster wieder, ein Rechtsklick bietet Öffnen oder Beenden.",
                ));
            },
        );
    }

    fn status_ui(&mut self, ui: &mut egui::Ui) {
        let l = self.engine.settings.language;
        ui.separator();
        ui.label(&self.engine.message);
        if let Some(status) = self.engine.status() {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Capture {}x{}  →  {}x{}",
                    status.src_size.0, status.src_size.1, status.dst_size.0, status.dst_size.1
                ));
                let (a, b, c, d) = (
                    status.base_fps,
                    status.generated_fps,
                    status.fps,
                    status.frame_ms,
                );
                let line = match l {
                    Lang::Fr => format!("• jeu {a:.0} • generees {b:.0} • total {c:.0} images/s • {d:.1} ms par image"),
                    Lang::En => format!("• game {a:.0} • generated {b:.0} • total {c:.0} fps • {d:.1} ms per frame"),
                    Lang::Es => format!("• juego {a:.0} • generadas {b:.0} • total {c:.0} imág./s • {d:.1} ms por imagen"),
                    Lang::De => format!("• Spiel {a:.0} • erzeugt {b:.0} • gesamt {c:.0} Bilder/s • {d:.1} ms pro Bild"),
                };
                ui.label(line);
                if status.hz > 0 {
                    let hz = status.hz;
                    let line = match l {
                        Lang::Fr => format!("• ecran {hz} Hz"),
                        Lang::En => format!("• screen {hz} Hz"),
                        Lang::Es => format!("• pantalla {hz} Hz"),
                        Lang::De => format!("• Bildschirm {hz} Hz"),
                    };
                    ui.label(line);
                }
                ui.label(
                    tr(
                        l,
                        "• {} images",
                        "• {} frames",
                        "• {} imágenes",
                        "• {} Bilder",
                    )
                    .replace("{}", &status.frames.to_string()),
                );
                if status.generated > 0 {
                    ui.label(
                        tr(
                            l,
                            "• {} generees",
                            "• {} generated",
                            "• {} generadas",
                            "• {} erzeugt",
                        )
                        .replace("{}", &status.generated.to_string()),
                    );
                }
                if status.doubling {
                    ui.label(tr(l, "• doublee", "• doubled", "• duplicada", "• verdoppelt"));
                }
            });
            // A small game window enlarged to a bigger screen looks soft or
            // pixelated: say it plainly and tell what gives more pixels.
            if pixels_are_low(
                status.src_size,
                status.view_size,
                self.engine.profile.mode,
            ) {
                let (sw, sh) = status.src_size;
                let (vw, vh) = status.view_size;
                let text = match l {
                    Lang::Fr => format!(
                        "Le jeu donne {sw}x{sh} pixels pour {vw}x{vh} affiches. Pour plus de nettete, coche Plein ecran sans bordure puis relance (ou appuie sur Ctrl+Alt+B), ou monte la resolution dans le jeu."
                    ),
                    Lang::En => format!(
                        "The game gives {sw}x{sh} pixels for {vw}x{vh} shown. For a sharper picture, tick Borderless fullscreen then restart (or press Ctrl+Alt+B), or raise the resolution in the game."
                    ),
                    Lang::Es => format!(
                        "El juego da {sw}x{sh} píxeles para {vw}x{vh} mostrados. Para más nitidez, marca Pantalla completa sin bordes y reinicia (o pulsa Ctrl+Alt+B), o sube la resolución en el juego."
                    ),
                    Lang::De => format!(
                        "Das Spiel liefert {sw}x{sh} Pixel fuer {vw}x{vh} angezeigte. Fuer ein schaerferes Bild aktiviere Randloses Vollbild und starte neu (oder druecke Ctrl+Alt+B), oder erhoehe die Aufloesung im Spiel."
                    ),
                };
                ui.colored_label(ALERT, text);
            }
            if let Some(error) = status.error {
                ui.colored_label(ALERT, error);
            }
        }
    }
}

/// True when the game gives clearly fewer pixels than the picture area shown.
/// The pixel-art filters (Integer, xBR) enlarge blocks on purpose, so they
/// never raise the warning.
pub fn pixels_are_low(src: (u32, u32), view: (u32, u32), mode: ScaleMode) -> bool {
    !matches!(mode, ScaleMode::Integer | ScaleMode::Xbr)
        && src.0 > 0
        && view.0 > 0
        && (src.0 * 20 < view.0 * 19 || src.1 * 20 < view.1 * 19)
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

        let l = self.engine.settings.language;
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
                        egui::RichText::new(tr(
                            l,
                            "Mise a l'echelle d'une fenetre de jeu, en plein ecran",
                            "Upscales a game window to fullscreen",
                            "Amplía una ventana de juego a pantalla completa",
                            "Skaliert ein Spielfenster auf Vollbild",
                        ))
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
