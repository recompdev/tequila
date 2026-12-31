//! In-process display language. Protocol text and saved option values are kept in English.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

pub const LANGUAGE: &str = "LARP_LANGUAGE";
/// Maximum size of an external `<exe_dir>/locales/<lang>.json` override file.
const MAX_OVERRIDE_BYTES: u64 = 2 * 1024 * 1024;
/// Upper bound on interned override strings returned as `&'static str`.
const MAX_INTERN_BYTES: usize = 2 * 1024 * 1024;

struct Catalog {
    tag: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    messages: &'static [(&'static str, &'static str)],
}

impl Catalog {
    fn message(&self, key: &str) -> Option<&'static str> {
        let index = self.messages.binary_search_by_key(&key, |&(key, _)| key).ok()?;
        Some(self.messages[index].1)
    }
}

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

const UNSET: usize = usize::MAX;
static SELECTED: AtomicUsize = AtomicUsize::new(UNSET);

fn find_index(tag: &str) -> Option<usize> {
    let tag = tag.trim().split(['.', '@']).next().unwrap_or_default();
    let tag = if tag.contains('_') { Cow::Owned(tag.replace('_', "-")) } else { Cow::Borrowed(tag) };
    let mut candidate = tag.as_ref();
    loop {
        if let Some(index) = CATALOGS
            .iter()
            .position(|locale| {
                locale.tag.eq_ignore_ascii_case(candidate)
                    || locale.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(candidate))
            })
        {
            return Some(index);
        }
        (candidate, _) = candidate.rsplit_once('-')?;
    }
}

pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATALOGS.iter().map(|locale| (locale.tag, locale.name))
}

pub fn language_tag(tag: &str) -> Option<&'static str> {
    find_index(tag).map(|idx| CATALOGS[idx].tag)
}

pub fn language_name(tag: &str) -> Option<&'static str> {
    find_index(tag).map(|idx| CATALOGS[idx].name)
}

fn select_index<T: AsRef<str>>(
    explicit: Option<&str>,
    env: Option<&str>,
    system: impl IntoIterator<Item = T>,
) -> usize {
    fn non_empty(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|tag| !tag.is_empty())
    }
    let idx = match non_empty(explicit).or_else(|| non_empty(env)) {
        Some(tag) if !tag.eq_ignore_ascii_case("auto") && !tag.eq_ignore_ascii_case("system") => find_index(tag),
        _ => system.into_iter().find_map(|tag| find_index(tag.as_ref())),
    };
    idx.unwrap_or(ENGLISH)
}

pub fn initialize(explicit: Option<&str>) {
    let specified = explicit.map(str::trim).filter(|tag| !tag.is_empty());
    let env = specified.is_none().then(|| std::env::var(LANGUAGE).ok()).flatten();
    let system = std::iter::once_with(system_languages).flatten();
    let idx = select_index(specified, env.as_deref(), system);
    SELECTED.store(idx, Ordering::Release);
    load_override(CATALOGS[idx].tag);
}

/// Switches the active language at runtime (for example from the F10 settings menu).
/// Passing `None`, `"auto"`, or `"system"` gives what the next start will have: `LARP_LANGUAGE`, else the OS language.
pub fn set_language(tag: Option<&str>) {
    initialize(tag.map(str::trim).filter(|t| !t.eq_ignore_ascii_case("auto") && !t.eq_ignore_ascii_case("system")));
}

// ---- Optional runtime override from `<exe_dir>/locales/<lang>.json` -------------------------

#[derive(Default)]
struct OverrideState {
    tag: &'static str,
    messages: BTreeMap<String, String>,
    interned: BTreeMap<(String, String), &'static str>,
    interned_bytes: usize,
}

static HAS_OVERRIDE: AtomicBool = AtomicBool::new(false);
static OVERRIDE: OnceLock<RwLock<OverrideState>> = OnceLock::new();

fn override_lock() -> &'static RwLock<OverrideState> {
    OVERRIDE.get_or_init(|| RwLock::new(OverrideState::default()))
}

