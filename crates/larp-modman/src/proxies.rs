//! The proxy DLLs that Classic and Native both know: drop-ins that take the name of a system DLL. One table, so that both engines, the launcher and
//! manifest routing agree on which names these are and how each is loaded. Std only.

/// What a proxy stands in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    Input,
    Loader,
    Graphics,
}

/// How a proxy gets into the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadMode {
    /// It lies in the Tequila folder and is loaded by its full path, also by a program in a folder below it.
    ExplicitRoot,
    /// Windows finds it by name, so it must lie beside the program that runs.
    WindowsSearch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proxy {
    /// The file name, in small letters.
    pub name: &'static str,
    pub kind: ProxyKind,
    pub load_mode: LoadMode,
}

const fn proxy(name: &'static str, kind: ProxyKind, load_mode: LoadMode) -> Proxy {
    Proxy {
        name,
        kind,
        load_mode,
    }
}

/// Every known proxy. The explicitly loaded ones are in the order they load in.
pub const PROXIES: [Proxy; 6] = [
    proxy("xinput1_4.dll", ProxyKind::Input, LoadMode::ExplicitRoot),
    proxy("winmm.dll", ProxyKind::Loader, LoadMode::ExplicitRoot),
    proxy("dinput8.dll", ProxyKind::Input, LoadMode::ExplicitRoot),
    proxy("version.dll", ProxyKind::Loader, LoadMode::ExplicitRoot),
    proxy("dxgi.dll", ProxyKind::Graphics, LoadMode::WindowsSearch),
    proxy("d3d12.dll", ProxyKind::Graphics, LoadMode::WindowsSearch),
];

/// The proxy of this bare file name, in any case.
pub fn find(name: &str) -> Option<&'static Proxy> {
    PROXIES
        .iter()
        .find(|proxy| proxy.name.eq_ignore_ascii_case(name))
}

pub fn is_known_proxy(name: &str) -> bool {
    find(name).is_some()
}

/// Whether `name` is a known proxy that is loaded by its full path from the Tequila folder.
pub fn requires_explicit_root_load(name: &str) -> bool {
    find(name).is_some_and(|proxy| proxy.load_mode == LoadMode::ExplicitRoot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_each_name_once_with_its_kind_and_load_mode() {
        use LoadMode::{ExplicitRoot, WindowsSearch};
        use ProxyKind::{Graphics, Input, Loader};
        let expected = [
            ("xinput1_4.dll", Input, ExplicitRoot),
            ("winmm.dll", Loader, ExplicitRoot),
            ("dinput8.dll", Input, ExplicitRoot),
            ("version.dll", Loader, ExplicitRoot),
            ("dxgi.dll", Graphics, WindowsSearch),
            ("d3d12.dll", Graphics, WindowsSearch),
        ];
        assert_eq!(PROXIES.map(|p| (p.name, p.kind, p.load_mode)), expected);
    }

    #[test]
    fn names_match_in_any_case_and_only_as_bare_names() {
        assert!(is_known_proxy("WinMM.dll"));
        assert_eq!(find("DXGI.DLL").map(|p| p.kind), Some(ProxyKind::Graphics));
        for other in [
            "",
            "winmm",
            "mods/winmm.dll",
            "..\\version.dll",
            "vise_core.dll",
            "winmm.dll ",
        ] {
            assert!(!is_known_proxy(other), "{other}");
        }
    }

    #[test]
    fn only_explicit_proxies_require_a_root_load() {
        assert!(requires_explicit_root_load("XINPUT1_4.dll"));
        assert!(requires_explicit_root_load("version.dll"));
        assert!(!requires_explicit_root_load("dxgi.dll"));
        assert!(!requires_explicit_root_load("d3d12.dll"));
        assert!(!requires_explicit_root_load("other.dll"));
    }
}
