// Settings and per-game profiles.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::lang::{tr, Lang};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScaleMode {
    Integer,
    Lanczos,
    Fsr1,
    Nis,
    SharpBilinear,
    BicubicCas,
    /// AMD FidelityFX CAS sharpening, after a Lanczos upscale.
    Cas,
    /// xBR-lv2 by Hyllian, for 2D and pixel art.
    Xbr,
}

/// How the picture fills the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectMode {
    /// Fill the whole screen, even if the shape changes.
    Stretch,
    /// Keep the shape of the picture, with black bars.
    Aspect,
}

impl AspectMode {
    pub const ALL: [AspectMode; 2] = [AspectMode::Aspect, AspectMode::Stretch];

    pub fn label(self) -> &'static str {
        match self {
            AspectMode::Stretch => "Remplir l'ecran",
            AspectMode::Aspect => "Conserver le ratio",
        }
    }

    pub fn label_in(self, lang: Lang) -> &'static str {
        match self {
            AspectMode::Stretch => tr(lang, "Remplir l'ecran", "Fill the screen", "Llenar la pantalla", "Bildschirm fuellen"),
            AspectMode::Aspect => tr(lang, "Conserver le ratio", "Keep the ratio", "Mantener la proporcion", "Seitenverhaeltnis halten"),
        }
    }
}