fn override_candidates(exe_dir: &Path, tag: &str) -> [PathBuf; 2] {
    let file = format!("{tag}.json");
    [
        exe_dir.join("locales").join(&file),
        exe_dir.join("native").join("locales").join(file),
    ]
}

fn read_override_file(path: &Path) -> Option<BTreeMap<String, String>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_OVERRIDE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    parse_override_json(&text)
}

fn load_override_from_dir(exe_dir: &Path, tag: &'static str) -> Option<BTreeMap<String, String>> {
    for path in override_candidates(exe_dir, tag) {
        if let Some(messages) = read_override_file(&path) {
            return Some(messages);
        }
    }
    None
}

fn apply_override(tag: &'static str, messages: Option<BTreeMap<String, String>>) {
    let mut guard = override_lock().write().unwrap_or_else(|e| e.into_inner());
    match messages.filter(|m| !m.is_empty()) {
        Some(messages) => {
            guard.tag = tag;
            guard.messages = messages;
            HAS_OVERRIDE.store(true, Ordering::Release);
        }
        None => {
            guard.tag = "";
            guard.messages.clear();
            HAS_OVERRIDE.store(false, Ordering::Release);
        }
    }
}

fn load_override(tag: &'static str) {
    let loaded = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| load_override_from_dir(dir, tag)))
        .flatten();
    apply_override(tag, loaded);
}

fn override_lookup_static(tag: &str, key: &str) -> Option<&'static str> {
    if !HAS_OVERRIDE.load(Ordering::Acquire) {
        return None;
    }
    // Fast path: check already-interned entry under a read lock.
    {
        let guard = override_lock().read().unwrap_or_else(|e| e.into_inner());
        if guard.tag != tag {
            return None;
        }
        let val = guard.messages.get(key)?;
        if let Some(&interned) = guard.interned.get(&(key.to_owned(), val.clone())) {
            return Some(interned);
        }
    }
    // Slow path: intern once under write lock (capped at MAX_INTERN_BYTES).
    let mut guard = override_lock().write().unwrap_or_else(|e| e.into_inner());
    if guard.tag != tag {
        return None;
    }
    let val = guard.messages.get(key)?.clone();
    let cache_key = (key.to_owned(), val);
    if let Some(&interned) = guard.interned.get(&cache_key) {
        return Some(interned);
    }
    let cost = cache_key.0.len() + cache_key.1.len();
    if guard.interned_bytes.saturating_add(cost) > MAX_INTERN_BYTES {
        return None;
    }
    let leaked: &'static str = Box::leak(cache_key.1.clone().into_boxed_str());
    guard.interned_bytes += cost;
    guard.interned.insert(cache_key, leaked);
    Some(leaked)
}

fn override_lookup_cow(tag: &str, key: &str) -> Option<Cow<'static, str>> {
    if !HAS_OVERRIDE.load(Ordering::Acquire) {
        return None;
    }
    let guard = override_lock().read().unwrap_or_else(|e| e.into_inner());
    if guard.tag != tag {
        return None;
    }
    guard.messages.get(key).cloned().map(Cow::Owned)
}

