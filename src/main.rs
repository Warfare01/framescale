#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adlx;
mod capture;
mod d3d;
mod demo;
mod engine;
mod hotkeys;
mod lang;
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
    lang::set_current(settings::load().language);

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

    // Demonstration without a game: a moving test picture, scaled by the
    // overlay, with the counters panel on top.
    if std::env::args().any(|arg| arg == "--demo") {
        return demo::run().map_err(|err| {
            eprintln!("demonstration impossible : {err:#}");
            eframe::Error::AppCreation(Box::new(std::io::Error::other(err.to_string())))
        });
    }

    // One copy only: two overlays on the same game fight each other.
    let _single_instance = match unsafe { CreateMutexW(None, true, w!("FrameScale_SingleInstance")) } {
        Ok(handle) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                settings::log("deuxieme instance refusee");
                win::alert(lang::tr(
                    lang::current(),
                    "FrameScale est deja ouvert. Regarde la zone de notification, a cote de l'heure.",
                    "FrameScale is already open. Look at the notification area, next to the clock.",
                    "FrameScale ya esta abierto. Mira el area de notificacion, junto al reloj.",
                    "FrameScale ist bereits offen. Schau im Infobereich neben der Uhr.",
                ));
                return Ok(());
            }
            Some(handle)
        }
        Err(_) => None,
    };

    // The logo goes on the title bar and the taskbar, in place of the plain
    // default picture of the window library.
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FrameScale")
        .with_inner_size([760.0, 640.0])
        .with_min_inner_size([640.0, 480.0]);
    if let Some((rgba, width, height)) = win::icon_rgba(64) {
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width,
            height,
        });
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "FrameScale",
        options,
        Box::new(|cc| Ok(Box::new(ui::FrameScaleApp::new(cc)))),
    )
}
