//! What is asked about this PC. (`is_blackwell_adapter` and `on_wine` are those of Classic's `larp-gpu`, `host.rs`: the shader pack is named by their
//! answers, so they must stay the same.)

/// Whether an NVIDIA card is of the Blackwell generation, by its name.
pub(crate) fn is_blackwell_adapter(nvidia: bool, name: &str) -> bool {
    if !nvidia {
        return false;
    }
    let name = name.to_ascii_uppercase();
    let mut words = name.split_ascii_whitespace();
    words.clone().any(|word| word == "BLACKWELL")
        || (!words.clone().any(|word| matches!(word, "ADA" | "QUADRO"))
            && words.any(|word| word == "RTX")
            && words.next().is_some_and(|model| {
                let digits = model.strip_suffix("TI").or_else(|| model.strip_suffix('D')).unwrap_or(model);
                matches!(digits.as_bytes(), [b'5', b'0', b'1'..=b'9', b'0'..=b'9'])
            }))
}

/// Whether Windows is Wine: its ntdll has an export of its own.
pub(crate) fn on_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WINE.get_or_init(|| {
        // SAFETY: plain lookups in ntdll, always loaded.
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blackwell_cards_are_known_by_name() {
        for name in ["NVIDIA GeForce RTX 5060", "NVIDIA GeForce RTX 5070 Ti", "NVIDIA GeForce RTX 5090 D", "NVIDIA GeForce RTX 5090D", "NVIDIA RTX PRO 6000 Blackwell"] {
            assert!(is_blackwell_adapter(true, name), "{name}");
            assert!(!is_blackwell_adapter(false, name), "{name}");
        }
        for name in ["NVIDIA GeForce RTX 4060", "NVIDIA RTX 5000 Ada Generation", "Quadro RTX 5000", "NVIDIA GeForce GTX 1050", ""] {
            assert!(!is_blackwell_adapter(true, name), "{name}");
        }
    }
}
