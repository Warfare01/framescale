// Win32 helpers: window list, exe name, monitors, borderless mode, key names.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use anyhow::{anyhow, Result};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
    MAX_PATH, POINT, RECT, SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors, EnumDisplaySettingsW,
    GetDIBits, GetMonitorInfoW, GetObjectW, MonitorFromPoint, MonitorFromWindow, SelectObject,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DEVMODEW, DIB_RGB_COLORS, ENUM_CURRENT_SETTINGS, HDC,
    HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Wide string for the Win32 calls, with the final zero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Pixels of the icon stored in the exe, as RGBA. The window title bar and the
/// taskbar use it, so they show the logo instead of a plain picture.
pub fn icon_rgba(size: u32) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        // 1 is the icon resource number in res/framescale.rc.
        #[allow(clippy::manual_dangling_ptr)]
        let name = PCWSTR(1 as *const u16);
        let raw = LoadImageW(
            HINSTANCE(module.0),
            name,
            IMAGE_ICON,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
        .ok()?;

        let icon = HICON(raw.0);
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info).is_err() {
            return None;
        }

        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, HGDIOBJ(info.hbmColor.0));
        let mut bitmap = BITMAP::default();
        GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut BITMAP as *mut c_void),
        );
        let width = bitmap.bmWidth.unsigned_abs();
        let height = bitmap.bmHeight.unsigned_abs();

        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let lines = GetDIBits(
            dc,
            info.hbmColor,
            0,
            height,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut header,
            DIB_RGB_COLORS,
        );

        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        let _ = DestroyIcon(icon);

        if lines == 0 || width == 0 || height == 0 {
            return None;
        }

        // The bitmap is blue-green-red; the window library wants red-green-blue.
        let mut opaque = false;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            opaque |= pixel[3] != 0;
        }
        if !opaque {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
        Some((pixels, width, height))
    }
}

/// A window handle that can be stored and sent between threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WinHandle(pub isize);

impl WinHandle {
    pub fn new(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }

    pub fn is_valid(self) -> bool {
        unsafe { IsWindow(self.hwnd()) }.as_bool()
    }
}

#[derive(Clone, Debug)]
pub struct WindowRef {
    pub handle: WinHandle,
    pub title: String,
    pub exe: String,
}

impl WindowRef {
    pub fn label(&self) -> String {
        format!("{}  [{}]", self.title, self.exe)
    }
}

pub fn set_dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("FrameScale");

/// True when the application is set to start with Windows.
pub fn start_with_windows() -> bool {
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    status.is_ok() && size > 0
}

/// Add or remove the application from the Windows startup list.
pub fn set_start_with_windows(enable: bool) -> Result<()> {
    if !enable {
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key) }
            .ok()
            .is_ok()
        {
            unsafe {
                let _ = RegDeleteValueW(key, RUN_VALUE);
                let _ = RegCloseKey(key);
            }
        }
        return Ok(());
    }

    let exe = std::env::current_exe()?;
    let value = format!("\"{}\"", exe.display());
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: Vec<u8> = wide
        .iter()
        .flat_map(|unit| unit.to_le_bytes().to_vec())
        .collect();

    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key) }
        .ok()
        .map_err(|e| anyhow!("cle de demarrage Windows inaccessible : {e}"))?;
    let result = unsafe { RegSetValueExW(key, RUN_VALUE, 0, REG_SZ, Some(&bytes)) };
    unsafe {
        let _ = RegCloseKey(key);
    };
    result
        .ok()
        .map_err(|e| anyhow!("ecriture du demarrage Windows impossible : {e}"))
}

/// Small message window, used when the app cannot continue.
pub fn alert(text: &str) {
    let body: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "FrameScale".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            HWND::default(),
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub fn foreground_exe() -> Option<String> {
    foreground_window().and_then(window_exe)
}

pub fn foreground_window() -> Option<WinHandle> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        None
    } else {
        Some(WinHandle::new(hwnd))
    }
}

pub fn window_title(h: WinHandle) -> String {
    let hwnd = h.hwnd();
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let written = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..written.max(0) as usize])
}

