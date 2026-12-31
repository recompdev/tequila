use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The English body of the game's own Quit Game screen.
const WARNING: &[u8] = b"Any unsaved progress will be lost.";

#[derive(Default)]
struct Text {
    checked: Option<Instant>,
    current: Option<String>,
    /// The title may retain a returned pointer after the lookup.
    strings: HashMap<String, CString>,
}

static TEXT: OnceLock<Mutex<Text>> = OnceLock::new();

pub(super) fn refresh() {
    if let Some(text) = TEXT.get() {
        text.lock().unwrap_or_else(PoisonError::into_inner).checked = None;
    }
}

fn with_autosave(warning: &CStr, autosave: &str) -> Option<CString> {
    (warning.to_bytes() == WARNING)
        .then(|| CString::new(format!("{}\n{autosave}", warning.to_string_lossy())).ok())
        .flatten()
}

/// Adds the autosave line to the original warning so the title lays out both lines itself.
///
/// # Safety
/// If non-null, the original text is a live NUL-terminated string returned by the title.
pub(super) unsafe fn append(original: *const c_char) -> *const c_char {
    if original.is_null() {
        return original;
    }
    // SAFETY: the title's text lookup returns either null or a NUL-terminated string.
    let warning = unsafe { CStr::from_ptr(original) };
    if warning.to_bytes() != WARNING {
        return original;
    }
    let mut text = TEXT.get_or_init(|| Mutex::new(Text::default())).lock().unwrap_or_else(PoisonError::into_inner);
    if text.checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
        let saved = crate::system::last_autosave().map(|at| (at, at.elapsed().unwrap_or_default().as_secs() / 60));
        text.current = Some(crate::panels::leave::autosave_text(saved));
        text.checked = Some(Instant::now());
    }

    let Text { current, strings, .. } = &mut *text;
    let Some(autosave) = current.as_ref() else { return original };
    if let Some(combined) = strings.get(autosave) {
        return combined.as_ptr();
    }
    let Some(combined) = with_autosave(warning, autosave) else { return original };
    if strings.is_empty() {
        tracing::info!("pause menu entries: added autosave to the native Quit Game warning");
    }
    let result = combined.as_ptr();
    strings.insert(autosave.clone(), combined);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_native_quit_warning_gets_an_autosave_line() {
        let original = c"Any unsaved progress will be lost.";
        let text = with_autosave(original, "Last autosave: 02:32 (12 min ago)").unwrap();
        assert_eq!(text.as_c_str(), c"Any unsaved progress will be lost.\nLast autosave: 02:32 (12 min ago)");
        assert!(with_autosave(c"QUIT GAME?", "Last autosave: unavailable").is_none());
    }
}
