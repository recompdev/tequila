//! The texts of the F1 menu: Darner's own in every language it has (`locales/*.json`), as a table in the program.
mod build_normals;
mod build_pictures;
mod build_vipt;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

struct Locale {
    tag: String,
    name: String,
    aliases: Vec<String>,
    messages: BTreeMap<String, String>,
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        Self { src: src.as_bytes(), pos: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.src.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.src.get(self.pos) {
            Some(&b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            Some(&b) => Err(format!("expected {:?} at byte {}, got {:?}", expected as char, self.pos, b as char)),
            None => Err(format!("expected {:?} at EOF", expected as char)),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = *self.src.get(self.pos).ok_or("unexpected EOF in \\u escape")?;
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err(format!("invalid hex digit {:?} in \\u escape", b as char)),
            };
            val = (val << 4) | u16::from(digit);
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.src.get(self.pos).ok_or("unexpected EOF after \\")?;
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
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.src.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("unpaired high surrogate in \\u escape".into());
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate in \\u escape".into());
                            }
                            let cp = 0x10000 + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            let ch = char::from_u32(cp).ok_or("invalid Unicode scalar value")?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(u32::from(code)).ok_or("invalid Unicode scalar value")?;
                            out.push(ch);
                        }
                    }
                    other => return Err(format!("unsupported escape \\{}", other as char)),
                }
                continue;
            }
            if b < 0x20 {
                return Err(format!("unescaped control byte 0x{b:02X} in string"));
            }
            let rest = std::str::from_utf8(&self.src[self.pos..]).map_err(|e| format!("invalid UTF-8: {e}"))?;
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Err("unterminated string".into())
    }

    fn parse_string_array(&mut self) -> Result<Vec<String>, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(items);
        }
        loop {
            items.push(self.parse_string()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(items);
                }
                other => return Err(format!("expected ',' or ']' in array, got {other:?}")),
            }
        }
    }

    fn parse_messages(&mut self) -> Result<BTreeMap<String, String>, String> {
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(map);
        }
        loop {
            let key = self.parse_string()?;
            self.expect(b':')?;
            let val = self.parse_string()?;
            if map.insert(key.clone(), val).is_some() {
                return Err(format!("duplicate message key {key:?}"));
            }
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(map);
                }
                other => return Err(format!("expected ',' or '}}' in messages, got {other:?}")),
            }
        }
    }

    fn parse_locale(&mut self) -> Result<Locale, String> {
        self.expect(b'{')?;
        let mut tag = None;
        let mut name = None;
        let mut aliases = Vec::new();
        let mut messages = None;

        if self.peek() != Some(b'}') {
            loop {
                let field = self.parse_string()?;
                self.expect(b':')?;
                match field.as_str() {
                    "tag" => tag = Some(self.parse_string()?),
                    "name" => name = Some(self.parse_string()?),
                    "aliases" => aliases = self.parse_string_array()?,
                    "messages" => messages = Some(self.parse_messages()?),
                    other => return Err(format!("unknown top-level field {other:?}")),
                }
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b'}') => {
                        self.pos += 1;
                        break;
                    }
                    other => return Err(format!("expected ',' or '}}' at top level, got {other:?}")),
                }
            }
        } else {
            self.pos += 1;
        }
        if self.peek().is_some() {
            return Err(format!("trailing content at byte {}", self.pos));
        }

        Ok(Locale {
            tag: tag.ok_or("missing \"tag\"")?,
            name: name.ok_or("missing \"name\"")?,
            aliases,
            messages: messages.ok_or("missing \"messages\"")?,
        })
    }
}

/// Whether the target is MinGW's (`x86_64-pc-windows-gnullvm`) and not MSVC's.
fn mingw() -> bool {
    std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "gnu")
}

