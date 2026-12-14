// Global hotkeys. They are registered on their own thread so a hotkey still
// works when the game window has the focus.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT,
};

use crate::settings::{log, Hotkey, Profile};

const ID_TOGGLE_SCALE: i32 = 1;
const ID_TOGGLE_BORDERLESS: i32 = 2;
const ID_CYCLE_MODE: i32 = 3;
const ID_TOGGLE_STATS: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleScaling,
    ToggleBorderless,
    CycleMode,
    ToggleStats,
}

fn modifiers(hotkey: &Hotkey) -> HOT_KEY_MODIFIERS {
    let mut mods = MOD_NOREPEAT;
    if hotkey.ctrl {
        mods = HOT_KEY_MODIFIERS(mods.0 | MOD_CONTROL.0);
    }
    if hotkey.alt {
        mods = HOT_KEY_MODIFIERS(mods.0 | MOD_ALT.0);
    }
    if hotkey.shift {
        mods = HOT_KEY_MODIFIERS(mods.0 | MOD_SHIFT.0);
    }
    mods
}

pub struct HotkeyListener {
    thread_id: Arc<AtomicU32>,
    join: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    pub fn start(profile: &Profile, tx: Sender<HotkeyAction>) -> Self {
        let thread_id = Arc::new(AtomicU32::new(0));
        let thread_id_thread = thread_id.clone();

        let scale = profile.toggle_scale.clone();
        let borderless = profile.toggle_borderless.clone();
        let cycle = profile.cycle_mode.clone();
        let stats = profile.toggle_stats.clone();
        let scale_bound = scale.is_bound();
        let borderless_bound = borderless.is_bound();
        let cycle_bound = cycle.is_bound();
        let stats_bound = stats.is_bound();

        let join = std::thread::Builder::new()
            .name("framescale-hotkeys".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                thread_id_thread.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);

                let mut registered_scale = false;
                let mut registered_borderless = false;
                let mut registered_cycle = false;
                let mut registered_stats = false;
                if scale_bound {
                    let ok = unsafe {
                        RegisterHotKey(HWND::default(), ID_TOGGLE_SCALE, modifiers(&scale), scale.key)
                    };
                    registered_scale = ok.is_ok();
                    if ok.is_err() {
                        log(&format!(
                            "raccourci {} deja pris par un autre programme",
                            scale.label()
                        ));
                    }
                }
                if borderless_bound {
                    let ok = unsafe {
                        RegisterHotKey(
                            HWND::default(),
                            ID_TOGGLE_BORDERLESS,
                            modifiers(&borderless),
                            borderless.key,
                        )
                    };
                    registered_borderless = ok.is_ok();
                    if ok.is_err() {
                        log(&format!(
                            "raccourci {} deja pris par un autre programme",
                            borderless.label()
                        ));
                    }
                }

                if cycle_bound {
                    let ok = unsafe {
                        RegisterHotKey(HWND::default(), ID_CYCLE_MODE, modifiers(&cycle), cycle.key)
                    };
                    registered_cycle = ok.is_ok();
                    if ok.is_err() {
                        log(&format!(
                            "raccourci {} deja pris par un autre programme",
                            cycle.label()
                        ));
                    }
                }

                if stats_bound {
                    let ok = unsafe {
                        RegisterHotKey(HWND::default(), ID_TOGGLE_STATS, modifiers(&stats), stats.key)
                    };
                    registered_stats = ok.is_ok();
                    if ok.is_err() {
                        log(&format!(
                            "raccourci {} deja pris par un autre programme",
                            stats.label()
                        ));
                    }
                }

                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
                    if msg.message == WM_HOTKEY {
                        let action = match msg.wParam.0 as i32 {
                            ID_TOGGLE_SCALE => Some(HotkeyAction::ToggleScaling),
                            ID_TOGGLE_BORDERLESS => Some(HotkeyAction::ToggleBorderless),
                            ID_CYCLE_MODE => Some(HotkeyAction::CycleMode),
                            ID_TOGGLE_STATS => Some(HotkeyAction::ToggleStats),
                            _ => None,
                        };
                        if let Some(action) = action {
                            if tx.send(action).is_err() {
                                break;
                            }
                        }
                    }
                }

                unsafe {
                    if registered_scale {
                        let _ = UnregisterHotKey(HWND::default(), ID_TOGGLE_SCALE);
                    }
                    if registered_borderless {
                        let _ = UnregisterHotKey(HWND::default(), ID_TOGGLE_BORDERLESS);
                    }
                    if registered_cycle {
                        let _ = UnregisterHotKey(HWND::default(), ID_CYCLE_MODE);
                    }
                    if registered_stats {
                        let _ = UnregisterHotKey(HWND::default(), ID_TOGGLE_STATS);
                    }
                }
            })
            .ok();

        Self { thread_id, join }
    }

    pub fn stop(&mut self) {
        let id = self.thread_id.load(Ordering::SeqCst);
        if id != 0 {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        self.stop();
    }
}