pub fn window_exe(h: WinHandle) -> Option<String> {
    let hwnd = h.hwnd();
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; MAX_PATH as usize * 4];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
    }
    .is_ok();
    let _ = unsafe { CloseHandle(process) };
    if !ok || len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
    Some(name.to_lowercase())
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok().then_some(rect)
}

/// True when the window has the popup style, no title bar, and covers the
/// whole given monitor. Both a borderless fullscreen game and our own
/// borderless change produce this.
fn covers_monitor(hwnd: HWND, monitor: &RECT) -> bool {
    let Some(rc) = window_rect(hwnd) else {
        return false;
    };
    let st = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let popup = (st & WS_POPUP.0 as isize) != 0;
    let no_caption = (st & WS_CAPTION.0 as isize) == 0;
    popup
        && no_caption
        && rc.left <= monitor.left
        && rc.top <= monitor.top
        && rc.right >= monitor.right
        && rc.bottom >= monitor.bottom
}

/// True when the window already fills its monitor without a border, like a
/// game in Windowed Fullscreen. Changing its style is then useless, and some
/// games (Fortnite) answer by switching display mode in a loop.
pub fn fills_monitor(h: WinHandle) -> bool {
    let Some(monitor) = monitor_rect(h) else {
        return false;
    };
    covers_monitor(h.hwnd(), &monitor)
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<WindowRef>);

    if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
        return BOOL(1);
    }
    let title = window_title(WinHandle::new(hwnd));
    if title.trim().is_empty() {
        return BOOL(1);
    }
    if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
        if !owner.is_invalid() {
            return BOOL(1);
        }
    }
    let rect = match window_rect(hwnd) {
        Some(r) => r,
        None => return BOOL(1),
    };
    if rect.right - rect.left < 64 || rect.bottom - rect.top < 64 {
        return BOOL(1);
    }
    let exe = match window_exe(WinHandle::new(hwnd)) {
        Some(e) => e,
        None => return BOOL(1),
    };
    if exe == "framescale.exe" || exe.is_empty() {
        return BOOL(1);
    }
    list.push(WindowRef {
        handle: WinHandle::new(hwnd),
        title,
        exe,
    });
    BOOL(1)
}

pub fn list_windows() -> Vec<WindowRef> {
    let mut list: Vec<WindowRef> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut list as *mut Vec<WindowRef> as isize));
    }
    list
}

/// True when window `upper` sits above window `lower` in the z-order.
pub fn is_above(upper: HWND, lower: HWND) -> bool {
    let mut current = upper;
    for _ in 0..4096 {
        if current == lower {
            return true;
        }
        match unsafe { GetWindow(current, GW_HWNDNEXT) } {
            Ok(next) if !next.is_invalid() => current = next,
            _ => return false,
        }
    }
    false
}

/// Biggest of the given candidates. Windows smaller than 320x240 (splash
/// screens, tool windows) are ignored.
pub fn pick_largest(candidates: impl IntoIterator<Item = (WindowRef, RECT)>) -> Option<WindowRef> {
    let mut best: Option<(i64, WindowRef)> = None;
    for (window, rc) in candidates {
        let width = rc.right - rc.left;
        let height = rc.bottom - rc.top;
        if width < 320 || height < 240 {
            continue;
        }
        let area = width as i64 * height as i64;
        match &best {
            Some((best_area, _)) if area <= *best_area => {}
            _ => best = Some((area, window)),
        }
    }
    best.map(|(_, window)| window)
}

/// Biggest visible top-level window of an executable. Used when the chosen
/// window was closed or hidden (splash screen, restart, display mode change)
/// and the game already shows another one.
pub fn largest_window_of(exe: &str) -> Option<WindowRef> {
    let candidates: Vec<(WindowRef, RECT)> = list_windows()
        .into_iter()
        .filter(|window| window.exe.eq_ignore_ascii_case(exe))
        .filter_map(|window| window_rect(window.handle.hwnd()).map(|rc| (window, rc)))
        .collect();
    pick_largest(candidates)
}

pub fn monitor_rect(h: WinHandle) -> Option<RECT> {
    let hwnd = h.hwnd();
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcMonitor)
}

