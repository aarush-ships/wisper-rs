//! Global hotkey registration, reliable auto-paste with clipboard restore,
//! system tray icon, zero-CPU event listener threads, and Windows pill helpers.

use arboard::{Clipboard, Error as ClipboardError};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
#[cfg(not(target_os = "linux"))]
use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::menu::{MenuEvent, MenuId};
#[cfg(not(target_os = "linux"))]
use tray_icon::{Icon, TrayIconBuilder};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySignal {
    Pressed,
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    ToggleDictation,
    Quit,
}

/// Converts user-friendly shortcut strings like `"Ctrl+Space"` into canonical
/// `global-hotkey` format (`"control+Space"`).
pub fn normalize_hotkey_spec(spec: &str) -> Result<String, String> {
    let parts: Vec<&str> = spec
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Err("Hotkey cannot be empty.".to_string());
    }

    let mut modifiers = Vec::new();
    let (key_raw, mod_parts) = parts.split_last().ok_or("Hotkey cannot be empty.")?;
    for part in mod_parts {
        let m = match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "control",
            "alt" | "option" => "alt",
            "shift" => "shift",
            "win" | "super" | "meta" | "cmd" => "super",
            other => return Err(format!("Unsupported hotkey modifier '{other}'.")),
        };
        modifiers.push(m);
    }

    let key = normalize_key_token(key_raw)?;
    if modifiers.is_empty() {
        Ok(key)
    } else {
        Ok(format!("{}+{key}", modifiers.join("+")))
    }
}

fn normalize_key_token(raw: &str) -> Result<String, String> {
    let lower = raw.to_ascii_lowercase();
    if lower == "space" {
        return Ok("Space".to_string());
    }
    if lower == "enter" || lower == "return" {
        return Ok("Enter".to_string());
    }
    if lower == "tab" {
        return Ok("Tab".to_string());
    }
    if lower == "escape" || lower == "esc" {
        return Ok("Escape".to_string());
    }
    if raw.len() == 1 {
        let ch = raw.chars().next().unwrap_or(' ');
        if ch.is_ascii_alphabetic() {
            return Ok(format!("Key{}", ch.to_ascii_uppercase()));
        }
        if ch.is_ascii_digit() {
            return Ok(format!("Digit{ch}"));
        }
    }
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u8>() {
            if (1..=24).contains(&n) {
                return Ok(format!("F{n}"));
            }
        }
    }
    Ok(raw.to_string())
}

pub fn parse_hotkey(spec: &str) -> Result<HotKey, String> {
    let canonical = normalize_hotkey_spec(spec)?;
    HotKey::from_str(&canonical)
        .map_err(|e| format!("Invalid hotkey '{spec}' (canonical '{canonical}'): {e}"))
}

pub struct HotkeyService {
    manager: GlobalHotKeyManager,
    current: Option<HotKey>,
    active_id: Arc<AtomicU32>,
}

impl HotkeyService {
    pub fn new(initial_spec: &str) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| format!("Failed to initialize global hotkey manager: {e}"))?;
        let mut service = Self {
            manager,
            current: None,
            active_id: Arc::new(AtomicU32::new(0)),
        };
        service.rebind(initial_spec)?;
        Ok(service)
    }

    pub fn active_id_handle(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.active_id)
    }

    pub fn rebind(&mut self, spec: &str) -> Result<(), String> {
        let next = parse_hotkey(spec)?;
        let previous = self.current.take();
        if let Some(old) = previous {
            let _ = self.manager.unregister(old);
            self.active_id.store(0, Ordering::Release);
        }
        match self.manager.register(next) {
            Ok(()) => {
                self.active_id.store(next.id(), Ordering::Release);
                self.current = Some(next);
                Ok(())
            }
            Err(e) => {
                if let Some(old) = previous {
                    match self.manager.register(old) {
                        Ok(()) => {
                            self.active_id.store(old.id(), Ordering::Release);
                            self.current = Some(old);
                        }
                        Err(rollback_err) => {
                            self.active_id.store(0, Ordering::Release);
                            return Err(format!(
                                "Could not register hotkey '{spec}': {e} (rollback failed: {rollback_err})"
                            ));
                        }
                    }
                }
                Err(format!("Could not register hotkey '{spec}': {e}"))
            }
        }
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        if let Some(hk) = self.current.take() {
            let _ = self.manager.unregister(hk);
            self.active_id.store(0, Ordering::Release);
        }
    }
}

