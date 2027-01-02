//! What the Windows error codes seen when a mod library fails to load mean.
//! Std only, so that every program that loads or checks mods can share it.

/// What the usual `LoadLibraryW` errors mean for a mod.
pub fn error_meaning(code: u32) -> Option<&'static str> {
    match code {
        5 => Some("access to it was denied"),
        32 => Some("another program is using the file"),
        33 => Some("another program has locked part of the file"),
        87 => Some("Windows does not accept how it was asked for, for example by a relative path"),
        126 => Some("a DLL it depends on was not found"),
        127 => Some("a function it needs is missing from a DLL it depends on"),
        193 => Some("not a valid 64-bit Windows DLL"),
        206 => Some("its path is too long; move Tequila to a folder with a shorter path"),
        225 => Some("an antivirus blocked it as a virus or unwanted software"),
        577 => Some("Windows cannot verify its digital signature"),
        998 => Some("it accessed memory it may not while loading"),
        1114 => Some("its own startup code (DllMain) failed"),
        1260 => Some("a group policy of Windows blocked it"),
        1455 => Some("there is not enough memory: the paging file is too small"),
        4551 => Some("an application control policy of Windows blocked it"),
        14001 => Some(
            "its side-by-side configuration is wrong; a Visual C++ runtime it needs is probably missing",
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::error_meaning;

    #[test]
    fn names_every_known_code_and_no_success() {
        for code in [
            5, 32, 33, 87, 126, 127, 193, 206, 225, 577, 998, 1114, 1260, 1455, 4551, 14001,
        ] {
            assert!(error_meaning(code).is_some_and(|m| !m.is_empty()), "{code}");
        }
        assert_eq!(error_meaning(0), None);
    }
}
