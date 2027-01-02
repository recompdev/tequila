//! Byte patterns over copies of the program's sections taken before anything patched them.

use crate::abi::Status;
use std::collections::HashMap;
use std::sync::Arc;

const MAX_PATTERN: usize = 1024;

/// Hex bytes and wildcards (`?` or `??`), separated by white space.
#[derive(Debug)]
pub struct Pattern {
    bytes: Vec<Option<u8>>,
    anchor: usize,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, Status> {
        let mut bytes = Vec::new();
        for token in text.split_ascii_whitespace() {
            if bytes.len() == MAX_PATTERN {
                return Err(Status::InvalidArg);
            }
            bytes.push(match token {
                "?" | "??" => None,
                _ if token.len() == 2 && token.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    Some(u8::from_str_radix(token, 16).map_err(|_| Status::InvalidArg)?)
                }
                _ => return Err(Status::InvalidArg),
            });
        }
        // A pattern of wildcards alone names no place.
        let anchor = bytes
            .iter()
            .position(Option::is_some)
            .ok_or(Status::InvalidArg)?;
        Ok(Self { bytes, anchor })
    }

    fn matches(&self, window: &[u8]) -> bool {
        self.bytes
            .iter()
            .zip(window)
            .all(|(want, &have)| want.is_none_or(|w| w == have))
    }

    /// The offset of the only match, overlapping ones counted.
    pub fn find_unique(&self, data: &[u8]) -> Result<usize, Status> {
        let len = self.bytes.len();
        let Some(last) = data.len().checked_sub(len) else {
            return Err(Status::NotFound);
        };
        let first = self.bytes[self.anchor];
        let mut found = None;
        for (start, &byte) in data[self.anchor..=last + self.anchor].iter().enumerate() {
            if Some(byte) != first || !self.matches(&data[start..start + len]) {
                continue;
            }
            if found.replace(start).is_some() {
                return Err(Status::Ambiguous);
            }
        }
        found.ok_or(Status::NotFound)
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    pub rva: u32,
    pub data: Arc<[u8]>,
}

impl Section {
    /// The RVA of the only match.
    pub fn scan(&self, pattern: &Pattern) -> Result<u32, Status> {
        let offset = pattern.find_unique(&self.data)?;
        // `Snapshot::insert` keeps every offset of a section inside 32 bits.
        Ok(self.rva + offset as u32)
    }
}

/// The sections by name. A section, once given, never changes.
#[derive(Default, Debug)]
pub struct Snapshot {
    sections: HashMap<String, Section>,
}

impl Snapshot {
    pub fn insert(&mut self, name: &str, rva: u32, data: &[u8]) -> Result<(), Status> {
        let end = u64::from(rva).checked_add(data.len() as u64);
        if name.is_empty() || data.is_empty() || end.is_none_or(|end| end > 1 << 32) {
            return Err(Status::InvalidArg);
        }
        if self.sections.contains_key(name) {
            return Err(Status::AlreadyInit);
        }
        self.sections.insert(
            name.to_owned(),
            Section {
                rva,
                data: data.into(),
            },
        );
        Ok(())
    }

    /// A handle that can be scanned without holding the snapshot.
    pub fn section(&self, name: &str) -> Result<Section, Status> {
        self.sections.get(name).cloned().ok_or(Status::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &[u8] = &[
        0x10, 0x48, 0x8B, 0x05, 0xAA, 0xBB, 0x48, 0x8B, 0x0D, 0xCC, 0x90, 0x90, 0x90,
    ];

    fn find(pattern: &str) -> Result<usize, Status> {
        Pattern::parse(pattern)?.find_unique(DATA)
    }

    #[test]
    fn unique_missing_and_ambiguous() {
        assert_eq!(find("48 8B 05"), Ok(1));
        assert_eq!(find("48 8b ?? cc"), Ok(6));
        assert_eq!(find("? 48 8B 05 ?"), Ok(0));
        assert_eq!(find("DE AD"), Err(Status::NotFound));
        assert_eq!(find("48 8B"), Err(Status::Ambiguous));
        // Overlapping matches count.
        assert_eq!(find("90 90"), Err(Status::Ambiguous));
        assert_eq!(find("90 90 90"), Ok(10));
        assert_eq!(find("90 90 90 90"), Err(Status::NotFound));
    }

    #[test]
    fn pattern_longer_than_the_data() {
        assert_eq!(
            Pattern::parse("00 00").unwrap().find_unique(&[0]),
            Err(Status::NotFound)
        );
        assert_eq!(
            Pattern::parse("00").unwrap().find_unique(&[]),
            Err(Status::NotFound)
        );
    }

    #[test]
    fn rejects_bad_patterns() {
        for bad in ["", "   ", "??", "? ?", "4", "488B", "GG", "+1"] {
            assert_eq!(
                Pattern::parse(bad).unwrap_err(),
                Status::InvalidArg,
                "{bad:?}"
            );
        }
        assert_eq!(
            Pattern::parse(&"00 ".repeat(MAX_PATTERN + 1)).unwrap_err(),
            Status::InvalidArg
        );
    }

    #[test]
    fn snapshot_is_by_name_and_immutable() {
        let mut snapshot = Snapshot::default();
        snapshot.insert(".text", 0x1000, DATA).unwrap();
        assert_eq!(
            snapshot.insert(".text", 0x1000, &[1]),
            Err(Status::AlreadyInit)
        );
        assert_eq!(
            snapshot.insert(".data", u32::MAX, &[1, 2]),
            Err(Status::InvalidArg)
        );
        assert_eq!(snapshot.insert(".data", 0, &[]), Err(Status::InvalidArg));
        let text = snapshot.section(".text").unwrap();
        assert_eq!(text.scan(&Pattern::parse("48 8B 05").unwrap()), Ok(0x1001));
        assert_eq!(snapshot.section(".rdata").unwrap_err(), Status::NotFound);
    }
}