/// Blocks on OS global hotkey channel at 0% idle CPU and wakes the UI immediately,
/// even when the main window is hidden in the system tray.
pub fn spawn_hotkey_listener(
    active_id: Arc<AtomicU32>,
    on_signal: impl Fn(HotkeySignal) + Send + 'static,
) {
    thread::spawn(move || {
        while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
            let target = active_id.load(Ordering::Acquire);
            if target != 0 && event.id == target {
                let signal = match event.state {
                    HotKeyState::Pressed => HotkeySignal::Pressed,
                    HotKeyState::Released => HotkeySignal::Released,
                };
                on_signal(signal);
            }
        }
    });
}

pub trait PasteBackend {
    fn read_text(&mut self) -> Result<Option<String>, String>;
    fn write_text(&mut self, text: &str) -> Result<(), String>;
    fn send_ctrl_v(&mut self) -> Result<(), String>;
    fn sleep(&self, duration: Duration);
}

pub fn paste_and_restore_with<B: PasteBackend>(
    backend: &mut B,
    text: &str,
    restore_clipboard: bool,
    paste_delay_ms: u64,
) -> Result<(), String> {
    if text.is_empty() {
        return Err("Refusing to paste empty transcript.".to_string());
    }
    let previous = if restore_clipboard {
        backend.read_text()?
    } else {
        None
    };

    backend.write_text(text)?;
    let paste_res = backend.send_ctrl_v();
    if paste_delay_ms > 0 {
        backend.sleep(Duration::from_millis(paste_delay_ms));
    }

    if let Some(old) = previous {
        let restore_res = backend.write_text(&old);
        if let Err(err) = paste_res {
            return Err(match restore_res {
                Ok(()) => err,
                Err(r_err) => format!("{err} (also failed to restore clipboard: {r_err})"),
            });
        }
        restore_res?;
    } else {
        paste_res?;
    }
    Ok(())
}

pub struct RealPasteBackend;

impl PasteBackend for RealPasteBackend {
    fn read_text(&mut self) -> Result<Option<String>, String> {
        read_clipboard_text()
    }

    fn write_text(&mut self, text: &str) -> Result<(), String> {
        copy_to_clipboard(text)
    }

    fn send_ctrl_v(&mut self) -> Result<(), String> {
        let mut enigo = Enigo::new(&Settings::default())
            .map_err(|e| format!("Keyboard injector init failed: {e}"))?;
        #[cfg(target_os = "windows")]
        let v_key = Key::Other(0x56); // VK_V works independent of active keyboard layout
        #[cfg(not(target_os = "windows"))]
        let v_key = Key::Unicode('v');

        #[cfg(target_os = "macos")]
        let mod_key = Key::Meta;
        #[cfg(not(target_os = "macos"))]
        let mod_key = Key::Control;

        enigo
            .key(mod_key, Direction::Press)
            .map_err(|e| format!("Failed to press paste modifier: {e}"))?;
        let click_res = enigo
            .key(v_key, Direction::Click)
            .map_err(|e| format!("Failed to press V for paste: {e}"));
        let release_res = enigo
            .key(mod_key, Direction::Release)
            .map_err(|e| format!("Failed to release paste modifier: {e}"));
        click_res.and(release_res)
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

pub fn read_clipboard_text() -> Result<Option<String>, String> {
    let mut cb = Clipboard::new().map_err(|e| format!("Clipboard open failed: {e}"))?;
    match cb.get_text() {
        Ok(text) => Ok(Some(text)),
        Err(ClipboardError::ContentNotAvailable) => Ok(None),
        Err(e) => Err(format!("Clipboard read failed: {e}")),
    }
}

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut cb = Clipboard::new().map_err(|e| format!("Clipboard open failed: {e}"))?;
    cb.set_text(text.to_owned())
        .map_err(|e| format!("Clipboard write failed: {e}"))
}

pub fn paste_and_restore(
    text: &str,
    restore_clipboard: bool,
    paste_delay_ms: u64,
) -> Result<(), String> {
    let mut backend = RealPasteBackend;
    paste_and_restore_with(&mut backend, text, restore_clipboard, paste_delay_ms)
}

pub struct TrayService {
    _tray: TrayIcon,
    show_id: MenuId,
    toggle_id: MenuId,
    quit_id: MenuId,
}

impl TrayService {
    pub fn new() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        return Err(
            "System tray disabled on Linux (no GTK event loop); running in window mode."
                .to_string(),
        );

