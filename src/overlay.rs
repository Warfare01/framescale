// The borderless window that shows the upscaled picture.
// It runs on its own thread with its own D3D11 device and swap chain.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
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
    FillRect, GetDC, GetPixel, InvalidateRect, Polyline, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, SetWindowRgn, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_TOP, FF_MODERN, FIXED_PITCH,
    HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::capture::WindowCapture;
use crate::d3d::{Device, DrawRequest, Presenter, Scaler};
use crate::settings::Profile;
use crate::win::{self, WinHandle};

/// The counters read the timestamps of the frames themselves, over the last
/// second. Nothing is guessed from the screen refresh rate.
const RATE_WINDOW: Duration = Duration::from_secs(1);

/// Frames per second from a count of frames and the time they really took.
pub fn fps_from_gaps(frames: usize, span_secs: f32) -> f32 {
    if frames < 2 || span_secs <= 0.0 {
        0.0
    } else {
        (frames - 1) as f32 / span_secs
    }
}

/// Frames per second from the timestamps of the frames themselves.
fn rate(times: &VecDeque<Instant>) -> f32 {
    match (times.front(), times.back()) {
        (Some(first), Some(last)) => {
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

/// What the in-game panel shows. It lives in a static because the window
/// procedure paints it, and the overlay thread fills it.
struct HudData {
    rows: [(String, String); 3],
    footer: String,
    history: Vec<f32>,
}

static HUD: Mutex<Option<HudData>> = Mutex::new(None);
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
                let brush = CreateSolidBrush(COLORREF(0x001C_1D21));
                FillRect(mem, &rc, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                let _ = SetBkMode(mem, TRANSPARENT);

                // Thin colour bar on the left, so the panel is easy to spot.
                let accent = CreateSolidBrush(COLORREF(0x00E0_8A2A));
                let bar = windows::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 4,
                    bottom: rc.bottom,
                };
                FillRect(mem, &bar, accent);
                let _ = DeleteObject(HGDIOBJ(accent.0));

                let font_big = STATS_FONT.lock().ok().and_then(|f| *f);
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

                let hud = HUD.lock().ok().and_then(|slot| {
                    slot.as_ref().map(|hud| {
                        (hud.rows.clone(), hud.footer.clone(), hud.history.clone())
                    })
                });

                if let Some((rows, footer, history)) = hud {
                    for (i, (label, value)) in rows.iter().enumerate() {
                        let top = rc.top + 14 + i as i32 * 32;
                        pick(font_small);
                        let _ = SetTextColor(mem, COLORREF(0x009A_9AA2));
                        draw(label, 20, top + 2, 150, top + 26);
                        pick(font_big);
                        let colour = if i == 2 {
                            COLORREF(0x009A_D98A)
                        } else {
                            COLORREF(0x00F2_F2F2)
                        };
                        let _ = SetTextColor(mem, colour);
                        draw_value(value, 152, top - 2, rc.right - 16, top + 30);
                    }

                    // Divider, then the footer: filter, size, extra frame.
                    let line = CreateSolidBrush(COLORREF(0x0034_3539));
                    let rule = windows::Win32::Foundation::RECT {
                        left: 20,
                        top: rc.top + 112,
                        right: rc.right - 14,
                        bottom: rc.top + 113,
                    };
                    FillRect(mem, &rule, line);
                    let _ = DeleteObject(HGDIOBJ(line.0));
                    pick(font_small);
                    let _ = SetTextColor(mem, COLORREF(0x008C_8C94));
                    draw(&footer, 20, rc.top + 118, rc.right - 14, rc.top + 140);

                    // Sparkline of the total frame rate, newest on the right.
                    if history.len() > 1 {
                        let left = 20.0f32;
                        let right = (rc.right - 14) as f32;
                        let bottom = (rc.bottom - 10) as f32;
                        let top = (rc.top + 146) as f32;
                        let peak = history.iter().cloned().fold(1.0f32, f32::max).max(30.0);
                        let step = (right - left) / (history.len() - 1) as f32;
                        let mut points: Vec<windows::Win32::Foundation::POINT> = Vec::new();
                        for (i, value) in history.iter().enumerate() {
                            let x = left + step * i as f32;
                            let y = bottom - (value / peak).clamp(0.0, 1.0) * (bottom - top);
                            points.push(windows::Win32::Foundation::POINT {
                                x: x as i32,
                                y: y as i32,
                            });
                        }
                        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x009A_D98A));
                        let old_pen = SelectObject(mem, HGDIOBJ(pen.0));
                        let _ = Polyline(mem, &points);
                        SelectObject(mem, old_pen);
                        let _ = DeleteObject(HGDIOBJ(pen.0));
                    }
                }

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

        let font = unsafe {
            CreateFontW(
                -18,
                0,
                0,
                0,
                600,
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
        if let Ok(mut slot) = STATS_FONT.lock() {
            *slot = Some(font.0 as isize);
        }
        let font_small = unsafe {
            CreateFontW(
                -14,
                0,
                0,
                0,
                400,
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
        if let Ok(mut slot) = STATS_FONT_SMALL.lock() {
            *slot = Some(font_small.0 as isize);
        }

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name,
                w!("FrameScale stats"),
                WS_POPUP,
                monitor.left + 24,
                monitor.top + 24,
                372,
                186,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(hinstance.0),
                None,
            )
        }
        .map_err(|e| anyhow!("fenetre des compteurs impossible : {e}"))?;

        // Rounded corners, like the cards of the main window. The system owns
        // the region after this call.
        let region = unsafe { CreateRoundRectRgn(0, 0, 373, 187, 14, 14) };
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
    }

    /// Fill the panel: three frame rates, a footer line, one point of history.
    fn update(&self, base: f32, generated: f32, total: f32, footer: String) {
        if let Ok(mut slot) = HUD.lock() {
            let hud = slot.get_or_insert_with(|| HudData {
                rows: [
                    ("jeu".to_string(), String::new()),
                    ("genere".to_string(), String::new()),
                    ("total".to_string(), String::new()),
                ],
                footer: String::new(),
                history: Vec::new(),
            });
            hud.rows[0].1 = format!("{base:.1} i/s");
            hud.rows[1].1 = format!("{generated:.1} i/s");
            hud.rows[2].1 = format!("{total:.1} i/s");
            hud.footer = footer;
            hud.history.push(total);
            if hud.history.len() > 48 {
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

/// Create, show and destroy the counter window, to check it without a game.
pub fn stats_smoke() -> Result<String> {
    let monitor = win::monitor_rect_at(0)
        .or_else(|| win::monitor_rect(win::foreground_window()?))
        .ok_or_else(|| anyhow!("moniteur introuvable"))?;
    let mut window = StatsWindow::create(monitor)?;
    window.update(60.0, 30.0, 90.0, "Lanczos2 · 1920x1080 · +1 image".to_string());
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

    // Read two pixels back to prove the panel really painted: the colour bar on
    // the left, and the dark background in the middle.
    let mut bar = COLORREF(0xFFFF_FFFF);
    let mut paper = COLORREF(0xFFFF_FFFF);
    if let Ok(hwnd) = found {
        if !hwnd.is_invalid() {
            unsafe {
                let dc = GetDC(hwnd);
                bar = GetPixel(dc, 1, 90);
                paper = GetPixel(dc, 200, 90);
                let _ = ReleaseDC(hwnd, dc);
            }
        }
    }
    window.destroy();
    match found {
        Ok(hwnd) if !hwnd.is_invalid() => {
            if bar != COLORREF(0x00E0_8A2A) || paper != COLORREF(0x001C_1D21) {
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
    let refresh_dt = 1.0 / hz as f32;
    let mut doubling = true;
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

    let ex_style = WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE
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
        let mut capture = WindowCapture::new(&device.device, target.hwnd())?;
        let mut stats = match StatsWindow::create(monitor) {
            Ok(window) => Some(window),
            Err(err) => {
                // Without this line a missing panel leaves no trace.
                crate::settings::log(&format!("panneau des compteurs indisponible : {err}"));
                None
            }
        };

        let mut last_report = Instant::now();
        // Timestamps of the frames themselves, one second deep.
        let mut capture_times: VecDeque<Instant> = VecDeque::new();
        let mut present_times: VecDeque<Instant> = VecDeque::new();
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
                return Err(anyhow!("la fenetre cible a ete fermee"));
            }

            let profile = live.lock().map(|p| p.clone()).unwrap_or_default();
            if profile.topmost != last_topmost {
                win::set_topmost(target, profile.topmost);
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
            }

            if let Some(window) = stats.as_mut() {
                window.set_visible(profile.show_stats);
            }

            let fresh = capture.update(&device.device, &device.ctx)?;
            if fresh {
                let src_size = capture.size();
                capture_times.push_back(Instant::now());
                trim(&mut capture_times, RATE_WINDOW);

                if profile.frame_gen {
                    // Keep a copy of the last frame to build one intermediate frame.
                    if pair.as_ref().map(|p| p.size) != Some(src_size) {
                        pair = Some(PairBuffers::new(&device.device, src_size)?);
                        have_previous = false;
                    }
                    let buffers = pair.as_ref().expect("tampons de generation");

                    if let Some(dt) = capture.frame_interval() {
                        if doubling && dt < refresh_dt * 1.25 {
                            doubling = false;
                        } else if !doubling && dt > refresh_dt * 1.6 {
                            doubling = true;
                        }
                    }

                    // On the very first frame there is nothing to blend with.
                    if have_previous && doubling {
                        scaler.blend(
                            &device.ctx,
                            &buffers.previous_srv,
                            capture
                                .srv()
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
                        present_times.push_back(Instant::now());
                        trim(&mut present_times, RATE_WINDOW);
                    }

                    let current = capture
                        .srv()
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
                    present_times.push_back(Instant::now());
                    trim(&mut present_times, RATE_WINDOW);

                    if let Some(texture) = capture.texture() {
                        let source: ID3D11Resource = texture.cast()?;
                        let previous: ID3D11Resource = buffers.previous.cast()?;
                        unsafe { device.ctx.CopyResource(&previous, &source) };
                        have_previous = true;
                    }
                } else {
                    let current = capture
                        .srv()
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
                    present_times.push_back(Instant::now());
                    trim(&mut present_times, RATE_WINDOW);
                }

                if let Ok(mut st) = status.lock() {
                    st.src_size = src_size;
                    st.dst_size = (presenter.width, presenter.height);
                    st.frames = total_frames;
                    st.generated = generated_frames;
                    st.doubling = profile.frame_gen && doubling;
                }
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }

            if last_report.elapsed() >= Duration::from_millis(250) {
                // Counts over one second of real frame timestamps.
                let base_fps = rate(&capture_times);
                let total_fps = rate(&present_times);
                let generated_fps = (total_fps - base_fps).max(0.0);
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
                    let size = capture.size();
                    window.update(
                        base_fps,
                        generated_fps,
                        total_fps,
                        format!(
                            "{} · {}x{} · {:.1} ms{}",
                            profile.mode.label(),
                            size.0,
                            size.1,
                            frame_ms,
                            if generated_fps > 0.5 {
                                " · +1 image"
                            } else {
                                ""
                            }
                        ),
                    );
                }
                last_report = Instant::now();
            }
        }
        if let Some(window) = &stats {
            window.destroy();
        }
        Ok(())
    })();

    window_slot.store(0, Ordering::SeqCst);
    unsafe {
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result
}
