//! The clean program as text, and the text as a program: to look at one, to
//! change it by hand, and to keep a case that failed as a small file.
//!
//! ```text
//! program { stage: Compute { threads: [8, 8, 1] }, wave: 64 }
//! r0 = { class: Read, shape: Bytes, element: None, channels: 0, bound: Heap }
//! j0 : f32
//! %0 = Input(DispatchThread(0)) : u32
//! {
//!   %1 = IntMul %0 4u : u32
//!   %2 = Access({ on: { resource: r0 }, at: Bytes(at %1 + 16), what: Load { mask: 1 } }) : f32 @ 24
//!   j0 <- %2
//!   if %3 {
//!     return
//!   }
//! }
//! ```
//!
//! What a field leaves out is nothing, `false` or an empty list. Constants
//! stand where they are read. Numbers of values are given anew, in the order of
//! the lines, so equal programs have equal texts. Nothing is checked here
//! ([`super::check`] does that): a program that breaks a rule has a text too.
//!
//! The lists below name every variant and field of the type; one that is added
//! there and not here does not compile.

mod body;
mod parts;

pub use body::{parse, print};

use super::{Clean, Value};
use crate::hash::Map as HashMap;
use std::fmt::Write as _;

/// Why a text is no program.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {what}")]
pub struct Unread {
    pub line: usize,
    pub what: String,
}

pub(in crate::clean) type Read<T> = Result<T, Unread>;

/// What has a text and is read back from it.
pub(in crate::clean) trait Text: Sized + PartialEq {
    fn print(&self, w: &mut Writer);
    fn parse(r: &mut Reader) -> Read<Self>;
    /// What a field that is left out holds; `None` where it may not be.
    fn left_out() -> Option<Self> {
        None
    }
}

pub(in crate::clean) struct Writer<'a> {
    p: &'a Clean,
    out: String,
    numbers: HashMap<Value, u32>,
    deep: usize,
}

impl Writer<'_> {
    pub(in crate::clean) fn put(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn number(&mut self, n: impl std::fmt::Display) {
        write!(self.out, "{n}").expect("a string takes all");
    }

    fn new_line(&mut self) {
        self.out.push('\n');
        (0..self.deep).for_each(|_| self.out.push_str("  "));
    }

    /// `name: value`, unless leaving it out says the same.
    pub(in crate::clean) fn field<T: Text>(&mut self, name: &str, value: &T, first: &mut bool) {
        if T::left_out().as_ref() == Some(value) {
            return;
        }
        self.put(if std::mem::replace(first, false) { " " } else { ", " });
        self.put(name);
        self.put(": ");
        value.print(self);
    }
}

pub(in crate::clean) struct Reader<'a> {
    text: &'a str,
    /// Bytes read, and the start of the word before.
    at: usize,
    before: usize,
    p: Clean,
    /// Values by their number in the text, and whether they are made.
    values: HashMap<u32, (Value, bool)>,
    constants: HashMap<(super::Scalar, u32), Value>,
}

impl<'a> Reader<'a> {
    pub(in crate::clean) fn fault<T>(&self, what: impl Into<String>) -> Read<T> {
        let line = self.text[..self.before].matches('\n').count() + 1;
        Err(Unread { line, what: what.into() })
    }