        #[cfg(not(target_os = "linux"))]
        {
            let menu = Menu::new();
            let show_item = MenuItem::new("Show WhisperLite", true, None);
            let toggle_item = MenuItem::new("Start / Stop Dictation", true, None);
            let quit_item = MenuItem::new("Quit", true, None);
            menu.append(&show_item)
                .map_err(|e| format!("Tray menu error: {e}"))?;
            menu.append(&toggle_item)
                .map_err(|e| format!("Tray menu error: {e}"))?;
            menu.append(&PredefinedMenuItem::separator())
                .map_err(|e| format!("Tray menu error: {e}"))?;
            menu.append(&quit_item)
                .map_err(|e| format!("Tray menu error: {e}"))?;

            let icon = build_tray_icon()?;
            let tray = TrayIconBuilder::new()
                .with_tooltip("WhisperLite Dictation")
                .with_icon(icon)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| format!("System tray init failed: {e}"))?;

            Ok(Self {
                _tray: tray,
                show_id: show_item.id().clone(),
                toggle_id: toggle_item.id().clone(),
                quit_id: quit_item.id().clone(),
            })
        }
    }

    pub fn ids(&self) -> (MenuId, MenuId, MenuId) {
        (
            self.show_id.clone(),
            self.toggle_id.clone(),
            self.quit_id.clone(),
        )
    }
}

/// Blocks on tray menu and icon channels at 0% idle CPU and wakes the UI immediately,
/// even when the main window is hidden.
pub fn spawn_tray_listeners(
    show_id: MenuId,
    toggle_id: MenuId,
    quit_id: MenuId,
    on_action: impl Fn(TrayAction) + Send + Sync + 'static,
) {
    let cb = Arc::new(on_action);
    let cb_menu = Arc::clone(&cb);
    thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            if event.id == show_id {
                cb_menu(TrayAction::Show);
            } else if event.id == toggle_id {
                cb_menu(TrayAction::ToggleDictation);
            } else if event.id == quit_id {
                cb_menu(TrayAction::Quit);
            }
        }
    });
    thread::spawn(move || {
        while let Ok(event) = TrayIconEvent::receiver().recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                cb(TrayAction::Show);
            }
        }
    });
}

/// Generates a crisp 16x16 Gallery Stone accent microphone icon (zero external assets).
#[cfg(not(target_os = "linux"))]
fn build_tray_icon() -> Result<Icon, String> {
    const W: usize = 16;
    let mut rgba = vec![0_u8; W * W * 4];
    for y in 0..W {
        for x in 0..W {
            let corner = (x == 0 || x == W - 1) && (y == 0 || y == W - 1);
            if corner {
                continue;
            }
            let is_mic_head = (6..=9).contains(&x) && (3..=8).contains(&y);
            let is_mic_stem = (7..=8).contains(&x) && (9..=11).contains(&y);
            let is_mic_base = (5..=10).contains(&x) && y == 12;
            let (r, g, b) = if is_mic_head || is_mic_stem || is_mic_base {
                (0xFF, 0xFF, 0xFF)
            } else {
                (0x1D, 0x4E, 0xD8)
            };
            let idx = (y * W + x) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 0xFF;
        }
    }
    Icon::from_rgba(rgba, W as u32, W as u32)
        .map_err(|e| format!("Failed to construct tray icon: {e}"))
}

/// Returns `(left, top, right, bottom)` physical work-area pixels of the active monitor.
#[cfg(target_os = "windows")]
pub fn active_monitor_work_area() -> Option<(f32, f32, f32, f32)> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    unsafe {
        let hwnd = GetForegroundWindow();
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon.is_null() {
            return None;
        }
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut info) == 0 {
            return None;
        }
        let r = info.rcWork;
        Some((r.left as f32, r.top as f32, r.right as f32, r.bottom as f32))
    }
}

