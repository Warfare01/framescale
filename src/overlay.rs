// The borderless window that shows the upscaled picture.
// It runs on its own thread with its own D3D11 device and swap chain.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11RenderTargetView, ID3D11Resource, ID3D11ShaderResourceView,
    ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetDC, GetPixel, InvalidateRect, Polygon, Polyline, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, SetWindowRgn, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_TOP, FF_MODERN, FIXED_PITCH,
    HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::capture::WindowCapture;
use crate::d3d::{Device, DrawRequest, Presenter, Scaler};
use crate::lang::{self, tr, Lang};
use crate::settings::Profile;
use crate::win::{self, WinHandle};

/// The counters read the timestamps of the frames themselves, over the last
/// second. Nothing is guessed from the screen refresh rate.
const RATE_WINDOW: Duration = Duration::from_millis(500);

/// Size of the counter panel, in pixels.
const PANEL_W: i32 = 424;
const PANEL_H: i32 = 268;

/// Colours of the panel, in COLORREF order (0x00BBGGRR), the same family as
/// the settings window.
const PANEL_BG: u32 = 0x0018_120E; // #0E1218
const PANEL_MINT: u32 = 0x00B7_E76E; // #6EE7B7
const PANEL_TEXT: u32 = 0x00F3_EDE8; // #E8EDF3
const PANEL_LABEL: u32 = 0x00B2_A196; // #96A1B2
const PANEL_EDGE: u32 = 0x0037_2C25; // #252C37
const PANEL_CHART: u32 = 0x0033_2B18; // #182B33

/// Frames per second from a count of frames and the time they really took.
pub fn fps_from_gaps(frames: usize, span_secs: f32) -> f32 {
    if frames < 2 || span_secs <= 0.0 {
        0.0
    } else {
        (frames - 1) as f32 / span_secs
    }
}

/// Frames per second from the timestamps of the frames themselves. A queue
/// whose newest frame is old reads 0: a stopped game must show 0, not the
/// figure it had a moment ago.
fn rate(times: &VecDeque<Instant>) -> f32 {
    match (times.front(), times.back()) {
        (Some(first), Some(last)) => {
            if last.elapsed() > Duration::from_millis(500) {
                return 0.0;
            }
            fps_from_gaps(times.len(), last.duration_since(*first).as_secs_f32())
        }
        _ => 0.0,
    }
}