/// Part of the monitor that is free of the taskbar and other app bars.
fn monitor_work_rect(hwnd: HWND) -> Option<RECT> {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)
}

#[derive(Clone, Debug)]
pub struct MonitorRef {
    pub index: i32,
    pub name: String,
    pub rect: RECT,
}

impl MonitorRef {
    pub fn label(&self) -> String {
        format!(
            "{} ({}x{})",
            self.name,
            self.rect.right - self.rect.left,
            self.rect.bottom - self.rect.top
        )
    }
}

unsafe extern "system" fn monitor_proc(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorRef>);
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let ok = unsafe {
        GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO)
    };
    if ok.as_bool() {
        let name = String::from_utf16_lossy(&info.szDevice)
            .trim_end_matches('\0')
            .to_string();
        list.push(MonitorRef {
            index: list.len() as i32,
            name,
            rect: info.monitorInfo.rcMonitor,
        });
    }
    BOOL(1)
}

pub fn list_monitors() -> Vec<MonitorRef> {
    let mut list: Vec<MonitorRef> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_proc),
            LPARAM(&mut list as *mut Vec<MonitorRef> as isize),
        );
    }
    list
}

/// What AMD Software installs on this PC.
pub struct AmdSoftware {
    pub edition: String,
    pub version: String,
    pub driver: String,
    pub install_dir: std::path::PathBuf,
}

impl AmdSoftware {
    /// Start AMD Software, the same as a click on its shortcut.
    pub fn open(&self) -> Result<()> {
        let exe = self.install_dir.join("RadeonSoftware.exe");
        if !exe.exists() {
            return Err(anyhow!("RadeonSoftware.exe introuvable dans {}", self.install_dir.display()));
        }
        std::process::Command::new(exe)
            .spawn()
            .map(|_| ())
            .map_err(|e| anyhow!("lancement d'AMD Software impossible : {e}"))
    }
}

fn reg_string(root: HKEY, key: PCWSTR, value: &str) -> Option<String> {
    let name: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            root,
            key,
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size < 2 {
        return None;
    }
    let mut buffer = vec![0u16; size as usize / 2];
    let status = unsafe {
        RegGetValueW(
            root,
            key,
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer)
        .trim_end_matches('\0')
        .to_string();
    (!text.is_empty()).then_some(text)
}

/// Read the AMD Software installation from the registry. None when the PC has
/// no AMD package installed.
pub fn amd_software() -> Option<AmdSoftware> {
    let key = w!("SOFTWARE\\AMD\\CN");
    let driver = reg_string(HKEY_LOCAL_MACHINE, key, "DriverVersion")?;
    let install = reg_string(HKEY_LOCAL_MACHINE, key, "InstallDir")?;
    let adrenalin = reg_string(HKEY_LOCAL_MACHINE, key, "Adrenalin").is_some();
    let version = reg_string(HKEY_LOCAL_MACHINE, key, "CNVersion").unwrap_or_default();
    Some(AmdSoftware {
        edition: if adrenalin {
            "AMD Software: Adrenalin Edition".to_string()
        } else {
            "AMD Software".to_string()
        },
        version,
        driver,
        install_dir: std::path::PathBuf::from(install),
    })
}

/// Refresh rate of the monitor that holds the given rectangle, in hertz.
pub fn refresh_hz(rect: RECT) -> Option<u32> {
    let point = POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let ok = unsafe {
        GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO)
    };
    if !ok.as_bool() {
        return None;
    }
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe {
        EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
    };
    if ok.as_bool() && mode.dmDisplayFrequency > 1 {
        Some(mode.dmDisplayFrequency)
    } else {
        None
    }
}

pub fn monitor_rect_at(index: i32) -> Option<RECT> {
    if index < 0 {
        return None;
    }
    list_monitors().get(index as usize).map(|m| m.rect)
}

#[derive(Clone, Copy, Debug)]
pub struct SavedWindowState {
    pub style: isize,
    pub ex_style: isize,
    pub rect: RECT,
    pub maximized: bool,
    pub minimized: bool,
}