impl ScaleMode {
    pub const ALL: [ScaleMode; 8] = [
        ScaleMode::Integer,
        ScaleMode::Lanczos,
        ScaleMode::Fsr1,
        ScaleMode::Nis,
        ScaleMode::SharpBilinear,
        ScaleMode::BicubicCas,
        ScaleMode::Cas,
        ScaleMode::Xbr,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ScaleMode::Integer => "Integer (nearest)",
            ScaleMode::Lanczos => "Lanczos2",
            ScaleMode::Fsr1 => "FSR 1 (EASU + RCAS)",
            ScaleMode::Nis => "NIS (Lanczos + NVSharpen)",
            ScaleMode::SharpBilinear => "Sharp bilinear",
            ScaleMode::BicubicCas => "Bicubic + CAS (approx.)",
            ScaleMode::Cas => "CAS (AMD)",
            ScaleMode::Xbr => "xBR (2D, pixel art)",
        }
    }

    /// One short sentence that says what the filter does, shown in the help.
    pub fn help(self) -> &'static str {
        match self {
            ScaleMode::Integer => {
                "Agrandit par blocs entiers egaux (2x, 3x...), sans melange. Conserver le ratio met des bandes noires si le rapport n'est pas entier. Remplir l'ecran occupe tout l'ecran, avec des blocs parfois inegaux."
            }
            ScaleMode::Lanczos => {
                "Melange 16 pixels voisins avec une courbe douce. Bon equilibre entre nettete et douceur."
            }
            ScaleMode::Fsr1 => {
                "Filtre spatial d'AMD, code MIT non modifie, en deux passes (EASU puis RCAS). Net, rapide, marche sur toute carte."
            }
            ScaleMode::Nis => {
                "NVIDIA Image Scaling : agrandissement Lanczos2 puis affutage adaptatif aux contours (NVSharpen, code MIT de NVIDIA)."
            }
            ScaleMode::SharpBilinear => {
                "Bilinear dont l'affutage vient du poids des pixels. Net sans flou, bon pour la 2D et la pixel art."
            }
            ScaleMode::BicubicCas => {
                "Interpolation bicubique (Catmull-Rom) puis affutage adaptatif au contraste, ecrit ici. Le plus net, avec un leger halo."
            }
            ScaleMode::Cas => {
                "Agrandissement Lanczos2 puis affutage adaptatif d'AMD (FidelityFX CAS, code MIT non modifie). Net, tres rapide, presque pas de halo."
            }
            ScaleMode::Xbr => {
                "Pour la 2D et la pixel art : detecte les contours et arrondit les coins des pixels. Les aplats restent nets, les diagonales deviennent lisses."
            }
        }
    }

    pub fn needs_sharpness(self) -> bool {
        !matches!(self, ScaleMode::Integer | ScaleMode::Xbr)
    }

    /// Filter name in the chosen language.
    pub fn label_in(self, lang: Lang) -> &'static str {
        match self {
            ScaleMode::Integer => tr(lang, "Integer (nearest)", "Integer (nearest)", "Integer (nearest)", "Integer (nearest)"),
            ScaleMode::Lanczos => "Lanczos2",
            ScaleMode::Fsr1 => "FSR 1 (EASU + RCAS)",
            ScaleMode::Nis => "NIS (Lanczos + NVSharpen)",
            ScaleMode::SharpBilinear => tr(lang, "Sharp bilinear", "Sharp bilinear", "Bilinear nitido", "Scharfes bilinear"),
            ScaleMode::BicubicCas => tr(lang, "Bicubic + CAS (approx.)", "Bicubic + CAS (approx.)", "Bicubico + CAS (aprox.)", "Bikubisch + CAS (ca.)"),
            ScaleMode::Cas => tr(lang, "CAS (AMD)", "CAS (AMD)", "CAS (AMD)", "CAS (AMD)"),
            ScaleMode::Xbr => tr(lang, "xBR (2D, pixel art)", "xBR (2D, pixel art)", "xBR (2D, pixel art)", "xBR (2D, Pixel-Art)"),
        }
    }

    /// One short sentence that says what the filter does, in the chosen language.
    pub fn help_in(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Fr => self.help(),
            Lang::En => match self {
                ScaleMode::Integer => "Enlarges by equal whole blocks (2x, 3x...), with no blend. Keep the ratio adds black bars if the ratio is not whole. Fill the screen covers the whole screen, with some blocks uneven.",
                ScaleMode::Lanczos => "Blends 16 neighbour pixels with a smooth curve. A good balance between sharp and soft.",
                ScaleMode::Fsr1 => "Spatial filter from AMD, unchanged MIT code, in two passes (EASU then RCAS). Sharp, fast, runs on any card.",
                ScaleMode::Nis => "NVIDIA Image Scaling: Lanczos2 upscale, then edge-adaptive sharpening (NVSharpen, NVIDIA MIT code).",
                ScaleMode::SharpBilinear => "Bilinear whose sharpness comes from pixel weights. Sharp without blur, good for 2D and pixel art.",
                ScaleMode::BicubicCas => "Bicubic interpolation (Catmull-Rom), then contrast-adaptive sharpening, written here. The sharpest, with a light halo.",
                ScaleMode::Cas => "Lanczos2 upscale, then AMD adaptive sharpening (FidelityFX CAS, unchanged MIT code). Sharp, very fast, almost no halo.",
                ScaleMode::Xbr => "For 2D and pixel art: detects edges and rounds the corners of pixels. Flat areas stay sharp, diagonals become smooth.",
            },
            Lang::Es => match self {
                ScaleMode::Integer => "Amplia por bloques enteros iguales (2x, 3x...), sin mezcla. Mantener la proporcion pone barras negras si la proporcion no es entera. Llenar la pantalla ocupa toda la pantalla, con bloques a veces desiguales.",
                ScaleMode::Lanczos => "Mezcla 16 pixeles vecinos con una curva suave. Buen equilibrio entre nitidez y suavidad.",
                ScaleMode::Fsr1 => "Filtro espacial de AMD, codigo MIT sin cambios, en dos pasos (EASU y RCAS). Nitido, rapido, funciona en cualquier tarjeta.",
                ScaleMode::Nis => "NVIDIA Image Scaling: ampliacion Lanczos2 y luego nitidez adaptativa a los bordes (NVSharpen, codigo MIT de NVIDIA).",
                ScaleMode::SharpBilinear => "Bilinear cuya nitidez viene del peso de los pixeles. Nitido sin desenfoque, bueno para 2D y pixel art.",
                ScaleMode::BicubicCas => "Interpolacion bicubica (Catmull-Rom) y luego nitidez adaptativa al contraste, escrita aqui. El mas nitido, con un ligero halo.",
                ScaleMode::Cas => "Ampliacion Lanczos2 y luego nitidez adaptativa de AMD (FidelityFX CAS, codigo MIT sin cambios). Nitido, muy rapido, casi sin halo.",
                ScaleMode::Xbr => "Para 2D y pixel art: detecta bordes y redondea las esquinas de los pixeles. Las zonas lisas siguen nitidas, las diagonales se suavizan.",
            },
            Lang::De => match self {
                ScaleMode::Integer => "Vergroessert in gleichen ganzen Bloecken (2x, 3x...), ohne Mischung. Verhaeltnis halten bringt schwarze Balken, wenn das Verhaeltnis nicht ganzzahlig ist. Bildschirm fuellen fuellt den ganzen Bildschirm, mit teils ungleichen Bloecken.",
                ScaleMode::Lanczos => "Mischt 16 Nachbarpixel mit einer weichen Kurve. Guter Ausgleich zwischen Schaerfe und Weichheit.",
                ScaleMode::Fsr1 => "Spatialer Filter von AMD, unveraenderter MIT-Code, in zwei Durchgaengen (EASU, dann RCAS). Scharf, schnell, laeuft auf jeder Karte.",
                ScaleMode::Nis => "NVIDIA Image Scaling: Lanczos2-Vergroesserung, dann kantenadaptive Schaerfung (NVSharpen, MIT-Code von NVIDIA).",
                ScaleMode::SharpBilinear => "Bilinear, dessen Schaerfe aus den Pixelgewichten kommt. Scharf ohne Unschaerfe, gut fuer 2D und Pixel-Art.",
                ScaleMode::BicubicCas => "Bikubische Interpolation (Catmull-Rom), dann kontrastadaptive Schaerfung, hier geschrieben. Am schaerfsten, mit leichtem Halo.",
                ScaleMode::Cas => "Lanczos2-Vergroesserung, dann adaptive Schaerfung von AMD (FidelityFX CAS, unveraenderter MIT-Code). Scharf, sehr schnell, fast kein Halo.",
                ScaleMode::Xbr => "Fuer 2D und Pixel-Art: erkennt Kanten und rundet die Ecken der Pixel ab. Flaechen bleiben scharf, Diagonalen werden weich.",
            },
        }
    }

    pub fn uses_two_passes(self) -> bool {
        matches!(self, ScaleMode::Fsr1 | ScaleMode::Nis | ScaleMode::Cas)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Virtual key code (VK_*).
    pub key: u32,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            key: 0x53, // S
        }
    }
}