/// `forward/nvngx.rs` as a library in `OUT_DIR`, which `render/neural_direct.rs` has in it. (As in Darner's build.)
fn forwarder(name: &str) {
    let source = format!("forward/{name}.rs");
    let module = format!("tequila_{name}");
    println!("cargo:rerun-if-changed={source}");
    let var = |name: &str| std::env::var_os(name).expect("cargo sets it");
    // (A cross build names its linker to cargo, which hands it on.)
    let linker = std::env::var_os("RUSTC_LINKER").map(|path| {
        let mut arg = std::ffi::OsString::from("linker=");
        arg.push(path);
        ["-C".into(), arg]
    });
    let status = std::process::Command::new(var("RUSTC"))
        .args(["--crate-type", "cdylib", "--crate-name", &module, "--edition", "2021"])
        .args(["-C", "opt-level=2", "-C", "panic=abort", "-C", "strip=symbols", "-C", "target-feature=+crt-static"])
        // (A debug record would name this machine's folders in the program. MinGW's linker writes none, and does not know the option.)
        .args((!mingw()).then_some(["-C", "link-arg=/DEBUG:NONE"]).into_iter().flatten())
        .arg("--target")
        .arg(var("TARGET"))
        .arg("-o")
        .arg(Path::new(&var("OUT_DIR")).join(format!("{module}.dll")))
        .arg(&source)
        .args(linker.into_iter().flatten())
        .status()
        .expect("rustc runs");
    assert!(status.success(), "{source} did not compile");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The verified retail hook module is optional. A renderer-only build must
    // still expose the settings and report why no title can consume a pass.
    println!("cargo:rustc-check-cfg=cfg(retail_pt_hooks)");
    println!("cargo:rerun-if-changed=src/engine/mod.rs");
    if Path::new("src/engine/pt/mod.rs").is_file() {
        println!("cargo:rustc-cfg=retail_pt_hooks");
    }
    build_pictures::write();
    build_normals::write();
    build_vipt::write();
    forwarder("nvngx");
    forwarder("fmp");
    // (What stands between AMD's compiler and the program: `src/render/guard.rs`.)
    println!("cargo:rerun-if-changed=guard");
    cc::Build::new().cpp(true).file("guard/antilag.cpp").compile("tequila_antilag");
    let mut guard = cc::Build::new();
    if mingw() {
        // (`__try` and `__except`, which MSVC knows by itself.)
        guard.flag("-fms-extensions");
    }
    guard.file("guard/seh_guard.c").compile("tequila_guard");
    let dir = Path::new("../../locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .collect();
    files.sort();
    for path in &files {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let locales: Vec<Locale> = files
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            Parser::new(&text)
                .parse_locale()
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        })
        .collect();
    let english = locales
        .iter()
        .position(|locale| locale.tag == "en")
        .expect("missing English catalog");
    let mut output = format!("const ENGLISH: usize = {english};\nconst CATALOGS: &[Catalog] = &[\n");
    for (i, locale) in locales.iter().enumerate() {
        let path = &files[i];
        assert!(
            !locale.tag.trim().is_empty() && !locale.name.trim().is_empty(),
            "{}: missing language tag or name",
            path.display()
        );
        assert!(
            !locales[..i].iter().any(|other| other.tag.eq_ignore_ascii_case(&locale.tag)),
            "{}: duplicate language tag {:?}",
            path.display(),
            locale.tag,
        );
        writeln!(
            output,
            "Catalog {{ tag: {:?}, name: {:?}, aliases: &{:?}, messages: &[",
            locale.tag, locale.name, locale.aliases
        )
        .unwrap();
        for (key, text) in &locale.messages {
            assert!(
                key.contains('.')
                    && key.split('.').all(|part| {
                        !part.is_empty()
                            && part
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    }),
                "{}: invalid message key {key:?}",
                path.display(),
            );
            assert!(
                locales[english].messages.contains_key(key),
                "{}: message key {key:?} has no English text",
                path.display(),
            );
            writeln!(output, "({key:?}, {text:?}),").unwrap();
        }
        output.push_str("]},\n");
    }
    output.push_str("];\n");
    let out = std::env::var_os("OUT_DIR").unwrap();
    std::fs::write(Path::new(&out).join("locales.rs"), output).unwrap();
}
