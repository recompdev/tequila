//! `LCP1` patch files: byte ranges of packed game files, with the bytes they replace named by their SHA-256. Tequila never writes them into a game file:
//! the launcher checks and stores them, and Native lays them over what it reads. Std only, so the caller brings SHA-256.
//!
//! `LCP1`, a `u32` count, and for each range: a `u16` path length, the path (UTF-8, relative to the game folder), a `u64` offset, a `u32` length, the
//! SHA-256 of the stock bytes, that of the new ones, and the new bytes. All numbers little endian, nothing behind the last range.

pub const MAGIC: &[u8; 4] = b"LCP1";
pub const MAX_RANGES: usize = 4096;
pub const MAX_RANGE: usize = 16 << 20;
/// The new bytes of one patch file, and of all that are active together.
pub const MAX_TOTAL: usize = 64 << 20;
const MAX_PATH: usize = 260;
/// Count, and for each range its fixed fields and longest path.
pub const MAX_FILE: u64 = (MAX_TOTAL + 8 + MAX_RANGES * (2 + MAX_PATH + 8 + 4 + 32 + 32)) as u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// In small letters, with `/`.
    pub file: String,
    pub offset: u64,
    pub old: [u8; 32],
    pub new: [u8; 32],
    pub bytes: Box<[u8]>,
}

impl Range {
    /// The first byte behind it.
    pub fn end(&self) -> u64 {
        self.offset + self.bytes.len() as u64
    }

    pub fn overlaps(&self, other: &Range) -> bool {
        self.file == other.file && self.offset < other.end() && other.offset < self.end()
    }
}

/// A relative path to a packed game file, in small letters with `/`. Nothing: it is not one.
pub fn game_path(raw: &str) -> Option<String> {
    let path = raw.replace('\\', "/").to_ascii_lowercase();
    let safe = path.len() <= MAX_PATH
        && path.ends_with(".rpf")
        && path.split('/').all(|part| {
            !part.is_empty()
                && !crate::windows_reserved(part)
                && !part
                    .chars()
                    .any(|c| c.is_control() || ":?*\"<>|".contains(c))
        });
    safe.then_some(path)
}

/// The file of these ranges.
pub fn encode(ranges: &[Range]) -> Vec<u8> {
    let mut data = MAGIC.to_vec();
    data.extend_from_slice(&(ranges.len() as u32).to_le_bytes());
    for range in ranges {
        data.extend_from_slice(&(range.file.len() as u16).to_le_bytes());
        data.extend_from_slice(range.file.as_bytes());
        data.extend_from_slice(&range.offset.to_le_bytes());
        data.extend_from_slice(&(range.bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(&range.old);
        data.extend_from_slice(&range.new);
        data.extend_from_slice(&range.bytes);
    }
    data
}

/// Every range of the file, sorted by file and offset. Anything out of order refuses all of it.
pub fn parse(data: &[u8], sha256: impl Fn(&[u8]) -> [u8; 32]) -> Result<Vec<Range>, String> {
    fn take<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
        let (head, tail) = rest.split_at_checked(n).ok_or("it ends too soon")?;
        *rest = tail;
        Ok(head)
    }
    fn array<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], String> {
        take(rest, N)?
            .try_into()
            .map_err(|_| "it ends too soon".into())
    }
    if data.len() as u64 > MAX_FILE {
        return Err("it is too large".into());
    }
    let mut rest = data;
    if take(&mut rest, 4)? != MAGIC {
        return Err("it is not an LCP1 file".into());
    }
    let count = u32::from_le_bytes(array(&mut rest)?) as usize;
    if count == 0 || count > MAX_RANGES {
        return Err(format!(
            "it has {count} ranges (1 to {MAX_RANGES} are allowed)"
        ));
    }
    let mut ranges = Vec::with_capacity(count);
    let mut total = 0;
    for _ in 0..count {
        let length = u16::from_le_bytes(array(&mut rest)?) as usize;
        let path =
            std::str::from_utf8(take(&mut rest, length)?).map_err(|_| "a path is not UTF-8")?;
        let file = game_path(path)
            .ok_or_else(|| format!("\"{}\" is not a relative .rpf path", path.escape_debug()))?;
        let offset = u64::from_le_bytes(array(&mut rest)?);
        let bytes = u32::from_le_bytes(array(&mut rest)?) as usize;
        total += bytes.min(MAX_RANGE + 1);
        if bytes == 0 || bytes > MAX_RANGE || total > MAX_TOTAL {
            return Err("a range is empty or too large, or all of them together are".into());
        }
        if offset.checked_add(bytes as u64).is_none() {
            return Err("a range ends beyond any file".into());
        }
        let (old, new) = (array(&mut rest)?, array(&mut rest)?);
        let bytes = take(&mut rest, bytes)?;
        if sha256(bytes) != new {
            return Err(format!(
                "the new bytes for {file} at {offset:#x} are damaged"
            ));
        }
        ranges.push(Range {
            file,
            offset,
            old,
            new,
            bytes: bytes.into(),
        });
    }
    if !rest.is_empty() {
        return Err("there are bytes behind the last range".into());
    }
    ranges.sort_by(|a, b| (&a.file, a.offset).cmp(&(&b.file, b.offset)));
    if ranges.windows(2).any(|pair| pair[0].overlaps(&pair[1])) {
        return Err("two of its ranges overlap".into());
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::game_path;

    #[test]
    fn a_device_name_is_no_game_path() {
        for path in ["con.rpf", "x64/NUL/a.rpf", "com1.rpf", "dlc/lpt9.x.rpf"] {
            assert_eq!(game_path(path), None, "{path}");
        }
        assert_eq!(
            game_path("x64\\Console.rpf").as_deref(),
            Some("x64/console.rpf")
        );
    }
}