impl Hotkey {
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.alt {
            parts.push("Alt".into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        parts.push(crate::win::key_name(self.key));
        parts.join("+")
    }

    pub fn is_bound(&self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

/// A ready-made set of settings, as a starting point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Performance,
    Amd,
    Nvidia,
    Quality,
    Competitive,
    Small,
    PixelArt,
    Smooth,
    AmdFrameGen,
    NvidiaFrameGen,
}

impl Preset {
    pub const ALL: [Preset; 10] = [
        Preset::Performance,
        Preset::Amd,
        Preset::Nvidia,
        Preset::Quality,
        Preset::Competitive,
        Preset::Small,
        Preset::PixelArt,
        Preset::Smooth,
        Preset::AmdFrameGen,
        Preset::NvidiaFrameGen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Performance => "Performance",
            Preset::Amd => "AMD",
            Preset::Nvidia => "NVIDIA",
            Preset::Quality => "Qualite",
            Preset::Competitive => "Competitif",
            Preset::Small => "Petite carte",
            Preset::PixelArt => "Pixel art",
            Preset::Smooth => "Fluidite",
            Preset::AmdFrameGen => "AMD + images",
            Preset::NvidiaFrameGen => "NVIDIA + images",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Preset::Performance => {
                "Le filtre le plus leger, sans synchronisation verticale. Pour une carte faible ou une haute frequence."
            }
            Preset::Amd => {
                "Affutage CAS d'AMD, accorde avec FreeSync : pas d'attente de l'ecran, panneau des compteurs allume."
            }
            Preset::Nvidia => {
                "Affutage NVSharpen de NVIDIA, avec synchronisation verticale. Bon choix avec G-Sync."
            }
            Preset::Quality => {
                "FSR 1 d'AMD : le meilleur rendu sur une image fixe. Demande un peu plus de calcul."
            }
            Preset::Competitive => {
                "Priorite au temps de reponse : pas de synchronisation, pas d'image ajoutee, compteurs allumes."
            }
            Preset::Small => {
                "Pour une puce graphique integree : un seul passage, reglage doux, pas de compteurs."
            }
            Preset::PixelArt => {
                "Pour la 2D et le pixel art : blocs nets, sans melange ni affutage. Remplit l'ecran. Avec Conserver le ratio, bandes noires si le rapport n'est pas entier."
            }
            Preset::Smooth => {
                "Pour un jeu bloque a 30 images/s : ajoute une image entre deux images et affiche les compteurs."
            }
            Preset::AmdFrameGen => {
                "CAS d'AMD plus generation d'images. Pas de synchronisation verticale, donc pas d'attente de l'ecran : FreeSync suit tout seul."
            }
            Preset::NvidiaFrameGen => {
                "NVSharpen de NVIDIA plus generation d'images, avec synchronisation verticale. Pour une carte NVIDIA avec G-Sync."
            }
        }
    }

    pub fn help_in(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Fr => self.help(),
            Lang::En => match self {
                Preset::Performance => "The lightest filter, with no vertical sync. For a weak card or a high refresh rate.",
                Preset::Amd => "AMD CAS sharpening, matched with FreeSync: no waiting for the screen, counter panel on.",
                Preset::Nvidia => "NVIDIA NVSharpen sharpening, with vertical sync. A good choice with G-Sync.",
                Preset::Quality => "AMD FSR 1: the best picture on a still image. Needs a bit more compute.",
                Preset::Competitive => "Priority to response time: no sync, no added frame, counters on.",
                Preset::Small => "For an integrated graphics chip: one pass, soft setting, no counters.",
                Preset::PixelArt => "For 2D and pixel art: crisp blocks, no blend, no sharpening. Fills the screen. With Keep the ratio, black bars if the ratio is not whole.",
                Preset::Smooth => "For a game locked at 30 frames/s: adds a frame between two frames and shows the counters.",
                Preset::AmdFrameGen => "AMD CAS plus frame generation. No vertical sync, so no waiting for the screen: FreeSync follows by itself.",
                Preset::NvidiaFrameGen => "NVIDIA NVSharpen plus frame generation, with vertical sync. For an NVIDIA card with G-Sync.",
            },
            Lang::Es => match self {
                Preset::Performance => "El filtro mas ligero, sin sincronizacion vertical. Para una tarjeta debil o una frecuencia alta.",
                Preset::Amd => "Nitidez CAS de AMD, acorde con FreeSync: sin espera de la pantalla, panel de contadores encendido.",
                Preset::Nvidia => "Nitidez NVSharpen de NVIDIA, con sincronizacion vertical. Buena opcion con G-Sync.",
                Preset::Quality => "FSR 1 de AMD: la mejor imagen en una imagen fija. Pide un poco mas de calculo.",
                Preset::Competitive => "Prioridad al tiempo de respuesta: sin sincronizacion, sin imagen anadida, contadores encendidos.",
                Preset::Small => "Para un chip grafico integrado: un solo paso, ajuste suave, sin contadores.",
                Preset::PixelArt => "Para 2D y pixel art: bloques nitidos, sin mezcla ni nitidez. Llena la pantalla. Con Mantener la proporcion, barras negras si la proporcion no es entera.",
                Preset::Smooth => "Para un juego bloqueado a 30 imagenes/s: anade una imagen entre dos imagenes y muestra los contadores.",
                Preset::AmdFrameGen => "CAS de AMD mas generacion de imagenes. Sin sincronizacion vertical, asi que sin espera de la pantalla: FreeSync sigue solo.",
                Preset::NvidiaFrameGen => "NVSharpen de NVIDIA mas generacion de imagenes, con sincronizacion vertical. Para una tarjeta NVIDIA con G-Sync.",
            },
            Lang::De => match self {
                Preset::Performance => "Der leichteste Filter, ohne vertikale Synchronisation. Fuer eine schwache Karte oder eine hohe Bildrate.",
                Preset::Amd => "AMD-CAS-Schaerfung, passend zu FreeSync: kein Warten auf den Bildschirm, Zaehlerleiste an.",
                Preset::Nvidia => "NVSharpen-Schaerfung von NVIDIA, mit vertikaler Synchronisation. Gute Wahl mit G-Sync.",
                Preset::Quality => "AMD FSR 1: das beste Bild bei einem Standbild. Braucht etwas mehr Rechenleistung.",
                Preset::Competitive => "Vorrang fuer die Reaktionszeit: keine Synchronisation, kein zusaetzliches Bild, Zaehler an.",
                Preset::Small => "Fuer einen integrierten Grafikchip: ein Durchgang, weiche Einstellung, keine Zaehler.",
                Preset::PixelArt => "Fuer 2D und Pixel-Art: scharfe Bloecke, keine Mischung, keine Schaerfung. Fuellt den Bildschirm. Mit Verhaeltnis halten: schwarze Balken, wenn das Verhaeltnis nicht ganzzahlig ist.",
                Preset::Smooth => "Fuer ein Spiel mit 30 Bildern/s: fuegt ein Bild zwischen zwei Bildern ein und zeigt die Zaehler.",
                Preset::AmdFrameGen => "AMD CAS plus Bilderzeugung. Keine vertikale Synchronisation, also kein Warten auf den Bildschirm: FreeSync folgt von selbst.",
                Preset::NvidiaFrameGen => "NVSharpen von NVIDIA plus Bilderzeugung, mit vertikaler Synchronisation. Fuer eine NVIDIA-Karte mit G-Sync.",
            },
        }
    }