/// Zero-dependency parser for external override JSON files. Accepts either:
/// - full catalog format (`{"tag": "...", "name": "...", "messages": { ... }}`), or
/// - flat override map (`{"menu.f10.tab.display": "Pantalla", ...}`).
fn parse_override_json(src: &str) -> Option<BTreeMap<String, String>> {
    struct Json<'a> {
        src: &'a [u8],
        pos: usize,
    }
    impl<'a> Json<'a> {
        fn new(src: &'a str) -> Self {
            let src = src.strip_prefix('\u{feff}').unwrap_or(src);
            Self { src: src.as_bytes(), pos: 0 }
        }
        fn skip_ws(&mut self) {
            while matches!(self.src.get(self.pos), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.pos += 1;
            }
        }
        fn peek(&mut self) -> Option<u8> {
            self.skip_ws();
            self.src.get(self.pos).copied()
        }
        fn eat(&mut self, b: u8) -> bool {
            if self.peek() == Some(b) {
                self.pos += 1;
                true
            } else {
                false
            }
        }
        fn hex4(&mut self) -> Option<u16> {
            let mut val = 0u16;
            for _ in 0..4 {
                let b = *self.src.get(self.pos)?;
                self.pos += 1;
                let d = match b {
                    b'0'..=b'9' => b - b'0',
                    b'a'..=b'f' => b - b'a' + 10,
                    b'A'..=b'F' => b - b'A' + 10,
                    _ => return None,
                };
                val = (val << 4) | u16::from(d);
            }
            Some(val)
        }
        fn string(&mut self) -> Option<String> {
            if !self.eat(b'"') {
                return None;
            }
            let mut out = String::new();
            while self.pos < self.src.len() {
                let b = self.src[self.pos];
                if b == b'"' {
                    self.pos += 1;
                    return Some(out);
                }
                if b == b'\\' {
                    self.pos += 1;
                    let esc = *self.src.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.src.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.pos += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                out.push(char::from_u32(cp)?);
                            } else {
                                out.push(char::from_u32(u32::from(code))?);
                            }
                        }
                        _ => return None,
                    }
                    continue;
                }
                if b < 0x20 {
                    return None;
                }
                let ch = std::str::from_utf8(&self.src[self.pos..]).ok()?.chars().next()?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
            None
        }
        fn string_array(&mut self) -> Option<()> {
            if !self.eat(b'[') {
                return None;
            }
            if self.eat(b']') {
                return Some(());
            }
            loop {
                let _ = self.string()?;
                if self.eat(b',') {
                    continue;
                }
                return self.eat(b']').then_some(());
            }
        }
        fn string_map(&mut self) -> Option<BTreeMap<String, String>> {
            if !self.eat(b'{') {
                return None;
            }
            let mut map = BTreeMap::new();
            if self.eat(b'}') {
                return Some(map);
            }
            loop {
                let k = self.string()?;
                if !self.eat(b':') {
                    return None;
                }
                let v = self.string()?;
                map.insert(k, v);
                if self.eat(b',') {
                    continue;
                }
                return self.eat(b'}').then_some(map);
            }
        }
        fn parse_root(&mut self) -> Option<BTreeMap<String, String>> {
            if !self.eat(b'{') {
                return None;
            }
            if self.eat(b'}') {
                return self.peek().is_none().then(BTreeMap::new);
            }
            let mut flat = BTreeMap::new();
            let mut nested = None;
            let mut saw_catalog_field = false;
            loop {
                let key = self.string()?;
                if !self.eat(b':') {
                    return None;
                }
                match self.peek()? {
                    b'"' => {
                        let val = self.string()?;
                        if matches!(key.as_str(), "tag" | "name") {
                            saw_catalog_field = true;
                        } else {
                            flat.insert(key, val);
                        }
                    }
                    b'[' if key == "aliases" => {
                        saw_catalog_field = true;
                        self.string_array()?;
                    }
                    b'{' if key == "messages" => {
                        saw_catalog_field = true;
                        nested = Some(self.string_map()?);
                    }
                    _ => return None,
                }
                if self.eat(b',') {
                    continue;
                }
                if !self.eat(b'}') || self.peek().is_some() {
                    return None;
                }
                break;
            }
            if saw_catalog_field {
                nested
            } else {
                Some(flat)
            }
        }
    }
    Json::new(src).parse_root()
}

#[cfg(windows)]
fn system_languages() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, names: *mut u16, size: *mut u32) -> i32;
    }

    const MUI_LANGUAGE_NAME: u32 = 8;
    let (mut count, mut size) = (0, 0);
    // SAFETY: a null buffer queries the required count of UTF-16 units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut size) } == 0 {
        return Vec::new();
    }
    let mut names = vec![0; size as usize];
    // SAFETY: the UTF-16 output buffer contains size units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut size) } == 0 {
        return Vec::new();
    }
    names
        .split(|&unit| unit == 0)
        .take_while(|tag| !tag.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(not(windows))]