/// Apply a window style and rectangle, then check the result. Some games put
/// their own border or size back when they receive the resize, so the change
/// is tried a few times. Returns false when the game refused it.
#[allow(clippy::too_many_arguments)]
fn apply_window_style(
    hwnd: HWND,
    style: isize,
    ex_style: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    topmost: bool,
    check: impl Fn(HWND) -> bool,
) -> Result<bool> {
    for attempt in 0..4 {
        unsafe {
            SetLastError(WIN32_ERROR(0));
            let previous = SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            if previous == 0 && GetLastError() == ERROR_ACCESS_DENIED {
                return Err(anyhow!(
                    "le jeu tourne avec plus de droits que FrameScale : lance FrameScale en administrateur"
                ));
            }
            SetLastError(WIN32_ERROR(0));
            let previous = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
            if previous == 0 && GetLastError() == ERROR_ACCESS_DENIED {
                return Err(anyhow!(
                    "le jeu tourne avec plus de droits que FrameScale : lance FrameScale en administrateur"
                ));
            }
            let after = if topmost { HWND_TOPMOST } else { HWND_TOP };
            SetWindowPos(
                hwnd,
                after,
                x,
                y,
                width,
                height,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .map_err(|e| anyhow!("SetWindowPos a echoue : {e}"))?;
        }
        if check(hwnd) {
            return Ok(true);
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    }
    Ok(false)
}

/// Turn a window into a borderless popup that covers its monitor.
pub fn enable_borderless(h: WinHandle, topmost: bool) -> Result<SavedWindowState> {
    let hwnd = h.hwnd();
    let monitor = monitor_rect(h).ok_or_else(|| anyhow!("moniteur de la fenetre introuvable"))?;
    let minimized = unsafe { IsIconic(hwnd).as_bool() };
    let maximized = unsafe { IsZoomed(hwnd).as_bool() };
    if minimized {
        // A minimized window keeps the small off-screen rectangle; put it
        // back on screen before reading its real place.
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let rect = window_rect(hwnd).ok_or_else(|| anyhow!("rect de la fenetre introuvable"))?;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if style == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Err(anyhow!(
                "le jeu tourne avec plus de droits que FrameScale : lance FrameScale en administrateur"
            ));
        }
        return Err(anyhow!("impossible de lire le style de la fenetre"));
    }
    if maximized {
        // A maximized window keeps its maximize flag and ignores a new size.
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }

    let remove = WS_CAPTION.0 as isize
        | WS_THICKFRAME.0 as isize
        | WS_MINIMIZEBOX.0 as isize
        | WS_MAXIMIZEBOX.0 as isize
        | WS_SYSMENU.0 as isize
        | WS_BORDER.0 as isize
        | WS_DLGFRAME.0 as isize
        | WS_MAXIMIZE.0 as isize;
    let new_style = (style & !remove) | WS_POPUP.0 as isize | WS_VISIBLE.0 as isize;
    let remove_ex = WS_EX_CLIENTEDGE.0 as isize
        | WS_EX_DLGMODALFRAME.0 as isize
        | WS_EX_WINDOWEDGE.0 as isize
        | WS_EX_STATICEDGE.0 as isize;
    let new_ex_style = (ex_style & !remove_ex)
        | if topmost {
            WS_EX_TOPMOST.0 as isize
        } else {
            0
        };
    let width = monitor.right - monitor.left;
    let height = monitor.bottom - monitor.top;
    let saved = SavedWindowState {
        style,
        ex_style,
        rect,
        maximized,
        minimized,
    };
    let covers = |hwnd: HWND| -> bool { covers_monitor(hwnd, &monitor) };

    let applied = apply_window_style(
        hwnd,
        new_style,
        new_ex_style,
        monitor.left,
        monitor.top,
        width,
        height,
        topmost,
        covers,
    )?;
    if !applied {
        // Put the window back the way it was: the game keeps its own mode.
        let _ = restore_window(h, saved);
        return Err(anyhow!(
            "le jeu garde sa propre fenetre : mets-le en mode fenetre, ou utilise le bouton Mettre le jeu en fenetre"
        ));
    }
    Ok(saved)
}

/// Put a window in a normal bordered window, smaller than its monitor, so it
/// can be captured and upscaled. Some games lock their display mode; this
/// gives them a window without going through their options.
pub fn make_windowed(h: WinHandle) -> Result<SavedWindowState> {
    let hwnd = h.hwnd();
    let monitor = monitor_rect(h).ok_or_else(|| anyhow!("moniteur de la fenetre introuvable"))?;
    let minimized = unsafe { IsIconic(hwnd).as_bool() };
    let maximized = unsafe { IsZoomed(hwnd).as_bool() };
    if minimized {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let rect = window_rect(hwnd).ok_or_else(|| anyhow!("rect de la fenetre introuvable"))?;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if style == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Err(anyhow!(
                "le jeu tourne avec plus de droits que FrameScale : lance FrameScale en administrateur"
            ));
        }
        return Err(anyhow!("impossible de lire le style de la fenetre"));
    }
    let saved = SavedWindowState {
        style,
        ex_style,
        rect,
        maximized,
        minimized,
    };

    // Center inside the free part of the monitor, so the window never hides
    // under the taskbar.
    let work = monitor_work_rect(hwnd).unwrap_or(monitor);
    let work_w = (work.right - work.left).max(320);
    let work_h = (work.bottom - work.top).max(240);
    let remove = WS_POPUP.0 as isize | WS_MAXIMIZE.0 as isize | WS_MINIMIZE.0 as isize;
    let new_style = (style & !remove) | WS_OVERLAPPEDWINDOW.0 as isize | WS_VISIBLE.0 as isize;
    let new_ex_style = ex_style & !(WS_EX_TOPMOST.0 as isize);

    // A 16:9 window as large as the work area allows, with its frame still
    // visible. A small window makes the game draw far fewer pixels than the
    // screen, and the enlarged picture looks pixelated.
    let max_client_w = (work_w - 48).max(320);
    let max_client_h = (work_h - 64).max(240);
    let mut client_w = ((work_w as i64 * 9 / 10) as i32).min(max_client_w);
    let mut client_h = client_w * 9 / 16;
    if client_h > max_client_h {
        client_h = max_client_h;
        client_w = client_h * 16 / 9;
    }
    // Whole multiples of 16 pixels: a clean 16:9 size for the game.
    let client_w = (client_w / 16 * 16).max(320);
    let client_h = (client_w * 9 / 16).max(180);
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { 96 } else { dpi };
    unsafe {
        let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(
            &mut frame,
            WINDOW_STYLE(new_style as u32),
            BOOL(0),
            WINDOW_EX_STYLE(new_ex_style as u32),
            dpi,
        );
    }
    let width = (frame.right - frame.left).max(320);
    let height = (frame.bottom - frame.top).max(240);
    let x = work.left + (work_w - width) / 2;
    let y = work.top + (work_h - height) / 2;
    let is_windowed = |hwnd: HWND| -> bool {
        let Some(rc) = window_rect(hwnd) else {
            return false;
        };
        let st = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        let framed = (st & WS_CAPTION.0 as isize) == WS_CAPTION.0 as isize
            && (st & WS_THICKFRAME.0 as isize) != 0;
        let smaller = (rc.right - rc.left) < work_w || (rc.bottom - rc.top) < work_h;
        framed && smaller
    };

    let applied = apply_window_style(
        hwnd,
        new_style,
        new_ex_style,
        x,
        y,
        width,
        height,
        false,
        is_windowed,
    )?;
    if !applied {
        let _ = restore_window(h, saved);
        return Err(anyhow!(
            "le jeu garde son plein ecran : desactive la generation d'images du jeu (DLSS/FSR) puis choisis le mode fenetre dans ses options"
        ));
    }
    Ok(saved)
}