    /// Preset name in the chosen language. The stored name stays in French.
    pub fn label_in(self, lang: Lang) -> &'static str {
        match self {
            Preset::Performance => tr(lang, "Performance", "Performance", "Rendimiento", "Leistung"),
            Preset::Amd => "AMD",
            Preset::Nvidia => "NVIDIA",
            Preset::Quality => tr(lang, "Qualite", "Quality", "Calidad", "Qualitaet"),
            Preset::Competitive => tr(lang, "Competitif", "Competitive", "Competitivo", "Wettkampf"),
            Preset::Small => tr(lang, "Petite carte", "Small card", "Tarjeta pequena", "Kleine Karte"),
            Preset::PixelArt => "Pixel art",
            Preset::Smooth => tr(lang, "Fluidite", "Smoothness", "Fluidez", "Fluessig"),
            Preset::AmdFrameGen => tr(lang, "AMD + images", "AMD + frames", "AMD + imagenes", "AMD + Bilder"),
            Preset::NvidiaFrameGen => tr(lang, "NVIDIA + images", "NVIDIA + frames", "NVIDIA + imagenes", "NVIDIA + Bilder"),
        }
    }

    /// Apply the preset on the current profile. The chosen window, the hotkeys,
    /// the screen and the GPU stay as they are.
    pub fn apply(self, profile: &mut Profile) {
        let (mode, sharpness, vsync, tearing, frame_gen, aspect, stats) = match self {
            Preset::Performance => (
                ScaleMode::SharpBilinear,
                0.20,
                false,
                true,
                false,
                AspectMode::Stretch,
                false,
            ),
            Preset::Amd => (
                ScaleMode::Cas,
                0.45,
                false,
                true,
                false,
                AspectMode::Aspect,
                true,
            ),
            Preset::Nvidia => (
                ScaleMode::Nis,
                0.50,
                true,
                false,
                false,
                AspectMode::Aspect,
                false,
            ),
            Preset::Quality => (
                ScaleMode::Fsr1,
                0.45,
                true,
                false,
                false,
                AspectMode::Aspect,
                false,
            ),
            Preset::Competitive => (
                ScaleMode::Cas,
                0.35,
                false,
                true,
                false,
                AspectMode::Stretch,
                true,
            ),
            Preset::Small => (
                ScaleMode::Lanczos,
                0.25,
                true,
                false,
                false,
                AspectMode::Aspect,
                false,
            ),
            Preset::PixelArt => (
                ScaleMode::Integer,
                0.0,
                true,
                false,
                false,
                AspectMode::Stretch,
                false,
            ),
            Preset::Smooth => (
                ScaleMode::Fsr1,
                0.45,
                true,
                false,
                true,
                AspectMode::Aspect,
                true,
            ),
            Preset::AmdFrameGen => (
                ScaleMode::Cas,
                0.40,
                false,
                true,
                true,
                AspectMode::Aspect,
                true,
            ),
            Preset::NvidiaFrameGen => (
                ScaleMode::Nis,
                0.50,
                true,
                false,
                true,
                AspectMode::Aspect,
                false,
            ),
        };
        profile.mode = mode;
        profile.sharpness = sharpness;
        profile.vsync = vsync;
        profile.allow_tearing = tearing;
        profile.frame_gen = frame_gen;
        profile.aspect = aspect;
        profile.show_stats = stats;
        profile.topmost = true;
        profile.preset = Some(self.label().to_string());
    }
}

