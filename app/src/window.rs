//! One reading voice per window: the window in the foreground picks the voice, so that
//! several threads read in turn can be told apart by ear.
//!
//! A window is known by its application and title. Titles carry parts that change on their
//! own (spinners, terminal sizes): they are removed, so that the same thread keeps its voice.

use crate::config::WindowVoicesConfig;

/// The window in the foreground.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundWindow {
    /// Application name ("Terminal", "WindowsTerminal").
    pub app: String,
    /// Window title, possibly empty.
    pub title: String,
}

impl ForegroundWindow {
    /// What identifies the window across readings: "Terminal — Fil A".
    pub fn key(&self) -> String {
        let app = self.app.trim();
        let title = clean_title(&self.title);
        match (app.is_empty(), title.is_empty()) {
            (_, true) => app.to_string(),
            (true, false) => title,
            (false, false) => format!("{app} — {title}"),
        }
    }
}

/// The voice chosen for a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    /// A voice of the list, as in the config ("estelle", "voices/ma_voix.wav").
    pub voice: String,
    /// Its rank in the list.
    pub rank: usize,
    /// The window was not known: the rank is to be saved.
    pub new: bool,
}

/// The voice of the window `key`. A new window gets the least used voice of the list, the
/// first one on a tie: the voices go round in their order. `None` when the list is empty.
pub fn assign(config: &mut WindowVoicesConfig, key: &str) -> Option<Assignment> {
    let count = config.voices.len();
    if count == 0 {
        return None;
    }
    if let Some(&rank) = config.assigned.get(key)
        && rank < count
    {
        return Some(Assignment { voice: config.voices[rank].clone(), rank, new: false });
    }
    let mut uses = vec![0usize; count];
    for &rank in config.assigned.values() {
        if rank < count {
            uses[rank] += 1;
        }
    }
    let rank = (0..count).min_by_key(|&rank| uses[rank]).expect("the list is not empty");
    config.assigned.insert(key.to_string(), rank);
    Some(Assignment { voice: config.voices[rank].clone(), rank, new: true })
}

/// The title without what changes while the window stays the same thread:
/// - symbols and emoji, such as the spinner of a running command ("⠂", "✳");
/// - terminal sizes ("80×24");
/// - counters of unread messages or notifications ("(3)" in browsers, mail, chats);
/// - separators left alone by these removals.
fn clean_title(title: &str) -> String {
    let kept: String = title
        .chars()
        .map(|c| if is_kept(c) { c } else { ' ' })
        .collect();
    let words: Vec<&str> = kept.split_whitespace().filter(|word| !is_size(word) && !is_counter(word)).collect();
    let mut cleaned: Vec<&str> = Vec::new();
    for word in words {
        // No separator first, nor two in a row.
        if is_separator(word) && cleaned.last().is_none_or(|last| is_separator(last)) {
            continue;
        }
        cleaned.push(word);
    }
    while cleaned.last().is_some_and(|last| is_separator(last)) {
        cleaned.pop();
    }
    cleaned.join(" ")
}

fn is_kept(c: char) -> bool {
    c.is_alphanumeric()
        || c.is_ascii_punctuation()
        || matches!(c, '—' | '–' | '’' | '«' | '»' | '…' | '€' | '£' | '°' | '×')
}

/// "80×24", "120x40".
fn is_size(word: &str) -> bool {
    let Some((columns, rows)) = word.split_once(['×', 'x']) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    digits(columns) && digits(rows)
}

/// "(3)", "(109)".
fn is_counter(word: &str) -> bool {
    word.strip_prefix('(')
        .and_then(|w| w.strip_suffix(')'))
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

fn is_separator(word: &str) -> bool {
    word.chars().all(|c| matches!(c, '-' | '—' | '–' | '|' | '·' | ':' | '/' | '\\'))
}

/// The window in the foreground; `None` when it cannot be known (Linux). Without the
/// Accessibility permission, macOS gives the application but not the title.
pub fn foreground() -> Option<ForegroundWindow> {
    let window = platform::foreground();
    if window.is_none() {
        tracing::debug!("foreground window unknown");
    }
    window
}

/// The application in front from the workspace, its focused window's title through the
/// Accessibility API: SpeakWrite already needs this permission to simulate the copy shortcut.
/// Titles from the window list would ask for screen recording. The system-wide element's
/// focused application fails (`kAXErrorCannotComplete`, macOS 26) where the application's
/// own element answers.
#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;

    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::string::{CFString, CFStringRef};
    use objc2_app_kit::NSWorkspace;

    use super::ForegroundWindow;

    type AXError = i32;
    const SUCCESS: AXError = 0;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
        fn AXUIElementCopyAttributeValue(
            element: *const c_void,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        fn AXUIElementSetMessagingTimeout(element: *const c_void, seconds: f32) -> AXError;
    }

    pub fn foreground() -> Option<ForegroundWindow> {
        let (pid, app) = objc2::rc::autoreleasepool(|_| {
            let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            let name = app.localizedName().map(|name| name.to_string()).unwrap_or_default();
            Some((app.processIdentifier(), name))
        })?;
        if pid <= 0 {
            return Some(ForegroundWindow { app, title: String::new() });
        }
        // SAFETY: the element is owned (create rule) and released by `CFType`.
        let element = unsafe { CFType::wrap_under_create_rule(AXUIElementCreateApplication(pid)) };
        // An application that does not answer must not hold the reading: the default
        // timeout is 6 s.
        // SAFETY: valid element.
        unsafe { AXUIElementSetMessagingTimeout(element.as_CFTypeRef(), 0.3) };
        let title = match attribute(&element, "AXFocusedWindow") {
            Ok(window) => string_attribute(&window, "AXTitle").unwrap_or_default(),
            Err(error) => {
                // -25211: no Accessibility permission. -25212: no focused window.
                tracing::debug!(%app, error, "no focused window title");
                String::new()
            }
        };
        Some(ForegroundWindow { app, title })
    }

    fn attribute(element: &CFType, name: &'static str) -> Result<CFType, AXError> {
        let name = CFString::from_static_string(name);
        let mut value: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and attribute name; on success the value is owned by us.
        let error = unsafe {
            AXUIElementCopyAttributeValue(element.as_CFTypeRef(), name.as_concrete_TypeRef(), &mut value)
        };
        if error != SUCCESS || value.is_null() {
            return Err(error);
        }
        // SAFETY: "Copy" function: we own the returned reference.
        Ok(unsafe { CFType::wrap_under_create_rule(value) })
    }

    fn string_attribute(element: &CFType, name: &'static str) -> Option<String> {
        attribute(element, name).ok()?.downcast_into::<CFString>().map(|s| s.to_string())
    }
}