pub fn restore_window(h: WinHandle, saved: SavedWindowState) -> Result<()> {
    let hwnd = h.hwnd();
    let was_topmost = (saved.ex_style & WS_EX_TOPMOST.0 as isize) != 0;
    let after = if was_topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, saved.style);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, saved.ex_style);
        SetWindowPos(
            hwnd,
            after,
            saved.rect.left,
            saved.rect.top,
            saved.rect.right - saved.rect.left,
            saved.rect.bottom - saved.rect.top,
            SWP_FRAMECHANGED | SWP_NOACTIVATE,
        )
        .map_err(|e| anyhow!("retour au style d'origine impossible : {e}"))?;
        if saved.minimized {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        } else if saved.maximized {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
    Ok(())
}

/// True when the window is on screen: not hidden, not minimized, not empty.
/// A game that quits keeps its window for a moment, hidden: the overlay must
/// then stop, or the desktop stays covered by the last picture.
pub fn is_shown(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc).is_err() {
            return false;
        }
        rc.right > 0 && rc.bottom > 0
    }
}

pub fn set_topmost(h: WinHandle, topmost: bool) {
    // Asking again for the level it already has moves the window in front on
    // every call, and the panel blinks. Only change it when it differs.
    let style = unsafe { GetWindowLongPtrW(h.hwnd(), GWL_EXSTYLE) } as u32;
    if ((style & WS_EX_TOPMOST.0) != 0) == topmost {
        return;
    }
    let after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        let _ = SetWindowPos(
            h.hwnd(),
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Human readable name of a virtual key code.
pub fn key_name(vk: u32) -> String {
    if (0x41..=0x5A).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (0x30..=0x39).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x6F);
    }
    let name = match vk {
        0x20 => "Space",
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Esc",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x13 => "Pause",
        0x14 => "CapsLock",
        _ => return format!("VK({vk:#X})"),
    };
    name.to_string()
}