fn trim(times: &mut VecDeque<Instant>, keep: Duration) {
    let now = Instant::now();
    while let Some(front) = times.front() {
        if now.duration_since(*front) > keep {
            times.pop_front();
        } else {
            break;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OverlayStatus {
    pub running: bool,
    pub src_size: (u32, u32),
    pub dst_size: (u32, u32),
    /// Size of the picture area inside the overlay, without black bars.
    pub view_size: (u32, u32),
    pub fps: f32,
    /// Frames caught from the game per second.
    pub base_fps: f32,
    /// Generated frames per second.
    pub generated_fps: f32,
    /// Real time between two shown frames, in milliseconds.
    pub frame_ms: f32,
    pub frames: u64,
    pub generated: u64,
    /// Refresh rate of the output monitor, 0 when unknown.
    pub hz: u32,
    /// True when one generated frame is added between two captures.
    pub doubling: bool,
    pub error: Option<String>,
}

pub struct Overlay {
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Profile>>,
    status: Arc<Mutex<OverlayStatus>>,
    window: Arc<AtomicIsize>,
    join: Option<JoinHandle<()>>,
}

impl Overlay {
    pub fn start(target: WinHandle, profile: Profile) -> Result<Self> {
        if !target.is_valid() {
            return Err(anyhow!("la fenetre cible a ete fermee"));
        }
        let rect = if profile.output_monitor >= 0 {
            win::monitor_rect_at(profile.output_monitor)
                .or_else(|| win::monitor_rect(target))
                .ok_or_else(|| anyhow!("moniteur de sortie introuvable"))?
        } else {
            win::monitor_rect(target).ok_or_else(|| anyhow!("moniteur introuvable"))?
        };

        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(Mutex::new(profile.clone()));
        let status = Arc::new(Mutex::new(OverlayStatus {
            running: true,
            ..Default::default()
        }));
        let window = Arc::new(AtomicIsize::new(0));

        let thread_stop = stop.clone();
        let thread_live = live.clone();
        let thread_status = status.clone();
        let thread_window = window.clone();

        let join = std::thread::Builder::new()
            .name("framescale-overlay".into())
            .spawn(move || {
                let result = run(
                    target,
                    rect,
                    thread_stop.clone(),
                    thread_live,
                    thread_status.clone(),
                    thread_window,
                );
                let mut st = thread_status.lock().expect("status");
                st.running = false;
                if let Err(err) = result {
                    crate::settings::log(&format!("overlay : {err:#}"));
                    st.error = Some(format!("{err:#}"));
                }
            })?;

        Ok(Self {
            stop,
            live,
            status,
            window,
            join: Some(join),
        })
    }

    pub fn set_profile(&self, profile: Profile) {
        if let Ok(mut live) = self.live.lock() {
            *live = profile;
        }
    }

    pub fn status(&self) -> OverlayStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn window(&self) -> Option<WinHandle> {
        let raw = self.window.load(Ordering::SeqCst);
        (raw != 0).then_some(WinHandle(raw))
    }

    pub fn stop(&mut self) {
        // Hide the picture first. If the drawing thread is busy, the wait for it
        // below could last; the user must get the desktop back at once.
        if let Some(window) = self.window() {
            unsafe {
                let _ = ShowWindow(window.hwnd(), SW_HIDE);
            }
        }
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.join.is_some() && self.status().running
    }
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Textures used to build one generated frame from the last two captures.
struct PairBuffers {
    size: (u32, u32),
    previous: ID3D11Texture2D,
    previous_srv: ID3D11ShaderResourceView,
    blend_rtv: ID3D11RenderTargetView,
    blend_srv: ID3D11ShaderResourceView,
}

impl PairBuffers {
    fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };

        let make = |with_rtv: bool| -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView, Option<ID3D11RenderTargetView>)> {
            let mut texture: Option<ID3D11Texture2D> = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
            let texture = texture.ok_or_else(|| anyhow!("texture de generation non creee"))?;
            let resource: ID3D11Resource = texture.cast()?;
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            unsafe {
                device.CreateShaderResourceView(&resource, None, Some(&mut srv))?;
                if with_rtv {
                    device.CreateRenderTargetView(&resource, None, Some(&mut rtv))?;
                }
            }
            Ok((
                texture,
                srv.ok_or_else(|| anyhow!("vue de ressource non creee"))?,
                rtv,
            ))
        };

        let (previous, previous_srv, _) = make(false)?;
        let (_blend, blend_srv, blend_rtv) = make(true)?;
        Ok(Self {
            size,
            previous,
            previous_srv,
            blend_rtv: blend_rtv.ok_or_else(|| anyhow!("vue de rendu non creee"))?,
            blend_srv,
        })
    }
}

/// Put one of our windows at the front of the always-on-top band without
/// taking the focus.
fn raise_topmost(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Labels of the four counter rows, in the chosen language.
fn row_labels(lang: Lang) -> [(String, String); 4] {
    [
        (
            tr(lang, "JEU", "GAME", "JUEGO", "SPIEL").to_string(),
            String::new(),
        ),
        (
            tr(lang, "GENEREES", "GENERATED", "GENERADAS", "ERZEUGT").to_string(),
            String::new(),
        ),
        (
            tr(lang, "ECRAN", "SCREEN", "PANTALLA", "BILDSCHIRM").to_string(),
            String::new(),
        ),
        (
            tr(lang, "MINI 10 S", "MIN 10 S", "MIN 10 S", "MIN 10 S").to_string(),
            String::new(),
        ),
    ]
}

/// What the in-game panel shows. It lives in a static because the window
/// procedure paints it, and the overlay thread fills it.
struct HudData {
    fps: f32,
    frame_ms: f32,
    rows: [(String, String); 4],
    footer: String,
    history: Vec<f32>,
    /// Preset in use, shown on the right of the header.
    preset: String,
}

/// What the panel shows at one moment.
struct PanelMetrics {
    base: f32,
    generated: f32,
    total: f32,
    frame_ms: f32,
    hz: u32,
    /// Lowest game rate over the last ten seconds. Zero when there is none yet.
    min_base: f32,
    preset: String,
    footer: String,
}

static HUD: Mutex<Option<HudData>> = Mutex::new(None);
static STATS_BIG_FONT: Mutex<Option<isize>> = Mutex::new(None);
static STATS_FONT: Mutex<Option<isize>> = Mutex::new(None);
static STATS_FONT_SMALL: Mutex<Option<isize>> = Mutex::new(None);

unsafe extern "system" fn stats_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = windows::Win32::Foundation::RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let mem = CreateCompatibleDC(hdc);
                let bitmap = CreateCompatibleBitmap(hdc, rc.right.max(1), rc.bottom.max(1));
                let old = SelectObject(mem, HGDIOBJ(bitmap.0));
                let brush = CreateSolidBrush(COLORREF(PANEL_BG));
                FillRect(mem, &rc, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                let _ = SetBkMode(mem, TRANSPARENT);

                // Mint mark at the top left, like the header of a metrics
                // overlay.
                let accent = CreateSolidBrush(COLORREF(PANEL_MINT));
                let mark = windows::Win32::Foundation::RECT {
                    left: 20,
                    top: 18,
                    right: 30,
                    bottom: 28,
                };
                FillRect(mem, &mark, accent);
                let _ = DeleteObject(HGDIOBJ(accent.0));

                let font_big = STATS_BIG_FONT.lock().ok().and_then(|f| *f);
                let font_value = STATS_FONT.lock().ok().and_then(|f| *f);
                let font_small = STATS_FONT_SMALL.lock().ok().and_then(|f| *f);
                let pick = |font: Option<isize>| {
                    if let Some(font) = font {
                        let font = windows::Win32::Graphics::Gdi::HFONT(font as *mut c_void);
                        SelectObject(mem, HGDIOBJ(font.0));
                    }
                };
                let draw_with = |text: &str, left: i32, top: i32, right: i32, bottom: i32, flags: DRAW_TEXT_FORMAT| {
                    let mut wide: Vec<u16> = text.encode_utf16().collect();
                    wide.push(0);
                    let mut area = windows::Win32::Foundation::RECT {
                        left,
                        top,
                        right,
                        bottom,
                    };
                    DrawTextW(mem, &mut wide, &mut area, flags);
                };
                let draw = |text: &str, left: i32, top: i32, right: i32, bottom: i32| {
                    draw_with(text, left, top, right, bottom, DT_LEFT | DT_TOP | DT_NOPREFIX);
                };
                // Numbers sit on the right edge, so they are easy to read.
                let draw_value = |text: &str, left: i32, top: i32, right: i32, bottom: i32| {
                    draw_with(text, left, top, right, bottom, DT_RIGHT | DT_TOP | DT_NOPREFIX);
                };

                // Header: name on the left, preset in use on the right.
                let hud = HUD.lock().ok().and_then(|slot| {
                    slot.as_ref().map(|hud| {
                        (
                            hud.fps,
                            hud.frame_ms,
                            hud.rows.clone(),
                            hud.footer.clone(),
                            hud.history.clone(),
                            hud.preset.clone(),
                        )
                    })
                });
                let (fps, frame_ms, rows, footer, history, preset) = hud.unwrap_or_else(|| {
                    (
                        0.0,
                        0.0,
                        row_labels(lang::current()),
                        String::new(),
                        Vec::new(),
                        String::new(),
                    )
                });

                pick(font_small);
                let _ = SetTextColor(mem, COLORREF(PANEL_LABEL));
                draw("FRAMESCALE", 40, 15, 200, 33);
                draw_value(&preset, 200, 15, rc.right - 20, 33);

                // Two big numbers, as on a metrics overlay.
                pick(font_small);
                let _ = SetTextColor(mem, COLORREF(PANEL_LABEL));
                draw("IMAGES / S", 20, 46, 210, 62);
                draw_value("TEMPS / IMAGE", 220, 46, rc.right - 20, 62);
                pick(font_big);
                let _ = SetTextColor(mem, COLORREF(PANEL_TEXT));
                draw(&format!("{fps:.0}"), 18, 58, 200, 106);
                pick(font_value);
                let _ = SetTextColor(mem, COLORREF(PANEL_TEXT));
                draw_value(&format!("{frame_ms:.1} ms"), 220, 64, rc.right - 20, 100);

                // Frame rate graph: filled area, then a clear line on top.
                let left = 20.0f32;
                let right = (rc.right - 20) as f32;
                let top = 116.0f32;
                let bottom = 186.0f32;
                let peak = history.iter().cloned().fold(1.0f32, f32::max).max(30.0);
                if history.len() > 1 {
                    let step = (right - left) / (history.len() - 1) as f32;
                    let line: Vec<windows::Win32::Foundation::POINT> = history
                        .iter()
                        .enumerate()
                        .map(|(i, value)| {
                            let x = left + step * i as f32;
                            let y = bottom - (value / peak).clamp(0.0, 1.0) * (bottom - top);
                            windows::Win32::Foundation::POINT {
                                x: x as i32,
                                y: y as i32,
                            }
                        })
                        .collect();
                    let mut area = line.clone();
                    area.push(windows::Win32::Foundation::POINT {
                        x: right as i32,
                        y: bottom as i32,
                    });
                    area.push(windows::Win32::Foundation::POINT {
                        x: left as i32,
                        y: bottom as i32,
                    });
                    let fill_pen = CreatePen(PS_SOLID, 1, COLORREF(PANEL_CHART));
                    let fill = CreateSolidBrush(COLORREF(PANEL_CHART));
                    let old_pen = SelectObject(mem, HGDIOBJ(fill_pen.0));
                    let old_brush = SelectObject(mem, HGDIOBJ(fill.0));
                    let _ = Polygon(mem, &area);
                    SelectObject(mem, old_brush);
                    SelectObject(mem, old_pen);
                    let _ = DeleteObject(HGDIOBJ(fill.0));
                    let _ = DeleteObject(HGDIOBJ(fill_pen.0));
                    let pen = CreatePen(PS_SOLID, 2, COLORREF(PANEL_MINT));
                    let old_pen = SelectObject(mem, HGDIOBJ(pen.0));
                    let _ = Polyline(mem, &line);
                    SelectObject(mem, old_pen);
                    let _ = DeleteObject(HGDIOBJ(pen.0));
                }
                let rule = CreateSolidBrush(COLORREF(PANEL_EDGE));
                let base = windows::Win32::Foundation::RECT {
                    left: 20,
                    top: bottom as i32,
                    right: rc.right - 20,
                    bottom: bottom as i32 + 1,
                };
                FillRect(mem, &base, rule);
                let _ = DeleteObject(HGDIOBJ(rule.0));

                // Four figures under the graph.
                for (i, (label, value)) in rows.iter().enumerate() {
                    let x = 20 + i as i32 * 96;
                    pick(font_small);
                    let _ = SetTextColor(mem, COLORREF(PANEL_LABEL));
                    draw(label, x, 196, x + 92, 214);
                    pick(font_value);
                    let _ = SetTextColor(mem, COLORREF(PANEL_TEXT));
                    draw(value, x, 210, x + 92, 234);
                }
                pick(font_small);
                let _ = SetTextColor(mem, COLORREF(PANEL_LABEL));
                draw(&footer, 20, 240, rc.right - 20, 258);

                let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(mem);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Small dark window over the game: game frames, generated frames, total.
struct StatsWindow {
    hwnd: HWND,
    visible: bool,
}

impl StatsWindow {
    fn create(monitor: windows::Win32::Foundation::RECT) -> Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None) }?;
        let class_name = w!("FrameScaleStats");
        let class = WNDCLASSW {
            lpfnWndProc: Some(stats_proc),
            hInstance: HINSTANCE(hinstance.0),
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };

        let make_font = |height: i32, weight: i32| unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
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
        if let Ok(mut slot) = STATS_BIG_FONT.lock() {
            *slot = Some(make_font(-36, 700).0 as isize);
        }
        if let Ok(mut slot) = STATS_FONT.lock() {
            *slot = Some(make_font(-17, 600).0 as isize);
        }
        if let Ok(mut slot) = STATS_FONT_SMALL.lock() {
            *slot = Some(make_font(-13, 500).0 as isize);
        }

        // Top right of the screen, where a metrics overlay usually sits.
        let x = (monitor.right - PANEL_W - 24).max(monitor.left + 8);
        let y = monitor.top + 24;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                class_name,
                w!("FrameScale stats"),
                WS_POPUP,
                x,
                y,
                PANEL_W,
                PANEL_H,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(hinstance.0),
                None,
            )
        }
        .map_err(|e| anyhow!("fenetre des compteurs impossible : {e}"))?;

        unsafe {
            // Full alpha, like the picture window: only the hits pass through.
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }

        // Rounded corners, like the cards of the main window. The system owns
        // the region after this call.
        let region = unsafe { CreateRoundRectRgn(0, 0, PANEL_W + 1, PANEL_H + 1, 14, 14) };
        if !region.is_invalid() {
            unsafe {
                let _ = SetWindowRgn(hwnd, region, true);
            }
        }

        Ok(Self {
            hwnd,
            visible: false,
        })
    }

    fn set_visible(&mut self, show: bool) {
        if self.visible == show {
            return;
        }
        self.visible = show;
        unsafe {
            let _ = ShowWindow(self.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        if show {
            self.keep_on_top();
        }
    }

    /// Put the panel back in front. Some games lift their own window above
    /// everything, this panel included.
    fn keep_on_top(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Put the panel above `other` when another window got in front of it.
    fn keep_above(&self, other: HWND) {
        if self.visible && !win::is_above(self.hwnd, other) {
            self.keep_on_top();
        }
    }

    /// Fill the panel: two big numbers, three figures, a graph and a footer.
    fn update(&self, metrics: PanelMetrics) {
        let PanelMetrics {
            base,
            generated,
            total,
            frame_ms,
            hz,
            min_base,
            preset,
            footer,
        } = metrics;
        let lang = lang::current();
        let unit = tr(lang, "i/s", "fps", "fps", "fps");
        if let Ok(mut slot) = HUD.lock() {
            let hud = slot.get_or_insert_with(|| HudData {
                fps: 0.0,
                frame_ms: 0.0,
                rows: row_labels(lang),
                footer: String::new(),
                history: Vec::new(),
                preset: String::new(),
            });
            let labels = [
                tr(lang, "JEU", "GAME", "JUEGO", "SPIEL"),
                tr(lang, "GENEREES", "GENERATED", "GENERADAS", "ERZEUGT"),
                tr(lang, "ECRAN", "SCREEN", "PANTALLA", "BILDSCHIRM"),
                tr(lang, "MINI 10 S", "MIN 10 S", "MIN 10 S", "MIN 10 S"),
            ];
            for (row, label) in hud.rows.iter_mut().zip(labels) {
                row.0 = label.to_string();
            }
            hud.fps = total;
            hud.frame_ms = frame_ms;
            hud.rows[0].1 = format!("{base:.0} {unit}");
            hud.rows[1].1 = format!("{generated:.0} {unit}");
            hud.rows[2].1 = if hz > 0 {
                format!("{hz} Hz")
            } else {
                "-".to_string()
            };
            hud.rows[3].1 = if min_base > 0.5 {
                format!("{min_base:.0} {unit}")
            } else {
                "-".to_string()
            };
            hud.footer = footer;
            hud.preset = preset;
            hud.history.push(total);
            if hud.history.len() > 64 {
                hud.history.remove(0);
            }
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn destroy(&self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Drop for StatsWindow {
    fn drop(&mut self) {
        // The panel must leave even when the overlay stops on an error.
        self.destroy();
    }
}

/// Create, show and destroy the counter window, to check it without a game.
pub fn stats_smoke() -> Result<String> {
    let monitor = win::monitor_rect_at(0)
        .or_else(|| win::monitor_rect(win::foreground_window()?))
        .ok_or_else(|| anyhow!("moniteur introuvable"))?;
    let mut window = StatsWindow::create(monitor)?;
    window.update(PanelMetrics {
        base: 60.0,
        generated: 30.0,
        total: 90.0,
        frame_ms: 11.1,
        hz: 165,
        min_base: 44.0,
        preset: "Lanczos2".to_string(),
        footer: "Lanczos2 · 1920x1080 · +1 image".to_string(),
    });
    window.set_visible(true);

    let end = Instant::now() + Duration::from_millis(400);
    let mut msg = MSG::default();
    while Instant::now() < end {
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let found = unsafe { FindWindowW(w!("FrameScaleStats"), PCWSTR::null()) };

    // Read two pixels back to prove the panel really painted: the mint mark in
    // the header, and the dark background around it.
    let mut bar = COLORREF(0xFFFF_FFFF);
    let mut paper = COLORREF(0xFFFF_FFFF);
    if let Ok(hwnd) = found {
        if !hwnd.is_invalid() {
            unsafe {
                let dc = GetDC(hwnd);
                bar = GetPixel(dc, 24, 22);
                paper = GetPixel(dc, 300, 40);
                let _ = ReleaseDC(hwnd, dc);
            }
        }
    }
    drop(window);
    match found {
        Ok(hwnd) if !hwnd.is_invalid() => {
            if bar != COLORREF(PANEL_MINT) || paper != COLORREF(PANEL_BG) {
                return Err(anyhow!(
                    "le panneau ne peint pas ses couleurs (barre {:#010x}, fond {:#010x})",
                    bar.0, paper.0
                ));
            }
            Ok("compteurs : panneau cree et peint (couleurs verifiees)".to_string())
        }
        _ => Err(anyhow!("la fenetre des compteurs n'a pas ete trouvee")),
    }
}

/// Our own copy of the newest game frame, drawn from while the capture thread
/// keeps reading the next one.
struct ReadTarget {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
}

impl ReadTarget {
    fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
        let texture = texture.ok_or_else(|| anyhow!("texture de lecture non creee"))?;
        let resource: ID3D11Resource = texture.cast()?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        unsafe { device.CreateShaderResourceView(&resource, None, Some(&mut srv)) }?;
        Ok(Self {
            size,
            texture,
            srv: srv.ok_or_else(|| anyhow!("vue de lecture non creee"))?,
        })
    }
}

/// State the capture thread shares with the drawing thread.
#[derive(Default)]
struct FeedState {
    texture: Option<ID3D11Texture2D>,
    size: (u32, u32),
    fps: f32,
    frames: u64,
    fresh: bool,
    error: Option<String>,
}

/// The shared state and the signal that wakes the drawing loop when a new
/// frame is ready. A sleep would wait for the Windows clock tick (about
/// 15.6 ms), which adds delay and jitter to every frame.
#[derive(Default)]
struct Feed {
    state: Mutex<FeedState>,
    arrived: Condvar,
}

/// Reads the game frames on its own thread. The drawing loop takes one second
/// or more per frame on a slow filter, and the game rate must not depend on it.
struct CaptureFeed {
    halt: Arc<AtomicBool>,
    shared: Arc<Feed>,
    join: Option<JoinHandle<()>>,
}

impl CaptureFeed {
    fn start(device: &Device, target: WinHandle) -> Result<Self> {
        let halt = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Feed::default());
        let thread_halt = halt.clone();
        let thread_shared = shared.clone();
        let thread_device = device.device.clone();
        let thread_ctx = device.ctx.clone();
        let join = std::thread::Builder::new()
            .name("framescale-capture".into())
            .spawn(move || {
                let fail = |text: String| {
                    crate::settings::log(&format!("capture : {text}"));
                    if let Ok(mut st) = thread_shared.state.lock() {
                        st.error = Some(text);
                    }
                    thread_shared.arrived.notify_all();
                };
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let mut capture = match WindowCapture::new(&thread_device, target.hwnd()) {
                    Ok(capture) => capture,
                    Err(err) => {
                        fail(format!("{err:#}"));
                        return;
                    }
                };
                let signal = capture.signal();
                while !thread_halt.load(Ordering::SeqCst) {
                    match capture.update(&thread_device, &thread_ctx) {
                        Ok(true) => {
                            if let Ok(mut st) = thread_shared.state.lock() {
                                st.texture = capture.texture().cloned();
                                st.size = capture.size();
                                st.fps = capture.fps();
                                st.frames += 1;
                                st.fresh = true;
                            }
                            thread_shared.arrived.notify_all();
                        }
                        // Wait until Windows delivers a frame, or a short
                        // timeout so a stop request is seen quickly.
                        Ok(false) => {
                            let _ = signal.wait(Duration::from_millis(10));
                        }
                        Err(err) => {
                            fail(format!("{err:#}"));
                            return;
                        }
                    }
                }
            })?;
        Ok(Self {
            halt,
            shared,
            join: Some(join),
        })
    }

    /// Game frame rate, measured by the capture thread alone.
    fn fps(&self) -> f32 {
        self.shared.state.lock().map(|st| st.fps).unwrap_or(0.0)
    }

    /// Wait for a new frame, or for the timeout. Wakes as soon as the capture
    /// thread has a frame, without waiting for a clock tick.
    fn wait_fresh(&self, timeout: Duration) {
        if let Ok(st) = self.shared.state.lock() {
            if !st.fresh {
                let _ = self.shared.arrived.wait_timeout(st, timeout);
            }
        }
    }

    /// Copy the waiting frame into `slot`. None when no new frame is ready.
    fn take(
        &self,
        device: &Device,
        slot: &mut Option<ReadTarget>,
    ) -> Result<Option<(u32, u32, f32)>> {
        let mut st = self
            .shared
            .state
            .lock()
            .map_err(|_| anyhow!("etat de capture perdu"))?;
        if let Some(err) = &st.error {
            return Err(anyhow!(err.clone()));
        }
        if !st.fresh {
            return Ok(None);
        }
        st.fresh = false;
        let (Some(source), size, fps) = (st.texture.clone(), st.size, st.fps) else {
            return Ok(None);
        };
        if size.0 == 0 || size.1 == 0 {
            return Ok(None);
        }
        if slot.as_ref().map(|s| s.size) != Some(size) {
            *slot = Some(ReadTarget::new(&device.device, size)?);
        }
        let target = slot.as_ref().expect("cible de lecture");
        let source_resource: ID3D11Resource = source.cast()?;
        let target_resource: ID3D11Resource = target.texture.cast()?;
        // The lock stays until the copy is queued: the capture thread must not
        // overwrite the frame under our feet.
        unsafe { device.ctx.CopyResource(&target_resource, &source_resource) };
        Ok(Some((size.0, size.1, fps)))
    }

    fn stop(&mut self) {
        self.halt.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for CaptureFeed {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    target: WinHandle,
    monitor: windows::Win32::Foundation::RECT,
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Profile>>,
    status: Arc<Mutex<OverlayStatus>>,
    window_slot: Arc<AtomicIsize>,
) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let width = (monitor.right - monitor.left).max(1) as u32;
    let height = (monitor.bottom - monitor.top).max(1) as u32;
    let profile = live.lock().map(|p| p.clone()).unwrap_or_default();

    // The generated frame is only useful when the game is slower than the
    // screen. Two thresholds keep the choice from flickering.
    let hz = win::refresh_hz(monitor).unwrap_or(60).clamp(24, 480);
    let refresh = Duration::from_secs_f32(1.0 / hz as f32);
    // Starts off: waiting for the screen on the first frames would hide the
    // real rate of a fast game before it is measured.
    let mut doubling = false;
    if let Ok(mut st) = status.lock() {
        st.hz = hz;
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleOverlay");
    let class = WNDCLASSW {
        lpfnWndProc: Some(overlay_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };

    // WS_EX_LAYERED with WS_EX_TRANSPARENT lets the mouse go through the
    // picture, to the game window behind it. The game keeps the keyboard.
    let ex_style = WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE
        | WS_EX_TRANSPARENT
        | WS_EX_LAYERED
        | if profile.topmost {
            WS_EX_TOPMOST
        } else {
            WINDOW_EX_STYLE(0)
        };
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name,
            w!("FrameScale overlay"),
            WS_POPUP | WS_VISIBLE,
            monitor.left,
            monitor.top,
            width as i32,
            height as i32,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(hinstance.0),
            None,
        )
    }
    .map_err(|e| anyhow!("creation de la fenetre overlay impossible : {e}"))?;
    window_slot.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        // Full alpha: the picture stays opaque. The layered flag is only there
        // so the mouse passes through.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    let result = (|| -> Result<()> {
        let device = Device::for_adapter(profile.adapter)?;
        let mut scaler = Scaler::new(&device.device)?;
        let presenter = Presenter::new(
            &device.device,
            hwnd,
            width,
            height,
            profile.allow_tearing,
        )?;
        // The game frames are read on their own thread: a slow filter must not
        // change the game rate.
        let feed = CaptureFeed::start(&device, target)?;
        let mut frame_slot: Option<ReadTarget> = None;
        let mut src_size = (0u32, 0u32);
        let mut stats = match StatsWindow::create(monitor) {
            Ok(window) => Some(window),
            Err(err) => {
                // Without this line a missing panel leaves no trace.
                crate::settings::log(&format!("panneau des compteurs indisponible : {err}"));
                None
            }
        };

        // Game-rate samples of the last ten seconds, one every report: the
        // lowest one tells about a dip that the average hides.
        let mut base_samples: VecDeque<f32> = VecDeque::new();
        const MIN_SAMPLES: usize = 40;
        let mut last_report = Instant::now();
        // True while the picture window is on screen. When the game hides its
        // window (minimized, changing display mode), the picture hides too and
        // waits, then comes back with the game: the scaling is not stopped.
        let mut overlay_visible = true;
        // When the picture must go back in front, or when the game changed
        // its own topmost level.
        let mut force_front = true;
        let mut last_front = Instant::now();
        // Timestamps of the generated frames, one second deep. The rate of the
        // game itself comes from the capture timestamps, not from this loop.
        let mut gen_times: VecDeque<Instant> = VecDeque::new();
        let mut total_frames = 0u64;
        let mut generated_frames = 0u64;
        let mut last_topmost = profile.topmost;
        let mut pair: Option<PairBuffers> = None;
        let mut have_previous = false;
        let mut msg = MSG::default();

        while !stop.load(Ordering::SeqCst) {
            unsafe {
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if !target.is_valid() {
                crate::settings::log("overlay : la fenetre du jeu a ete fermee");
                return Err(anyhow!("la fenetre cible a ete fermee"));
            }
            let shown = win::is_shown(target.hwnd());
            if shown != overlay_visible {
                overlay_visible = shown;
                force_front = true;
                unsafe {
                    let _ = ShowWindow(hwnd, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
                }
            }

            let profile = live.lock().map(|p| p.clone()).unwrap_or_default();
            if profile.topmost != last_topmost {
                // Only the overlay changes level: the game window keeps its
                // own place in the z-order.
                let after = if profile.topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        after,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                last_topmost = profile.topmost;
                force_front = true;
            }

            if let Some(window) = stats.as_mut() {
                window.set_visible(overlay_visible && profile.show_stats);
            }

            if overlay_visible
                && profile.topmost
                && (force_front || last_front.elapsed() >= Duration::from_millis(100))
            {
                // Put the picture and the panel back above the game only when
                // another window is in front. Raising them on a timer blinks
                // and costs a redraw each time, and some games lift their own
                // window on a click or when they take the focus.
                if !win::is_above(hwnd, target.hwnd()) {
                    raise_topmost(hwnd);
                }
                if profile.show_stats {
                    if let Some(window) = stats.as_ref() {
                        window.keep_above(hwnd);
                    }
                }
                last_front = Instant::now();
                force_front = false;
            }

            if !overlay_visible {
                // The game is minimized or hidden: no picture to draw, and no
                // frames to wait for. Wake on a new frame or on the timeout.
                feed.wait_fresh(Duration::from_millis(5));
            }

            let fresh = if overlay_visible {
                feed.take(&device, &mut frame_slot)?
            } else {
                None
            };
            if let Some((width, height, _)) = fresh {
                src_size = (width, height);
            }

            // The screen shows so many frames per second at most. When the
            // game is already faster, a second generated frame cannot appear:
            // keep it off, or the loop waits for nothing and the game's rate
            // reads low.
            if profile.frame_gen {
                let base_now = feed.fps();
                if doubling && base_now > hz as f32 * 0.95 {
                    doubling = false;
                } else if !doubling && base_now > hz as f32 * 0.1 && base_now < hz as f32 * 0.55 {
                    doubling = true;
                }
            }

            if fresh.is_some() {
                if profile.frame_gen {
                    // Keep a copy of the last frame to build one intermediate frame.
                    if pair.as_ref().map(|p| p.size) != Some(src_size) {
                        pair = Some(PairBuffers::new(&device.device, src_size)?);
                        have_previous = false;
                    }
                    let buffers = pair.as_ref().expect("tampons de generation");

                    // On the very first frame there is nothing to blend with.
                    if have_previous && doubling {
                        scaler.blend(
                            &device.ctx,
                            &buffers.previous_srv,
                            frame_slot
                                .as_ref()
                                .map(|slot| &slot.srv)
                                .ok_or_else(|| anyhow!("vue de capture absente"))?,
                            &buffers.blend_rtv,
                            src_size,
                            0.5,
                        )?;
                        let request = DrawRequest {
                            src: &buffers.blend_srv,
                            src_size,
                            target: &presenter.rtv,
                            dst: (presenter.width, presenter.height),
                            profile: &profile,
                        };
                        scaler.draw(&device.device, &device.ctx, request)?;
                        presenter.present(profile.vsync)?;
                        generated_frames += 1;
                        total_frames += 1;
                        gen_times.push_back(Instant::now());
                        trim(&mut gen_times, RATE_WINDOW);
                        if !profile.vsync {
                            // Without sync, leave the screen time to show the
                            // generated frame before the real one replaces it.
                            std::thread::sleep(refresh / 2);
                        }
                    }

                    let current = frame_slot
                        .as_ref()
                        .map(|slot| &slot.srv)
                        .ok_or_else(|| anyhow!("vue de capture absente"))?;
                    let request = DrawRequest {
                        src: current,
                        src_size,
                        target: &presenter.rtv,
                        dst: (presenter.width, presenter.height),
                        profile: &profile,
                    };
                    scaler.draw(&device.device, &device.ctx, request)?;
                    presenter.present(profile.vsync)?;
                    total_frames += 1;

                    // The copy is only useful for the next generated frame.
                    if doubling {
                        if let Some(texture) = frame_slot.as_ref().map(|slot| &slot.texture) {
                            let source: ID3D11Resource = texture.cast()?;
                            let previous: ID3D11Resource = buffers.previous.cast()?;
                            unsafe { device.ctx.CopyResource(&previous, &source) };
                            have_previous = true;
                        }
                    } else {
                        have_previous = false;
                    }
                } else {
                    // No generation in use: give the two full-size textures back.
                    if pair.is_some() {
                        pair = None;
                        have_previous = false;
                    }
                    let current = frame_slot
                        .as_ref()
                        .map(|slot| &slot.srv)
                        .ok_or_else(|| anyhow!("vue de capture absente"))?;
                    let request = DrawRequest {
                        src: current,
                        src_size,
                        target: &presenter.rtv,
                        dst: (presenter.width, presenter.height),
                        profile: &profile,
                    };
                    scaler.draw(&device.device, &device.ctx, request)?;
                    presenter.present(profile.vsync)?;
                    total_frames += 1;
                }

                if let Ok(mut st) = status.lock() {
                    st.src_size = src_size;
                    st.dst_size = (presenter.width, presenter.height);
                    let (view_w, view_h, _, _) = crate::d3d::viewport(
                        &profile,
                        src_size,
                        (presenter.width, presenter.height),
                    );
                    st.view_size = (view_w, view_h);
                    st.frames = total_frames;
                    st.generated = generated_frames;
                    st.doubling = profile.frame_gen && doubling;
                }
            } else if overlay_visible {
                // Nothing new from the game yet: give the CPU back, and wake
                // as soon as the capture thread has a frame.
                feed.wait_fresh(Duration::from_millis(2));
            }

            if last_report.elapsed() >= Duration::from_millis(250) {
                // The game rate comes from the capture thread. Neither the
                // vertical sync nor our own drawing can change it.
                let base_fps = feed.fps();
                let generated_fps = rate(&gen_times);
                let total_fps = base_fps + generated_fps;
                let frame_ms = if total_fps > 0.1 {
                    1000.0 / total_fps
                } else {
                    0.0
                };
                if let Ok(mut st) = status.lock() {
                    st.fps = total_fps;
                    st.base_fps = base_fps;
                    st.generated_fps = generated_fps;
                    st.frame_ms = frame_ms;
                }
                if let Some(window) = stats.as_ref() {
                    let size = src_size;
                    if base_fps > 0.5 {
                        base_samples.push_back(base_fps);
                        if base_samples.len() > MIN_SAMPLES {
                            base_samples.pop_front();
                        }
                    }
                    let min_base = base_samples
                        .iter()
                        .cloned()
                        .fold(f32::INFINITY, f32::min);
                    let min_base = if min_base.is_finite() { min_base } else { 0.0 };
                    let lang = lang::current();
                    window.update(PanelMetrics {
                        base: base_fps,
                        generated: generated_fps,
                        total: total_fps,
                        frame_ms,
                        hz,
                        min_base,
                        preset: profile
                            .preset
                            .clone()
                            .map(|name| crate::settings::preset_display(&name, lang))
                            .unwrap_or_else(|| {
                                tr(
                                    lang,
                                    "Personnalise",
                                    "Custom",
                                    "Personalizado",
                                    "Benutzerdefiniert",
                                )
                                .to_string()
                            }),
                        footer: format!(
                            "{} · {}x{} · {} Hz{}",
                            profile.mode.label_in(lang),
                            size.0,
                            size.1,
                            hz,
                            if generated_fps > 0.5 { " · +1" } else { "" }
                        ),
                    });
                }
                last_report = Instant::now();
            }
        }
        Ok(())
    })();

    window_slot.store(0, Ordering::SeqCst);
    unsafe {
        // Never leave the last picture on the screen.
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result
}
