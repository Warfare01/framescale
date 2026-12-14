// Settings and per-game profiles.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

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
}

impl ScaleMode {
    pub const ALL: [ScaleMode; 7] = [
        ScaleMode::Integer,
        ScaleMode::Lanczos,
        ScaleMode::Fsr1,
        ScaleMode::Nis,
        ScaleMode::SharpBilinear,
        ScaleMode::BicubicCas,
        ScaleMode::Cas,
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
        }
    }

    /// One short sentence that says what the filter does, shown in the help.
    pub fn help(self) -> &'static str {
        match self {
            ScaleMode::Integer => {
                "Agrandit par blocs entiers, sans melange. Pixels nets et durs. Bandes noires si le rapport n'est pas entier."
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
        }
    }

    pub fn needs_sharpness(self) -> bool {
        !matches!(self, ScaleMode::Integer)
    }

    /// The integer filter keeps its own integer ratio and ignores the aspect mode.
    pub fn uses_aspect_mode(self) -> bool {
        !matches!(self, ScaleMode::Integer)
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
                "Pour la 2D et le pixel art : blocs entiers, aucun melange, aucun affutage."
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
                AspectMode::Aspect,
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
    }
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
            show_stats: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    /// Name of the executable chosen last time, to select it again at start.
    pub last_exe: Option<String>,
    /// Start the processing by itself when the game window is in front.
    pub auto_start: bool,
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
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|err| {
            log(&format!("profiles.json illisible ({err}), profils ignores"));
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

pub fn save(settings: &Settings) -> Result<()> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creation de {}", dir.display()))?;
    let path = settings_file();
    let text = serde_json::to_string_pretty(settings)?;
    std::fs::write(&path, text).with_context(|| format!("ecriture de {}", path.display()))?;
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