/// A set of settings the user saved under a name, to switch back to it later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPreset {
    pub name: String,
    /// The picture settings only: the game, the hotkeys and the screen stay
    /// with the current profile.
    pub profile: Profile,
}

impl CustomPreset {
    /// Put the saved picture settings on the current profile. The game name,
    /// the hotkeys and the shortcuts keep their current value.
    pub fn apply(&self, profile: &mut Profile) {
        let exe = profile.exe.clone();
        let hotkeys = HotkeySet::of(profile);
        let preset = self.name.clone();
        *profile = self.profile.clone();
        profile.exe = exe;
        hotkeys.put(profile);
        profile.preset = Some(preset);
    }
}

/// The five shortcuts of a profile, to save and put back in one go.
#[derive(Clone, Debug, PartialEq)]
pub struct HotkeySet {
    toggle_scale: Hotkey,
    toggle_borderless: Hotkey,
    cycle_mode: Hotkey,
    toggle_stats: Hotkey,
    cycle_preset: Hotkey,
}

impl HotkeySet {
    pub fn of(profile: &Profile) -> Self {
        Self {
            toggle_scale: profile.toggle_scale.clone(),
            toggle_borderless: profile.toggle_borderless.clone(),
            cycle_mode: profile.cycle_mode.clone(),
            toggle_stats: profile.toggle_stats.clone(),
            cycle_preset: profile.cycle_preset.clone(),
        }
    }