#[cfg(not(target_os = "windows"))]
pub fn active_monitor_work_area() -> Option<(f32, f32, f32, f32)> {
    None
}

/// Marks the floating dictation pill HWND (verified owned by this PID) as non-activating
/// so clicking Cancel/Done keeps cursor focus inside the user's target application.
#[cfg(target_os = "windows")]
pub fn apply_pill_noactivate(window_title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongW, GetWindowThreadProcessId, SetWindowLongW, GWL_EXSTYLE,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    let wide: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0_u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != std::process::id() {
            return;
        }
        let current = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let desired = current | (WS_EX_NOACTIVATE as i32) | (WS_EX_TOOLWINDOW as i32);
        if current != desired {
            SetWindowLongW(hwnd, GWL_EXSTYLE, desired);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_pill_noactivate(_window_title: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockPasteBackend {
        clipboard: Option<String>,
        events: Vec<String>,
        fail_ctrl_v: bool,
    }

    impl PasteBackend for MockPasteBackend {
        fn read_text(&mut self) -> Result<Option<String>, String> {
            self.events.push("read".to_string());
            Ok(self.clipboard.clone())
        }

        fn write_text(&mut self, text: &str) -> Result<(), String> {
            self.events.push(format!("write:{text}"));
            self.clipboard = Some(text.to_string());
            Ok(())
        }

        fn send_ctrl_v(&mut self) -> Result<(), String> {
            self.events.push("ctrl+v".to_string());
            if self.fail_ctrl_v {
                return Err("SendInput blocked".to_string());
            }
            Ok(())
        }

        fn sleep(&self, duration: Duration) {
            let _ = duration;
        }
    }

    #[test]
    fn paste_and_restore_follows_exact_sequence_and_restores_clipboard() {
        let mut backend = MockPasteBackend {
            clipboard: Some("original".to_string()),
            events: Vec::new(),
            fail_ctrl_v: false,
        };
        paste_and_restore_with(&mut backend, "transcript", true, 45).unwrap();
        assert_eq!(backend.clipboard.as_deref(), Some("original"));
        assert_eq!(
            backend.events,
            vec!["read", "write:transcript", "ctrl+v", "write:original"]
        );
    }

    #[test]
    fn paste_failure_still_restores_clipboard_and_surfaces_error() {
        let mut backend = MockPasteBackend {
            clipboard: Some("keep-me".to_string()),
            events: Vec::new(),
            fail_ctrl_v: true,
        };
        let err = paste_and_restore_with(&mut backend, "hello", true, 45).unwrap_err();
        assert!(err.contains("SendInput blocked"));
        assert_eq!(backend.clipboard.as_deref(), Some("keep-me"));
    }

    #[test]
    fn paste_without_restore_leaves_transcript_on_clipboard() {
        let mut backend = MockPasteBackend {
            clipboard: Some("old".to_string()),
            events: Vec::new(),
            fail_ctrl_v: false,
        };
        paste_and_restore_with(&mut backend, "new text", false, 0).unwrap();
        assert_eq!(backend.clipboard.as_deref(), Some("new text"));
        assert_eq!(backend.events, vec!["write:new text", "ctrl+v"]);
    }

    #[test]
    fn paste_rejects_empty_text() {
        let mut backend = MockPasteBackend {
            clipboard: None,
            events: Vec::new(),
            fail_ctrl_v: false,
        };
        assert!(paste_and_restore_with(&mut backend, "", true, 10).is_err());
    }

    #[test]
    fn normalize_hotkey_handles_common_shortcuts() {
        assert_eq!(
            normalize_hotkey_spec("Ctrl+Space").unwrap(),
            "control+Space"
        );
        assert_eq!(
            normalize_hotkey_spec("Ctrl+Shift+d").unwrap(),
            "control+shift+KeyD"
        );
        assert_eq!(normalize_hotkey_spec("Alt+F9").unwrap(), "alt+F9");
        assert!(parse_hotkey("Ctrl+Space").is_ok());
        assert!(normalize_hotkey_spec("   ").is_err());
        assert!(normalize_hotkey_spec("Bogus+Space").is_err());
    }
}