/// Keys offered in the hotkey picker.
pub fn hotkey_choices() -> Vec<(u32, String)> {
    let mut list: Vec<(u32, String)> = Vec::new();
    for vk in 0x70..=0x87u32 {
        list.push((vk, key_name(vk)));
    }
    for vk in [0x53u32, 0x42, 0x46, 0x47, 0x48, 0x49, 0x4B, 0x4C, 0x4D, 0x4E, 0x50, 0x55] {
        list.push((vk, key_name(vk)));
    }
    for vk in 0x30..=0x39u32 {
        list.push((vk, key_name(vk)));
    }
    list
}

// ---- Icon next to the clock ----

/// Tray callback message, WM_APP + 1.
const WM_TRAY: u32 = 0x8000 + 1;
const TRAY_OPEN: u32 = 1;
const TRAY_QUIT: u32 = 2;

/// Window of the settings UI: the tray menu shows it again.
static TRAY_MAIN: AtomicIsize = AtomicIsize::new(0);
/// Set when the user picks `Quitter` in the tray menu.
static TRAY_QUIT_ASKED: AtomicBool = AtomicBool::new(false);

/// True once `Quitter` was picked in the tray menu. The window handler then
/// lets the close request pass instead of hiding the window again.
pub fn quit_requested() -> bool {
    TRAY_QUIT_ASKED.load(Ordering::SeqCst)
}

fn tray_main_window() -> Option<HWND> {
    let raw = TRAY_MAIN.load(Ordering::SeqCst);
    (raw != 0).then_some(HWND(raw as *mut c_void))
}