    pub fn put(&self, profile: &mut Profile) {
        profile.toggle_scale = self.toggle_scale.clone();
        profile.toggle_borderless = self.toggle_borderless.clone();
        profile.cycle_mode = self.cycle_mode.clone();
        profile.toggle_stats = self.toggle_stats.clone();
        profile.cycle_preset = self.cycle_preset.clone();
    }
}

/// One preset of the list: a ready-made one, or a saved one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetChoice {
    Builtin(Preset),
    /// Position in Settings::presets.
    Saved(usize),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Lower case file name of the game executable, for example "game.exe".
    pub exe: String,
    pub mode: ScaleMode,
    pub sharpness: f32,
    pub borderless: bool,
    pub topmost: bool,
    pub vsync: bool,
    /// Generate one intermediate frame between two captured frames.
    pub frame_gen: bool,
    pub aspect: AspectMode,
    /// Index of the monitor used for the output, -1 means the monitor of the game.
    pub output_monitor: i32,
    /// Present with tearing allowed, when vertical sync is off.
    pub allow_tearing: bool,
    /// Index of the GPU used for the scaling, -1 means the default GPU.
    pub adapter: i32,
    pub toggle_scale: Hotkey,
    pub toggle_borderless: Hotkey,
    pub cycle_mode: Hotkey,
    pub toggle_stats: Hotkey,
    /// Pass to the next preset, ready-made or saved.
    pub cycle_preset: Hotkey,
    /// Name of the preset applied last, when the settings come from one.
    pub preset: Option<String>,
    /// Show the small counter window over the game.
    pub show_stats: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            exe: String::new(),
            mode: ScaleMode::Fsr1,
            sharpness: 0.35,
            borderless: false,
            topmost: true,
            vsync: true,
            frame_gen: false,
            aspect: AspectMode::Aspect,
            output_monitor: -1,
            allow_tearing: false,
            adapter: -1,
            toggle_scale: Hotkey::default(),
            toggle_borderless: Hotkey {
                key: 0x42, // B
                ..Hotkey::default()
            },
            cycle_mode: Hotkey {
                key: 0x46, // F
                ..Hotkey::default()
            },
            toggle_stats: Hotkey {
                key: 0x4F, // O
                ..Hotkey::default()
            },
            cycle_preset: Hotkey {
                key: 0x50, // P
                ..Hotkey::default()
            },
            preset: None,
            show_stats: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    /// Presets saved by the user, shown after the ready-made ones.
    pub presets: Vec<CustomPreset>,
    /// Name of the executable chosen last time, to select it again at start.
    pub last_exe: Option<String>,
    /// Preset applied last, ready-made or saved. A game without a saved
    /// profile starts with it, so a named setting comes back after a restart.
    pub last_preset: Option<String>,
    /// Start the processing by itself when the game window is in front.
    pub auto_start: bool,
    /// Language of the interface.
    pub language: Lang,
}