    /// The next word without reading it: a name, a number with all that hangs
    /// on it, or one sign. Empty at the end.
    fn peek(&mut self) -> &'a str {
        loop {
            let rest = &self.text[self.at..];
            let start = rest.trim_start();
            self.at += rest.len() - start.len();
            if !start.starts_with("//") {
                break;
            }
            self.at += start.find('\n').unwrap_or(start.len());
        }
        let rest = &self.text[self.at..];
        let Some(first) = rest.chars().next() else { return "" };
        let number = first.is_ascii_digit() || first == '-' && rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric());
        let mut last = first;
        let mut end = first.len_utf8();
        if rest.starts_with("<-") {
            end = 2;
        } else if number || first.is_ascii_alphabetic() || matches!(first, '%' | '_') {
            let hex = rest.starts_with("0x");
            for c in rest[end..].chars() {
                let power = number && !hex && matches!(c, '+' | '-') && last == 'e';
                if !(c.is_ascii_alphanumeric() || c == '_' || number && c == '.' || power) {
                    break;
                }
                last = c;
                end += 1;
            }
        }
        &rest[..end]
    }

    pub(in crate::clean) fn word(&mut self) -> &'a str {
        let word = self.peek();
        self.before = self.at;
        self.at += word.len();
        word
    }

    /// Reads `word` if it is the next.
    fn takes(&mut self, word: &str) -> bool {
        let is = self.peek() == word;
        if is {
            self.word();
        }
        is
    }

    pub(in crate::clean) fn expect(&mut self, word: &str) -> Read<()> {
        match self.word() {
            found if found == word => Ok(()),
            "" => self.fault(format!("the text ends before {word:?}")),
            found => self.fault(format!("{found:?} where {word:?} is expected")),
        }
    }

    /// The number behind a sign such as `r` or `%`.
    fn numbered(&mut self, sign: &str) -> Read<u32> {
        let word = self.word();
        match word.strip_prefix(sign).and_then(|n| n.parse().ok()) {
            Some(n) => Ok(n),
            None => self.fault(format!("{word:?} where {sign:?} with a number is expected")),
        }
    }

    /// The fields between braces, in any order.
    pub(in crate::clean) fn fields(&mut self, mut one: impl FnMut(&mut Self, &str) -> Read<bool>) -> Read<()> {
        self.expect("{")?;
        while !self.takes("}") {
            let name = self.word();
            self.expect(":")?;
            if !one(self, name)? {
                return self.fault(format!("no field {name:?} here"));
            }
            if !self.takes(",") {
                return self.expect("}");
            }
        }
        Ok(())
    }

    pub(in crate::clean) fn whole<T>(&self, name: &str, field: Option<T>) -> Read<T> {
        match field {
            Some(x) => Ok(x),
            None => self.fault(format!("the field {name:?} is missing")),
        }
    }
}

/// The text of a record: every field by its name.
macro_rules! record {
    ($of:ident { $($field:ident),+ $(,)? }) => {
        impl $crate::clean::text::Text for $of {
            fn print(&self, w: &mut $crate::clean::text::Writer) {
                let $of { $($field),+ } = self;
                let mut first = true;
                w.put("{");
                $(w.field(stringify!($field), $field, &mut first);)+
                w.put(" }");
            }

            fn parse(r: &mut $crate::clean::text::Reader) -> $crate::clean::text::Read<Self> {
                $(let mut $field = $crate::clean::text::Text::left_out();)+
                r.fields(|r, name| {
                    match name {
                        $(stringify!($field) => $field = Some($crate::clean::text::Text::parse(r)?),)+
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                Ok($of { $($field: r.whole(stringify!($field), $field)?),+ })
            }
        }
    };
}

/// The text of a choice: the variant's name, then what it holds.
macro_rules! choice {
    ($of:ident { $($name:ident $(($one:ty))? $({ $($field:ident $(: $as:ty)?),+ })?),+ $(,)? }) => {
        impl $crate::clean::text::Text for $of {
            fn print(&self, w: &mut $crate::clean::text::Writer) {
                match self {
                    $($of::$name $(($crate::clean::text::choice!(@bind held $one)))? $({ $($field),+ })? => {
                        w.put(stringify!($name));
                        $($crate::clean::text::choice!(@write w held $one);)?
                        $(
                            let mut first = true;
                            w.put(" {");
                            $(w.field(stringify!($field), $field, &mut first);)+
                            w.put(" }");
                        )?
                    })+
                }
            }

            fn parse(r: &mut $crate::clean::text::Reader) -> $crate::clean::text::Read<Self> {
                match r.word() {
                    $(stringify!($name) => {
                        $($crate::clean::text::choice!(@read r held $one);)?
                        $(
                            $(let mut $field = $crate::clean::text::Text::left_out();)+
                            r.fields(|r, name| {
                                match name {
                                    $(stringify!($field) => $field = Some($crate::clean::text::Text::parse(r)?),)+
                                    _ => return Ok(false),
                                }
                                Ok(true)
                            })?;
                            $(let $field = r.whole(stringify!($field), $field)?;)+
                        )?
                        Ok($of::$name $(($crate::clean::text::choice!(@bind held $one)))? $({ $($field),+ })?)
                    })+
                    other => r.fault(format!("no {} {other:?}", stringify!($of))),
                }
            }
        }
    };
    (@bind $held:ident $one:ty) => { $held };
    (@write $w:ident $held:ident $one:ty) => {
        $w.put("(");
        <$one as $crate::clean::text::Text>::print($held, $w);
        $w.put(")");
    };
    (@read $r:ident $held:ident $one:ty) => {
        $r.expect("(")?;
        let $held = <$one as $crate::clean::text::Text>::parse($r)?;
        $r.expect(")")?;
    };
}

pub(in crate::clean) use choice;
use record;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