/// Hide the settings window: the tray icon shows it again. The window library
/// is not told, so a later show stays possible from outside the window loop.
pub fn hide_main_window() {
    if let Some(hwnd) = tray_main_window() {
        unsafe {
            if IsWindow(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

fn tray_show_main() {
    let Some(hwnd) = tray_main_window() else {
        return;
    };
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn tray_quit() {
    TRAY_QUIT_ASKED.store(true, Ordering::SeqCst);
    if let Some(hwnd) = tray_main_window() {
        unsafe {
            // A hidden window gets no repaint, and the window library then
            // never sees the close request. Show it for the time it takes to
            // close: no button press is sent to it.
            if IsWindow(hwnd).as_bool() && !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                tray_show_main();
            } else if event == WM_RBUTTONUP {
                if let Ok(menu) = CreatePopupMenu() {
                    let lang = crate::lang::current();
                    let open = wide(crate::lang::tr(
                        lang,
                        "Ouvrir FrameScale",
                        "Open FrameScale",
                        "Abrir FrameScale",
                        "FrameScale öffnen",
                    ));
                    let quit = wide(crate::lang::tr(
                        lang,
                        "Quitter FrameScale",
                        "Quit FrameScale",
                        "Salir de FrameScale",
                        "FrameScale beenden",
                    ));
                    let _ = AppendMenuW(menu, MF_STRING, TRAY_OPEN as usize, PCWSTR(open.as_ptr()));
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = AppendMenuW(menu, MF_STRING, TRAY_QUIT as usize, PCWSTR(quit.as_ptr()));
                    let mut point = POINT::default();
                    let _ = GetCursorPos(&mut point);
                    let _ = SetForegroundWindow(hwnd);
                    let choice = TrackPopupMenu(
                        menu,
                        TPM_RIGHTBUTTON | TPM_RETURNCMD,
                        point.x,
                        point.y,
                        0,
                        hwnd,
                        None,
                    )
                    .0 as u32;
                    let _ = DestroyMenu(menu);
                    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                    if choice == TRAY_OPEN {
                        tray_show_main();
                    } else if choice == TRAY_QUIT {
                        tray_quit();
                    }
                }
            }
            LRESULT(0)
        }
        // Same two actions without the menu: the tray window tests use them.
        WM_COMMAND => {
            match wparam.0 as u32 & 0xFFFF {
                TRAY_OPEN => tray_show_main(),
                TRAY_QUIT => tray_quit(),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn find_main_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let found = &mut *(lparam.0 as *mut Option<HWND>);
    if found.is_some() {
        return BOOL(0);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != GetCurrentProcessId() {
        return BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 || len > 64 {
        return BOOL(1);
    }
    let mut buffer = [0u16; 65];
    let written = GetWindowTextW(hwnd, &mut buffer);
    if String::from_utf16_lossy(&buffer[..written.max(0) as usize]) == "FrameScale" {
        *found = Some(hwnd);
        return BOOL(0);
    }
    BOOL(1)
}

/// Icon of FrameScale in the notification area, next to the clock.
pub struct TrayIcon {
    hwnd: HWND,
    icon: HICON,
    main: HWND,
}

impl TrayIcon {
    pub fn create() -> Result<Self> {
        let mut found: Option<HWND> = None;
        unsafe {
            let _ = EnumWindows(
                Some(find_main_proc),
                LPARAM(&mut found as *mut Option<HWND> as isize),
            );
        }
        let main = found.ok_or_else(|| anyhow!("fenetre principale introuvable"))?;
        TRAY_MAIN.store(main.0 as isize, Ordering::SeqCst);

        let hinstance = unsafe { GetModuleHandleW(None) }?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            hInstance: HINSTANCE(hinstance.0),
            lpszClassName: w!("FrameScaleTray"),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("FrameScaleTray"),
                w!("FrameScale tray"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(hinstance.0),
                None,
            )
        }
        .map_err(|e| anyhow!("fenetre de la zone de notification impossible : {e}"))?;

        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        #[allow(clippy::manual_dangling_ptr)]
        let icon_name = PCWSTR(1 as *const u16);
        let raw_icon = unsafe {
            LoadImageW(
                HINSTANCE(hinstance.0),
                icon_name,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        }
        .map_err(|e| anyhow!("icone de la zone de notification introuvable : {e}"))?;
        let icon = HICON(raw_icon.0);

        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, unit) in data.szTip.iter_mut().zip("FrameScale".encode_utf16()) {
            *slot = unit;
        }
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
        if !added.as_bool() {
            unsafe {
                let _ = DestroyWindow(hwnd);
                let _ = DestroyIcon(icon);
            }
            return Err(anyhow!("icone de la zone de notification refusee par Windows"));
        }
        Ok(Self { hwnd, icon, main })
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(self.hwnd);
            if let Ok(module) = GetModuleHandleW(None) {
                let _ = UnregisterClassW(w!("FrameScaleTray"), HINSTANCE(module.0));
            }
            let _ = DestroyIcon(self.icon);
        }
        if TRAY_MAIN.load(Ordering::SeqCst) == self.main.0 as isize {
            TRAY_MAIN.store(0, Ordering::SeqCst);
        }
    }
}