/// Name of a preset to show: built-in names follow the language, saved names stay as typed.
pub fn preset_display(name: &str, lang: Lang) -> String {
    Preset::ALL
        .iter()
        .find(|p| p.label().eq_ignore_ascii_case(name))
        .map(|p| p.label_in(lang).to_string())
        .unwrap_or_else(|| name.to_string())
}

impl Settings {
    pub fn find(&self, exe: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.exe.eq_ignore_ascii_case(exe))
    }

    pub fn find_mut(&mut self, exe: &str) -> Option<&mut Profile> {
        self.profiles
            .iter_mut()
            .find(|p| p.exe.eq_ignore_ascii_case(exe))
    }

    /// Insert or replace the profile of the same executable name.
    pub fn upsert(&mut self, profile: Profile) {
        if let Some(slot) = self.find_mut(&profile.exe) {
            *slot = profile;
        } else {
            self.profiles.push(profile);
            self.profiles.sort_by(|a, b| a.exe.cmp(&b.exe));
        }
    }

    pub fn remove(&mut self, exe: &str) {
        self.profiles.retain(|p| !p.exe.eq_ignore_ascii_case(exe));
    }

    /// Every preset of the list: the ready-made ones first, then the saved ones.
    pub fn preset_choices(&self) -> Vec<PresetChoice> {
        let mut choices: Vec<PresetChoice> = Preset::ALL
            .iter()
            .map(|p| PresetChoice::Builtin(*p))
            .collect();
        for index in 0..self.presets.len() {
            choices.push(PresetChoice::Saved(index));
        }
        choices
    }

    pub fn preset_name(&self, choice: &PresetChoice) -> String {
        match choice {
            PresetChoice::Builtin(preset) => preset.label().to_string(),
            PresetChoice::Saved(index) => self
                .presets
                .get(*index)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
        }
    }

    /// Apply one preset of the list on the current profile.
    pub fn apply_preset(&self, choice: &PresetChoice, profile: &mut Profile) {
        match choice {
            PresetChoice::Builtin(preset) => {
                preset.apply(profile);
                profile.preset = Some(preset.label().to_string());
            }
            PresetChoice::Saved(index) => {
                if let Some(saved) = self.presets.get(*index) {
                    saved.apply(profile);
                }
            }
        }
    }

    /// Find a preset by name, saved ones first so a saved name always wins.
    pub fn find_preset(&self, name: &str) -> Option<PresetChoice> {
        if let Some(index) = self
            .presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
        {
            return Some(PresetChoice::Saved(index));
        }
        Preset::ALL
            .iter()
            .find(|p| p.label().eq_ignore_ascii_case(name))
            .copied()
            .map(PresetChoice::Builtin)
    }

    /// Add a preset, or replace the one with the same name.
    pub fn upsert_preset(&mut self, name: &str, profile: &Profile) {
        let saved = CustomPreset {
            name: name.to_string(),
            profile: profile.clone(),
        };
        match self
            .presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
        {
            Some(index) => self.presets[index] = saved,
            None => self.presets.push(saved),
        }
    }

    pub fn remove_preset(&mut self, name: &str) {
        self.presets.retain(|p| !p.name.eq_ignore_ascii_case(name));
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("FrameScale")
}