fn system_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|tag| !tag.is_empty()))
        .into_iter()
        .collect()
}

thread_local! {
    /// Whether this thread reads English whatever language is shown ([`in_english`]).
    static IN_ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What `f` gives with every text it asks for in English, on this thread alone.
/// The language shown stays as it is.
pub fn in_english<R>(f: impl FnOnce() -> R) -> R {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            IN_ENGLISH.set(self.0);
        }
    }
    let _back = Back(IN_ENGLISH.replace(true));
    f()
}

fn current_catalog() -> &'static Catalog {
    if IN_ENGLISH.get() {
        return &CATALOGS[ENGLISH];
    }
    let idx = SELECTED.load(Ordering::Acquire);
    if idx < CATALOGS.len() {
        &CATALOGS[idx]
    } else {
        &CATALOGS[ENGLISH]
    }
}

pub fn language() -> &'static str {
    current_catalog().tag
}

pub fn lookup(key: &str) -> Option<&'static str> {
    let selected = current_catalog();
    if !IN_ENGLISH.get()
        && let Some(text) = override_lookup_static(selected.tag, key)
    {
        return Some(text);
    }
    lookup_in(selected, key)
}

pub fn lookup_cow(key: &str) -> Option<Cow<'static, str>> {
    let selected = current_catalog();
    if !IN_ENGLISH.get()
        && let Some(text) = override_lookup_cow(selected.tag, key)
    {
        return Some(text);
    }
    lookup_in(selected, key).map(Cow::Borrowed)
}

pub fn text(key: &str) -> &str {
    lookup(key).unwrap_or(key)
}

fn lookup_in(selected: &'static Catalog, key: &str) -> Option<&'static str> {
    selected.message(key).or_else(|| CATALOGS[ENGLISH].message(key))
}

fn format_template(mut message: &str, args: &[&dyn Display]) -> String {
    use std::fmt::Write;

    let mut out = String::with_capacity(message.len());
    while let Some((before, rest)) = message.split_once('{') {
        out.push_str(before);
        if let Some((index, after)) = rest.split_once('}')
            && let Ok(index) = index.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            write!(out, "{value}").unwrap();
            message = after;
        } else {
            out.push('{');
            message = rest;
        }
    }
    out.push_str(message);
    out
}

pub fn format(key: &str, args: &[&dyn Display]) -> String {
    let message = lookup_cow(key);
    format_template(message.as_deref().unwrap_or(key), args)
}

/// Terminal / overlay column width of a single Unicode scalar value:
/// 2 for CJK / full-width characters, 1 for ASCII and European Latin.
pub fn char_width(c: char) -> usize {
    let cp = c as u32;
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
    ) {
        2
    } else {
        1
    }
}

