//! The part of TOML the two tables of this module are written in: `[name]` and `[[name]]` with the keys below them, whole numbers, strings without
//! escapes, lists and tables in braces. Anything else is an error. (No crate of Native's reads TOML, and a start needs no more than this.)

#[derive(Debug, PartialEq)]
pub(super) enum Value<'a> {
    Number(u64),
    Text(&'a str),
    List(Vec<Value<'a>>),
    Keys(Keys<'a>),
}

/// Keys with their values. Each is taken out as it is read, so that one nobody knows is left over.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Keys<'a>(Vec<(&'a str, Value<'a>)>);

impl<'a> Keys<'a> {
    fn add(&mut self, key: &'a str, value: Value<'a>) -> Result<(), String> {
        if self.0.iter().any(|(k, _)| *k == key) {
            return Err(format!("{key} is there twice"));
        }
        self.0.push((key, value));
        Ok(())
    }

    fn take(&mut self, key: &str) -> Result<Value<'a>, String> {
        let at = self.0.iter().position(|(k, _)| *k == key).ok_or_else(|| format!("no {key}"))?;
        Ok(self.0.remove(at).1)
    }

    pub(super) fn number<T: TryFrom<u64>>(&mut self, key: &str) -> Result<T, String> {
        match self.take(key)? {
            Value::Number(n) => T::try_from(n).map_err(|_| format!("{key} is too large")),
            _ => Err(format!("{key} is no number")),
        }
    }

    pub(super) fn text(&mut self, key: &str) -> Result<&'a str, String> {
        match self.take(key)? {
            Value::Text(text) => Ok(text),
            _ => Err(format!("{key} is no string")),
        }
    }

    /// An even number of hexadecimal digits as bytes.
    pub(super) fn bytes(&mut self, key: &str) -> Result<Vec<u8>, String> {
        let text = self.text(key)?.as_bytes();
        let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
        let pairs = text.chunks(2).map(|pair| match pair {
            [high, low] => Some(digit(*high)? << 4 | digit(*low)?),
            _ => None,
        });
        pairs.collect::<Option<Vec<u8>>>().ok_or_else(|| format!("{key} is no bytes"))
    }

    /// A list of tables.
    pub(super) fn tables(&mut self, key: &str) -> Result<Vec<Keys<'a>>, String> {
        let Value::List(list) = self.take(key)? else {
            return Err(format!("{key} is no list"));
        };
        list.into_iter().map(|v| if let Value::Keys(keys) = v { Ok(keys) } else { Err(format!("{key} holds something else than tables")) }).collect()
    }

    /// Every key has been taken.
    pub(super) fn end(self) -> Result<(), String> {
        self.0.first().map_or(Ok(()), |(key, _)| Err(format!("{key} is not known here")))
    }
}

/// A heading as it is written, brackets and all, and the keys under it. What stands above the first has an empty one.
pub(super) type Part<'a> = (&'a str, Keys<'a>);

pub(super) fn parse(text: &str) -> Result<Vec<Part<'_>>, String> {
    let mut left = Left(text);
    let mut parts = vec![("", Keys::default())];
    loop {
        left.skip();
        if left.0.is_empty() {
            return Ok(parts);
        }
        if left.0.starts_with('[') {
            let (line, rest) = left.0.split_at(left.0.find('\n').unwrap_or(left.0.len()));
            parts.push((heading(line)?, Keys::default()));
            left.0 = rest;
            continue;
        }
        let (key, value) = left.pair()?;
        left.end_of_line()?;
        if let Some((_, keys)) = parts.last_mut() {
            keys.add(key, value)?;
        }
    }
}

fn heading(line: &str) -> Result<&str, String> {
    let line = line.split('#').next().unwrap_or_default().trim_end();
    let name = line.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")).or_else(|| line.strip_prefix('[')?.strip_suffix(']'));
    match name {
        Some(name) if !name.is_empty() && name.bytes().all(|c| in_word(c) || c == b'.') => Ok(line),
        _ => Err(format!("{line:?} is no heading")),
    }
}

fn in_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// What is left of the text.
struct Left<'a>(&'a str);

impl<'a> Left<'a> {
    /// Goes over spaces, ends of lines and comments.
    fn skip(&mut self) {
        loop {
            self.0 = self.0.trim_start();
            if !self.0.starts_with('#') {
                return;
            }
            self.0 = &self.0[self.0.find('\n').unwrap_or(self.0.len())..];
        }
    }

    /// Goes over `c`, if that is next.
    fn is(&mut self, c: char) -> bool {
        self.skip();
        let rest = self.0.strip_prefix(c);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn wants(&mut self, c: char) -> Result<(), String> {
        if self.is(c) { Ok(()) } else { Err(format!("{c:?} should stand before {:?}", self.near())) }
    }

    fn near(&self) -> String {
        self.0.chars().take(24).collect()
    }

    /// Nothing more but a comment stands on this line.
    fn end_of_line(&mut self) -> Result<(), String> {
        let line = self.0.lines().next().unwrap_or_default().trim_start();
        if line.is_empty() || line.starts_with('#') { Ok(()) } else { Err(format!("{line:?} behind a value")) }
    }

    fn word(&mut self) -> Result<&'a str, String> {
        self.skip();
        let (word, rest) = self.0.split_at(self.0.bytes().position(|c| !in_word(c)).unwrap_or(self.0.len()));
        if word.is_empty() {
            return Err(format!("no word at {:?}", self.near()));
        }
        self.0 = rest;
        Ok(word)
    }

    fn pair(&mut self) -> Result<(&'a str, Value<'a>), String> {
        let key = self.word()?;
        self.wants('=')?;
        Ok((key, self.value()?))
    }

    fn value(&mut self) -> Result<Value<'a>, String> {
        if self.is('"') {
            let (text, rest) = self.0.split_once('"').ok_or("a string without an end")?;
            if text.contains(['\\', '\n']) {
                return Err(format!("{text:?} is no plain string"));
            }
            self.0 = rest;
            return Ok(Value::Text(text));
        }
        if self.is('[') {
            let mut list = Vec::new();
            while !self.is(']') {
                list.push(self.value()?);
                if !self.is(',') {
                    self.wants(']')?;
                    break;
                }
            }
            return Ok(Value::List(list));
        }
        if self.is('{') {
            let mut keys = Keys::default();
            while !self.is('}') {
                let (key, value) = self.pair()?;
                keys.add(key, value)?;
                if !self.is(',') {
                    self.wants('}')?;
                    break;
                }
            }
            return Ok(Value::Keys(keys));
        }
        let word = self.word()?;
        let number = word.strip_prefix("0x").map_or_else(|| word.parse(), |hex| u64::from_str_radix(hex, 16));
        number.map(Value::Number).map_err(|_| format!("{word:?} is no number"))
    }
}