pub fn settings_file() -> PathBuf {
    data_dir().join("profiles.json")
}

pub fn log_file() -> PathBuf {
    data_dir().join("log.txt")
}

pub fn load() -> Settings {
    let path = settings_file();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut settings: Settings = serde_json::from_str(&text).unwrap_or_else(|err| {
                log(&format!("profiles.json illisible ({err}), profils ignores"));
                Settings::default()
            });
            if migrate_pixel_art(&mut settings) {
                if let Err(err) = save(&settings) {
                    log(&format!("profils migres non enregistres : {err:#}"));
                }
            }
            settings
        }
        Err(_) => Settings::default(),
    }
}

/// Before 2.0.7 the Pixel art preset kept whole blocks with black bars when the
/// game window did not divide the screen. A profile saved with that preset
/// moves to "Fill the screen", so the picture fills the screen right after the
/// update without picking the preset again. A saved preset with the same name
/// wins, so nothing moves in that case.
pub(crate) fn migrate_pixel_art(settings: &mut Settings) -> bool {
    let pixel_art = Preset::PixelArt.label();
    if settings
        .presets
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(pixel_art))
    {
        return false;
    }
    let mut changed = false;
    for profile in &mut settings.profiles {
        let named = profile
            .preset
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(pixel_art));
        if named && profile.mode == ScaleMode::Integer && profile.aspect == AspectMode::Aspect {
            profile.aspect = AspectMode::Stretch;
            changed = true;
        }
    }
    changed
}

pub fn save(settings: &Settings) -> Result<()> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creation de {}", dir.display()))?;
    let path = settings_file();
    let text = serde_json::to_string_pretty(settings)?;
    // Write a copy first, then replace it: a crash during the write must not
    // leave a cut profiles.json behind.
    let temp = dir.join("profiles.json.tmp");
    std::fs::write(&temp, text).with_context(|| format!("ecriture de {}", temp.display()))?;
    if let Err(err) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        return Err(err).with_context(|| format!("remplacement de {}", path.display()));
    }
    Ok(())
}

/// Append one line to %APPDATA%\FrameScale\log.txt.
pub fn log(msg: &str) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("log.txt");
    let line = format!("{}\n", msg);
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}