/// Total overlay column width of `text`.
pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn tags_normalise_separators_encodings_aliases_and_subtags() {
        assert_eq!(language_tag("en"), Some("en"));
        assert_eq!(language_tag("en-GB"), Some("en"));
        assert_eq!(language_tag("en_US.UTF-8"), Some("en"));
        assert_eq!(language_tag("cs"), Some("cs"));
        assert_eq!(language_tag("cs-CZ"), Some("cs"));
        assert_eq!(language_tag("cs_CZ.UTF-8"), Some("cs"));
        assert_eq!(language_name("cs"), Some("Čeština"));
        assert_eq!(language_tag("de-AT"), Some("de"));
        assert_eq!(language_tag("fr-CA"), Some("fr"));
        assert_eq!(language_tag("es-ES"), Some("es"));
        assert_eq!(language_tag("es_MX.UTF-8"), Some("es"));
        assert_eq!(language_tag("pl-PL"), Some("pl"));
        assert_eq!(language_tag("pt"), Some("pt-BR"));
        assert_eq!(language_tag("pt-BR"), Some("pt-BR"));
        assert_eq!(language_tag("pt_BR.UTF-8"), Some("pt-BR"));
        assert_eq!(language_tag("ru"), Some("ru"));
        assert_eq!(language_tag("ru-RU"), Some("ru"));
        assert_eq!(language_tag("ru_RU.UTF-8"), Some("ru"));
        assert_eq!(language_tag("tr-TR"), Some("tr"));
        assert_eq!(language_tag("vi-VN"), Some("vi"));
        assert_eq!(language_name("vi"), Some("Tiếng Việt"));
        assert_eq!(language_tag("ZH_cn.UTF-8@Hans"), Some("zh-CN"));
        assert_eq!(language_tag("zh-Hant-TW"), Some("zh-TW"));
        assert_eq!(language_tag("zh-HK"), Some("zh-TW"));
        assert_eq!(language_tag("  zh-CN  "), Some("zh-CN"));
        assert_eq!(language_tag(""), None);
        assert_eq!(language_tag("xx-YY"), None);
    }

    #[test]
    fn explicit_overrides_environment_and_system_while_auto_uses_system() {
        let tag = |idx: usize| CATALOGS[idx].tag;

        assert_eq!(tag(select_index(Some("en"), Some("zh-CN"), ["zh-CN"])), "en");
        assert_eq!(tag(select_index(Some("   "), Some("zh-CN"), ["en"])), "zh-CN");
        assert_eq!(
            tag(select_index(Some("auto"), Some("en"), ["xx_YY.UTF-8", "zh_CN.UTF-8"])),
            "zh-CN"
        );
        assert_eq!(tag(select_index(None, Some("SYSTEM"), ["de-DE"])), "de");
        assert_eq!(tag(select_index(None, None, ["cs-CZ", "en-US"])), "cs");
        // An unknown explicit tag falls back to English rather than picking a different language.
        assert_eq!(tag(select_index(Some("xx-YY"), Some("zh-CN"), ["zh-CN"])), "en");
    }

    #[test]
    fn templates_replace_numbered_arguments_and_keep_other_braces_literal() {
        assert_eq!(
            format_template("{1} of {0} ({0} again)", &[&"two", &1]),
            "1 of two (two again)"
        );
        assert_eq!(
            format_template("missing {2}, named {name}, trailing {", &[&"a"]),
            "missing {2}, named {name}, trailing {"
        );
    }

    #[test]
    fn display_width_counts_cjk_double_and_latin_single() {
        assert_eq!(display_width("Settings"), 8);
        assert_eq!(display_width("Français / Türkçe / Łódź"), 24);
        assert_eq!(display_width("设置 Settings"), 13);
        assert_eq!(display_width("繁體中文"), 8);
    }

    #[test]
    fn external_override_loads_both_formats_falls_back_and_rejects_bad_files() {
        // Test parsing both full catalog format and flat key/value map format.
        let catalog = r#"{"tag":"es","name":"Español","aliases":["es-ES"],"messages":{"menu.f10.mods.tab":"Modificaciones","greeting":"¡Hola, {0}!"}}"#;
        let parsed = parse_override_json(catalog).unwrap();
        assert_eq!(parsed.get("menu.f10.mods.tab").map(String::as_str), Some("Modificaciones"));
        assert_eq!(parsed.get("greeting").map(String::as_str), Some("¡Hola, {0}!"));

        let flat = "\u{feff}{\"menu.f10.mods.tab\": \"Módulos\", \"cjk\": \"设置\"}";
        let parsed_flat = parse_override_json(flat).unwrap();
        assert_eq!(parsed_flat.get("menu.f10.mods.tab").map(String::as_str), Some("Módulos"));
        assert_eq!(parsed_flat.get("cjk").map(String::as_str), Some("设置"));

        assert!(parse_override_json("{bad json").is_none());
        assert!(parse_override_json(r#"{"k": 123}"#).is_none());
        assert!(parse_override_json(r#"{"tag":"es","name":"Español"}"#).is_none());

        // Test live directory loading, size cap, and runtime fallback to embedded -> English.
        let dir = std::env::temp_dir().join(format!("larp-i18n-override-{}", std::process::id()));
        let locales = dir.join("locales");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&locales).unwrap();

        let prev_idx = SELECTED.load(Ordering::Acquire);
        let es_idx = find_index("es").unwrap();
        SELECTED.store(es_idx, Ordering::Release);

        // Oversized file falls back silently.
        let huge = format!("{{\"menu.f10.mods.tab\":\"{}\"}}", "x".repeat(MAX_OVERRIDE_BYTES as usize + 1));
        std::fs::write(locales.join("es.json"), huge).unwrap();
        assert!(load_override_from_dir(&dir, "es").is_none());

        // Valid partial override overrides its key while other keys fall back to embedded catalog.
        std::fs::write(locales.join("es.json"), r#"{"menu.f10.mods.tab":"Mis Mods"}"#).unwrap();
        let loaded = load_override_from_dir(&dir, "es");
        assert!(loaded.is_some());
        apply_override("es", loaded);
        assert_eq!(text("menu.f10.mods.tab"), "Mis Mods");
        assert_eq!(lookup_cow("menu.f10.mods.tab").as_deref(), Some("Mis Mods"));
        // Unoverridden key falls back to embedded Spanish catalog.
        assert_eq!(Some(text("look.search.hint")), CATALOGS[es_idx].message("look.search.hint"));
        // `in_english` bypasses override and returns embedded English.
        assert_eq!(in_english(|| text("menu.f10.mods.tab").to_owned()), "Mods");

        // Clean up global state and temp dir.
        apply_override("", None);
        SELECTED.store(prev_idx, Ordering::Release);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn english_is_read_on_request_and_the_language_shown_comes_back() {
        let shown = language();
        let key = "look.search.hint";
        let (tag, hint) = in_english(|| (in_english(language), text(key).to_owned()));
        assert_eq!(tag, "en");
        assert_eq!(Some(hint.as_str()), CATALOGS[ENGLISH].message(key));
        assert_eq!(language(), shown);
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        let mut set = BTreeSet::new();
        let mut rest = text;
        while let Some((_, after_open)) = rest.split_once('{') {
            if let Some((token, after_close)) = after_open.split_once('}') {
                set.insert(token);
                rest = after_close;
            } else {
                break;
            }
        }
        set
    }

    #[test]
    fn every_catalog_is_sorted_unique_complete_and_keeps_english_placeholders() {
        let english = &CATALOGS[ENGLISH];
        assert_eq!(CATALOGS.len(), 13, "expected 13 bundled languages");
        let mut seen_names = Vec::<&str>::new();
        for locale in CATALOGS {
            for id in std::iter::once(locale.tag).chain(locale.aliases.iter().copied()) {
                assert!(
                    !seen_names.iter().any(|prev| prev.eq_ignore_ascii_case(id)),
                    "duplicate locale tag or alias {id:?}"
                );
                seen_names.push(id);
            }
            for pair in locale.messages.windows(2) {
                assert!(
                    pair[0].0 < pair[1].0,
                    "{}: unsorted keys {:?} >= {:?}",
                    locale.tag,
                    pair[0].0,
                    pair[1].0
                );
            }
            assert_eq!(
                locale.messages.len(),
                english.messages.len(),
                "{}: must translate every English key (got {} of {})",
                locale.tag,
                locale.messages.len(),
                english.messages.len()
            );
            for &(key, translated) in locale.messages {
                let base = english
                    .message(key)
                    .unwrap_or_else(|| panic!("{}: key {key:?} missing in English", locale.tag));
                assert_eq!(
                    placeholders(translated),
                    placeholders(base),
                    "{}: placeholder mismatch on {key:?}",
                    locale.tag
                );
            }
        }
    }
}