#[cfg(windows)]
mod platform {
    use std::path::Path;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    };

    use super::ForegroundWindow;

    pub fn foreground() -> Option<ForegroundWindow> {
        // SAFETY: plain Win32 calls; buffers are sized as passed, the handle is closed.
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return None;
            }
            let mut buffer = [0u16; 512];
            let len = GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32);
            let title = String::from_utf16_lossy(&buffer[..len.max(0) as usize]);

            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            let mut app = String::new();
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !process.is_null() {
                let mut path = [0u16; 1024];
                let mut size = path.len() as u32;
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut size) != 0 {
                    let path = String::from_utf16_lossy(&path[..size as usize]);
                    // "C:\...\WindowsTerminal.exe" -> "WindowsTerminal"
                    app = Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                }
                CloseHandle(process);
            }
            Some(ForegroundWindow { app, title })
        }
    }
}

/// X11 (`_NET_ACTIVE_WINDOW`) is possible but not done yet; Wayland has no generic way.
#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::ForegroundWindow;

    pub fn foreground() -> Option<ForegroundWindow> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn window(app: &str, title: &str) -> String {
        ForegroundWindow { app: app.into(), title: title.into() }.key()
    }

    #[test]
    fn keys_ignore_what_changes_on_its_own() {
        assert_eq!(window("Terminal", "✳ Fil A"), "Terminal — Fil A");
        assert_eq!(window("Terminal", "⠂ Fil A"), "Terminal — Fil A");
        assert_eq!(window("Terminal", "amaury — ✳ Fil A — claude — 80×24"), "Terminal — amaury — Fil A — claude");
        assert_eq!(window("Terminal", "amaury — ✳ Fil A — claude — 120×40"), "Terminal — amaury — Fil A — claude");
        assert_eq!(window("WindowsTerminal", "Fil B - Windows Terminal"), "WindowsTerminal — Fil B - Windows Terminal");
        assert_eq!(window("Safari", "🔴 Réunion d'équipe — 3 €"), "Safari — Réunion d'équipe — 3 €");
        assert_eq!(window("Finder", ""), "Finder");
        assert_eq!(window("Finder", "✳"), "Finder");
        assert_eq!(window("", "Notes"), "Notes");
        assert_eq!(window("Code", "main.rs — SpeakWrite"), "Code — main.rs — SpeakWrite");
        assert_eq!(
            window("Brave Browser", "(109) YouTube – Brave – Amaury"),
            "Brave Browser — YouTube – Brave – Amaury"
        );
        assert_eq!(window("Mail", "Réception (3) — Mail"), "Mail — Réception — Mail");
        assert_eq!(window("Notes", "Liste (v2)"), "Notes — Liste (v2)");
    }

    fn list(voices: &[&str]) -> WindowVoicesConfig {
        WindowVoicesConfig {
            enabled: true,
            voices: voices.iter().map(|v| v.to_string()).collect(),
            assigned: BTreeMap::new(),
        }
    }

    #[test]
    fn voices_go_round() {
        let mut config = list(&["estelle", "charles", "voices/moi.wav"]);
        let voice = |config: &mut WindowVoicesConfig, key| assign(config, key).unwrap().voice;
        assert_eq!(voice(&mut config, "A"), "estelle");
        assert_eq!(voice(&mut config, "B"), "charles");
        assert_eq!(voice(&mut config, "A"), "estelle");
        assert_eq!(voice(&mut config, "C"), "voices/moi.wav");
        // Back to the first voice once each one is used.
        assert_eq!(voice(&mut config, "D"), "estelle");
        assert_eq!(voice(&mut config, "E"), "charles");
        assert!(!assign(&mut config, "B").unwrap().new);
        assert!(assign(&mut config, "F").unwrap().new);
    }

    #[test]
    fn an_added_voice_goes_to_the_next_window() {
        let mut config = list(&["estelle", "charles"]);
        assign(&mut config, "A");
        assign(&mut config, "B");
        config.voices.push("cosette".into());
        assert_eq!(assign(&mut config, "C").unwrap().voice, "cosette");
        assert_eq!(assign(&mut config, "A").unwrap().voice, "estelle");
    }

    #[test]
    fn a_removed_voice_is_reassigned() {
        let mut config = list(&["estelle", "charles", "cosette"]);
        for key in ["A", "B", "C"] {
            assign(&mut config, key);
        }
        config.voices.pop();
        let c = assign(&mut config, "C").unwrap();
        assert!(c.new);
        assert!(c.rank < 2);
        config.voices.clear();
        assert!(assign(&mut config, "A").is_none());
    }
}
