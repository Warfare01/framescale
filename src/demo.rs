// Demonstration without a game: a small window with a moving picture, and the
// overlay on top of it. Run with: framescale.exe --demo
//
// It shows what the filters do and what the game panel looks like, before you
// pick a real game window.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, Result};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, SetBkMode, SetTextColor, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_MODERN, FIXED_PITCH, HGDIOBJ, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, HMENU,
    PeekMessageW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage, UnregisterClassW,
    MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WM_CHAR, WM_DESTROY, WM_KEYDOWN, WM_PAINT, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

use crate::overlay::Overlay;
use crate::settings::{self, Profile};
use crate::win::{self, WinHandle};

/// Picture counter, so the bars move from one paint to the next.
static PHASE: AtomicU32 = AtomicU32::new(0);
static LABEL: Mutex<Option<String>> = Mutex::new(None);

unsafe extern "system" fn demo_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                paint(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_CHAR => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Dark blue window, a moving checker strip and a few sharp edges. The strip
/// shows the frame rate, the edges show the sharpening.
unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rc = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let width = rc.right - rc.left;
    let height = rc.bottom - rc.top;

    let paper = unsafe { CreateSolidBrush(COLORREF(0x0014_1010)) };
    unsafe {
        FillRect(hdc, &rc, paper);
        let _ = DeleteObject(HGDIOBJ(paper.0));
        let _ = SetBkMode(hdc, TRANSPARENT);
    }

    let phase = PHASE.fetch_add(4, Ordering::Relaxed) % 64;
    let block = 16;
    let band_top = height * 2 / 3;
    let light = unsafe { CreateSolidBrush(COLORREF(0x00F0_C040)) };
    let dark = unsafe { CreateSolidBrush(COLORREF(0x0040_7020)) };
    let mut x = -(phase as i32);
    let mut index = 0;
    while x < width {
        let brush = if index % 2 == 0 { light } else { dark };
        let square = windows::Win32::Foundation::RECT {
            left: x,
            top: band_top,
            right: x + block,
            bottom: band_top + 48,
        };
        unsafe {
            FillRect(hdc, &square, brush);
        }
        x += block;
        index += 1;
    }
    unsafe {
        let _ = DeleteObject(HGDIOBJ(light.0));
        let _ = DeleteObject(HGDIOBJ(dark.0));
    }

    // Thin white bars: they blur when the filter is soft, and stay clean when
    // the filter sharpens.
    let white = unsafe { CreateSolidBrush(COLORREF(0x00F0_F0F0)) };
    for i in 0..8 {
        let left = 40 + i * (width / 10).max(24);
        let line = windows::Win32::Foundation::RECT {
            left,
            top: 30,
            right: left + 2,
            bottom: 30 + (height / 3).max(40),
        };
        unsafe {
            FillRect(hdc, &line, white);
        }
    }
    unsafe {
        let _ = DeleteObject(HGDIOBJ(white.0));
    }

    let text = LABEL
        .lock()
        .ok()
        .and_then(|label| label.clone())
        .unwrap_or_default();
    let font = unsafe {
        CreateFontW(
            -22,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY.0 as u32,
            (FIXED_PITCH.0 | FF_MODERN.0) as u32,
            w!("Consolas"),
        )
    };
    if !font.is_invalid() {
        let old = unsafe { windows::Win32::Graphics::Gdi::SelectObject(hdc, HGDIOBJ(font.0)) };
        unsafe {
            SetTextColor(hdc, COLORREF(0x00E0_D0C0));
        }
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let mut area = windows::Win32::Foundation::RECT {
            left: 20,
            top: rc.top + 36,
            right: width - 20,
            bottom: rc.top + 90,
        };
        unsafe {
            DrawTextW(hdc, &mut wide, &mut area, DT_CENTER | DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER);
            windows::Win32::Graphics::Gdi::SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(font.0));
            let _ = EndPaint(hwnd, &ps);
        }
    } else {
        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
    }
}

fn profile_for_demo() -> Profile {
    let settings = settings::load();
    let mut profile = settings
        .last_exe
        .as_ref()
        .and_then(|exe| settings.find(exe))
        .cloned()
        .unwrap_or_default();
    // A game without a saved profile starts on the preset used last time.
    if profile.preset.is_none() {
        if let Some(name) = settings.last_preset.clone() {
            if let Some(choice) = settings.find_preset(&name) {
                settings.apply_preset(&choice, &mut profile);
            }
        }
    }
    // The demo wants its panel visible, on the game's own monitor.
    profile.show_stats = true;
    profile.borderless = false;
    profile.topmost = false;
    profile.output_monitor = -1;
    profile
}

pub fn run() -> Result<()> {
    win::set_dpi_aware();
    let profile = profile_for_demo();
    if let Ok(mut label) = LABEL.lock() {
        *label = Some(format!(
            "DEMO · {} · {}x{} · Echap pour fermer",
            profile.mode.label(),
            profile.sharpness,
            if profile.frame_gen { "+1 image" } else { "sans image ajoutee" }
        ));
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleDemo");
    let class = WNDCLASSW {
        lpfnWndProc: Some(demo_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            w!("FrameScale demo"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            80,
            80,
            640,
            400,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(hinstance.0),
            None,
        )
    }
    .map_err(|e| anyhow!("fenetre de demonstration impossible : {e}"))?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    let overlay = Overlay::start(WinHandle(hwnd.0 as isize), profile).ok();

    let mut msg = MSG::default();
    let mut stopped = false;
    while !stopped {
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    stopped = true;
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if stopped {
            break;
        }
        if overlay.as_ref().map(|o| !o.is_running()).unwrap_or(true) {
            break;
        }
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
        std::thread::sleep(Duration::from_millis(16));
    }

    if let Some(mut overlay) = overlay {
        overlay.stop();
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    if let Ok(mut label) = LABEL.lock() {
        *label = None;
    }
    Ok(())
}

