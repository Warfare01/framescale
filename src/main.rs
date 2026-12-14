#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adlx;
mod capture;
mod d3d;
mod engine;
mod hotkeys;
mod overlay;
mod selftest;
mod settings;
mod ui;
mod win;

use eframe::egui;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn main() -> eframe::Result<()> {
    win::set_dpi_aware();

    std::panic::set_hook(Box::new(|info| {
        settings::log(&format!("panic: {info}"));
    }));

    if std::env::args().any(|arg| arg == "--selftest") {
        match selftest::run() {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("test echoue : {err:#}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    // One copy only: two overlays on the same game fight each other.
    let _single_instance = match unsafe { CreateMutexW(None, true, w!("FrameScale_SingleInstance")) } {
        Ok(handle) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                settings::log("deuxieme instance refusee");
                win::alert("FrameScale est deja ouvert. Regarde la barre des taches.");
                return Ok(());
            }
            Some(handle)
        }
        Err(_) => None,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FrameScale")
            .with_inner_size([760.0, 640.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "FrameScale",
        options,
        Box::new(|cc| Ok(Box::new(ui::FrameScaleApp::new(cc)))),
    )
}
