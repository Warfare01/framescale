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
