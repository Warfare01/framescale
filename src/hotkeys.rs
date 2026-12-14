// Global hotkeys. They are registered on their own thread so a hotkey still
// works when the game window has the focus. When another program already owns a
// combination, the same thread watches the keys instead, so the hotkey still
// works.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostThreadMessageW,
    TranslateMessage, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_HOTKEY, WM_QUIT,
};

use crate::settings::{log, Hotkey, Profile};

const ID_TOGGLE_SCALE: i32 = 1;
const ID_TOGGLE_BORDERLESS: i32 = 2;
const ID_CYCLE_MODE: i32 = 3;
const ID_TOGGLE_STATS: i32 = 4;
const ID_CYCLE_PRESET: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleScaling,
    ToggleBorderless,
    CycleMode,
    ToggleStats,
    NextPreset,
}

/// What happened to one combination: taken by the system, or watched by hand.
#[derive(Clone, Debug)]
pub struct HotkeyState {
    pub label: String,
    /// True when the system accepted the combination.
    pub registered: bool,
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

fn key_down(vk: u32) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

/// True when every modifier matches and the main key is down.
fn combo_down(hotkey: &Hotkey) -> bool {
    key_down(VK_CONTROL.0 as u32) == hotkey.ctrl
        && key_down(VK_MENU.0 as u32) == hotkey.alt
        && key_down(VK_SHIFT.0 as u32) == hotkey.shift
        && key_down(hotkey.key)
}

struct Watched {
    action: HotkeyAction,
    hotkey: Hotkey,
    was_down: bool,
}

struct Planned {
    id: i32,
    action: HotkeyAction,
    hotkey: Hotkey,
}

pub struct HotkeyListener {
    thread_id: Arc<AtomicU32>,
    join: Option<JoinHandle<()>>,
    report: Arc<Mutex<Vec<HotkeyState>>>,
}

impl HotkeyListener {
    pub fn start(profile: &Profile, tx: Sender<HotkeyAction>) -> Self {
        let thread_id = Arc::new(AtomicU32::new(0));
        let thread_id_thread = thread_id.clone();
        let report = Arc::new(Mutex::new(Vec::new()));
        let report_thread = report.clone();

        let mut planned: Vec<Planned> = Vec::new();
        for (id, action, hotkey) in [
            (ID_TOGGLE_SCALE, HotkeyAction::ToggleScaling, &profile.toggle_scale),
            (
                ID_TOGGLE_BORDERLESS,
                HotkeyAction::ToggleBorderless,
                &profile.toggle_borderless,
            ),
            (ID_CYCLE_MODE, HotkeyAction::CycleMode, &profile.cycle_mode),
            (ID_TOGGLE_STATS, HotkeyAction::ToggleStats, &profile.toggle_stats),
            (ID_CYCLE_PRESET, HotkeyAction::NextPreset, &profile.cycle_preset),
        ] {
            if hotkey.is_bound() {
                planned.push(Planned {
                    id,
                    action,
                    hotkey: hotkey.clone(),
                });
            }
        }

        let join = std::thread::Builder::new()
            .name("framescale-hotkeys".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                thread_id_thread.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);

                let mut registered: Vec<i32> = Vec::new();
                let mut watched: Vec<Watched> = Vec::new();
                let mut states: Vec<HotkeyState> = Vec::new();
                for item in &planned {
                    let ok = unsafe {
                        RegisterHotKey(HWND::default(), item.id, modifiers(&item.hotkey), item.hotkey.key)
                    };
                    if ok.is_ok() {
                        registered.push(item.id);
                    } else {
                        // Another program holds the combination. Watching the
                        // keys keeps the shortcut usable.
                        log(&format!(
                            "raccourci {} deja pris : surveille au clavier",
                            item.hotkey.label()
                        ));
                        watched.push(Watched {
                            action: item.action,
                            hotkey: item.hotkey.clone(),
                            was_down: false,
                        });
                    }
                    states.push(HotkeyState {
                        label: item.hotkey.label(),
                        registered: ok.is_ok(),
                    });
                }
                if let Ok(mut slot) = report_thread.lock() {
                    *slot = states;
                }

                let mut msg = MSG::default();
                'running: loop {
                    unsafe {
                        while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                            if msg.message == WM_QUIT {
                                break 'running;
                            }
                            if msg.message == WM_HOTKEY {
                                let action = match msg.wParam.0 as i32 {
                                    ID_TOGGLE_SCALE => Some(HotkeyAction::ToggleScaling),
                                    ID_TOGGLE_BORDERLESS => Some(HotkeyAction::ToggleBorderless),
                                    ID_CYCLE_MODE => Some(HotkeyAction::CycleMode),
                                    ID_TOGGLE_STATS => Some(HotkeyAction::ToggleStats),
                                    ID_CYCLE_PRESET => Some(HotkeyAction::NextPreset),
                                    _ => None,
                                };
                                if let Some(action) = action {
                                    if tx.send(action).is_err() {
                                        break 'running;
                                    }
                                }
                            } else {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                        // Wait for a message, but wake up often enough to look
                        // at the keys that another program has taken.
                        let _ = MsgWaitForMultipleObjectsEx(None, 15, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                    }

                    for item in watched.iter_mut() {
                        let down = combo_down(&item.hotkey);
                        if down && !item.was_down && tx.send(item.action).is_err() {
                            break 'running;
                        }
                        item.was_down = down;
                    }
                }

                unsafe {
                    for id in registered {
                        let _ = UnregisterHotKey(HWND::default(), id);
                    }
                }
            })
            .ok();

        Self {
            thread_id,
            join,
            report,
        }
    }

    /// One line per combination, ready to show in the interface.
    pub fn report(&self) -> Vec<HotkeyState> {
        self.report.lock().map(|r| r.clone()).unwrap_or_default()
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

/// Register the default combinations, then report what the system accepted.
pub fn check() -> Result<String, String> {
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut listener = HotkeyListener::start(&Profile::default(), tx);
    std::thread::sleep(Duration::from_millis(300));
    let states = listener.report();
    listener.stop();
    if states.is_empty() {
        return Err("aucun raccourci enregistre".to_string());
    }
    let ready: Vec<String> = states
        .iter()
        .map(|s| {
            format!(
                "{} ({})",
                s.label,
                if s.registered {
                    "pris par le systeme"
                } else {
                    "surveille au clavier"
                }
            )
        })
        .collect();
    Ok(format!("raccourcis : {}", ready.join(", ")))
}
