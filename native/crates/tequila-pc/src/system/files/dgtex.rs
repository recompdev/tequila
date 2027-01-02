//! Native reads RDS5 pools directly. VISE's DirectStorage adapter never sees
//! those requests. Publish the extended table at open time, before the first
//! read, and keep the original file and compressed chunks unchanged.
//! Format reference: VISE plugins/vise-textures (DGTX v2, ETPF and RDS5).
use super::{Block, File, PART, Packing, STEP};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering::Relaxed},
};

const HEADER: usize = 512;
const MAX_FILE: u64 = 1 << 30;
const MAX_TOTAL: u64 = 2 << 30;
const PAGE_MASK: u32 = 0x1f_ffff;
const MAX_ITEMS: usize = 32768;

fn number(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn key(data: &[u8]) -> u64 {
    u64::from_le_bytes(data[..8].try_into().unwrap())
}

struct Item {
    path: PathBuf,
    add: bool,
    alignment: usize,
    record: [u8; 16],
    pieces: Vec<u32>,
    bytes: usize,
}

fn parse(header: &[u8; HEADER], path: PathBuf, len: u64) -> Option<(String, u64, Item)> {
    if &header[..4] != b"DGTX" || number(header, 4) != 2 || len > MAX_FILE {
        return None;
    }
    let add = match number(header, 8) {
        1 => false,
        2 => true,
        _ => return None,
    };
    let alignment = number(header, 12) as usize;
    let bytes = number(header, 40) as usize;
    let count = number(header, 44) as usize;
    let n = u16::from_le_bytes([header[176], header[177]]) as usize;
    if !matches!(alignment, 4096 | 65536) || !(1..=32).contains(&count) || !(1..=300).contains(&n) || len != (HEADER + bytes) as u64 {
        return None;
    }
    let pieces: Vec<_> = (0..count).map(|i| number(header, 48 + i * 4)).collect();
    if pieces.iter().any(|&v| v == 0 || v % 4096 != 0) || pieces.iter().map(|&v| v as u64).sum::<u64>() != bytes as u64 {
        return None;
    }
    // Only a lookup key. Never open a path taken from a mod header.
    let pool = std::str::from_utf8(&header[178..178 + n])
        .ok()?
        .replace('\\', "/")
        .to_ascii_lowercase();
    if !pool.starts_with("data/ttdb/")
        || !pool.ends_with(".ttpf")
        || pool.split('/').any(|p| matches!(p, "" | "." | "..") || p.contains(':'))
    {
        return None;
    }
    let record = header[24..40].try_into().ok()?;
    Some((
        pool,
        key(&header[16..]),
        Item {
            path,
            add,
            alignment,
            record,
            pieces,
            bytes,
        },
    ))
}

#[derive(Default)]
pub(super) struct Pool {
    items: BTreeMap<u64, Item>,
    view: OnceLock<Option<View>>,
}

fn scan(folder: &Path) -> BTreeMap<String, Pool> {
    let mut pending = vec![folder.to_owned()];
    let mut paths = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & 0x400 != 0 || entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() && entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("dgtex")) {
                paths.push((entry.path(), meta.len()));
            }
        }
    }
    paths.sort_unstable();
    let mut pools = BTreeMap::<String, Pool>::new();
    let mut remaining = MAX_TOTAL;
    for (path, len) in paths.into_iter().take(MAX_ITEMS) {
        let mut header = [0; HEADER];
        if len > remaining || fs::File::open(&path).and_then(|mut f| f.read_exact(&mut header)).is_err() {
            tracing::warn!(?path, "Native textures: unreadable or over budget");
            continue;
        }
        let Some((pool, id, item)) = parse(&header, path.clone(), len) else {
            tracing::warn!(?path, "Native textures: invalid DGTX v2 file");
            continue;
        };
        remaining -= len;
        pools.entry(pool).or_default().items.insert(id, item);
    }
    if !pools.is_empty() {
        tracing::info!(
            pools = pools.len(),
            "Native textures: serving loose DGTX files directly without DirectStorage"
        );
    }
    pools
}

mod residency;
static POOLS: OnceLock<BTreeMap<String, Pool>> = OnceLock::new();

pub(super) fn for_file(name: &str) -> Option<&'static Pool> {
    if !name.ends_with(".ttpf") {
        return None;
    }
    let path = name.replace('\\', "/");
    let path = &path[path.find("data/ttdb/")?..];
    pools()?.get(path)
}

/// Whether there are loose DGTX files that [`for_file`] puts into the title's pools.
pub(super) fn present() -> bool {
    pools().is_some_and(|pools| !pools.is_empty())
}

fn pools() -> Option<&'static BTreeMap<String, Pool>> {
    if POOLS.get().is_none() && (larp_modman::env_off() || !crate::mods::module_loaded("vise-textures.asi")) {
        return None;
    }
    Some(POOLS.get_or_init(|| {
        let Ok(exe) = std::env::current_exe() else { return BTreeMap::new() };
        let Some(dir) = exe.parent() else { return BTreeMap::new() };
        let mods = dir.join("mods");
        if larp_modman::is_all_off(&mods) {
            return BTreeMap::new();
        }
        scan(&mods.join("textures"))
    }))
}

pub(super) struct View {
    directory_at: u64,
    directory: Vec<u8>,
    end: u64,
    time: u64,
    tail: Vec<u8>,
    pub(super) table: Vec<u64>,
    pub(super) bytes: u64,
    first_read: AtomicBool,
    additions: Vec<(usize, usize, u64, AtomicBool)>,
}

fn chunk(disk: u64, page: u64) -> Option<u64> {
    (disk / STEP <= 0x3ff_ffff && page / PART <= u64::from(PAGE_MASK)).then_some((disk / STEP) | ((page / PART) << 30))
}

impl Pool {
    pub(super) fn open(&'static self, file: &File, table: &[u64], bytes: u64) -> Option<&'static View> {
        let result = self.view.get_or_init(|| {
            let result = self.build(file, table, bytes);
            if result.is_none() {
                tracing::warn!("Native textures: keeping original pool {}", file.name);
            }
            result
        });
        result.as_ref().filter(|v| v.end == file.bytes && v.time == file.time)
    }

    fn build(&self, file: &File, table: &[u64], bytes: u64) -> Option<View> {
        if table.len() < 3 || table.len() > 4_000_000 {
            return None;
        }
        let last = *table.last()?;
        let initial = Block::between(table[0], table[1]);
        if initial.first != 0
            || initial.packing != Some(Packing::None)
            || initial.bytes < 16
            || initial.stored < initial.bytes
            || (last & 0x3ff_ffff) * STEP != file.bytes
            || ((last >> 30) & 0x3f_ffff) * PART != bytes
        {
            return None;
        }
        let mut head = [0; 16];
        file.read(initial.place, &mut head).ok()?;
        let count = number(&head, 8) as usize;
        if &head[..4] != b"ETPF" || !(1..=1_000_000).contains(&count) || (16 + count * 24) as u64 > initial.bytes {
            return None;
        }
        let mut records = vec![0; count * 16];
        file.read(initial.place + 16, &mut records).ok()?;
        let mut directory = vec![0; count * 8];
        file.read(initial.place + 16 + records.len() as u64, &mut directory).ok()?;
        let mut keys: Vec<u64> = directory.chunks_exact(8).map(key).collect();
        if !keys.windows(2).all(|pair| pair[0] < pair[1]) {
            return None;
        }
        let mut tail = Vec::new();
        let mut words = table[..table.len() - 1].to_vec();
        let mut replaced = 0;
        let mut additions = Vec::new();
        // Replacements retain their slots. Only append sorted new keys so
        // existing references, including the pool's 15-bit indices, stay valid.
        for add in [false, true] {
            for (&id, item) in self.items.iter().filter(|(_, i)| i.add == add) {
                let slot = if add {
                    if id <= *keys.last()? || keys.len() >= MAX_ITEMS {
                        continue;
                    }
                    keys.push(id);
                    records.extend_from_slice(&[0; 16]);
                    keys.len() - 1
                } else {
                    let Ok(index) = keys.binary_search(&id) else { continue };
                    replaced += 1;
                    index
                };
                let aligned = (bytes as usize + tail.len()).next_multiple_of(item.alignment) - bytes as usize;
                if aligned != tail.len() {
                    words.push(chunk(file.bytes + tail.len() as u64, bytes + tail.len() as u64)?);
                }
                let end = aligned + item.bytes;
                if end as u64 > MAX_TOTAL {
                    return None;
                }
                chunk(file.bytes + end as u64, bytes + end as u64)?;
                let mut record = item.record;
                let address = (number(&record, 8) & !PAGE_MASK) | ((bytes + aligned as u64) / PART) as u32;
                record[8..12].copy_from_slice(&address.to_le_bytes());
                records[slot * 16..slot * 16 + 16].copy_from_slice(&record);
                let mut cursor = aligned as u64;
                for &piece in &item.pieces {
                    words.push(chunk(file.bytes + cursor, bytes + cursor)?);
                    cursor += u64::from(piece);
                }
                tail.try_reserve(end - tail.len()).ok()?;
                tail.resize(end, 0);
                let mut input = fs::File::open(&item.path).ok()?;
                let mut header = [0; HEADER];
                input.read_exact(&mut header).ok()?;
                if key(&header[16..]) != id || number(&header, 40) as usize != item.bytes || header[24..40] != item.record {
                    return None;
                }
                input.read_exact(&mut tail[aligned..]).ok()?;
                if add {
                    additions.push((aligned, end, id, AtomicBool::new(false)));
                }
            }
        }
        if tail.is_empty() || (16 + keys.len() * 24) as u64 > initial.bytes {
            return None;
        }
        head[8..12].copy_from_slice(&(keys.len() as u32).to_le_bytes());
        directory.clear();
        directory.extend_from_slice(&head);
        directory.extend_from_slice(&records);
        for id in &keys {
            directory.extend_from_slice(&id.to_le_bytes());
        }
        if keys.len() > count {
            // The records and keys grew. Preserve the metadata following the
            // stock keys and use the alignment padding for the new entries.
            let metadata = number(&head, 12) as usize + count * 8;
            let used = directory.len() + metadata + additions.len() * 8;
            if used as u64 > initial.bytes || used > (64 << 20) {
                return None;
            }
            let after_keys = directory.len();
            directory.resize(used, 0);
            file.read(
                initial.place + (16 + count * 24) as u64,
                &mut directory[after_keys..after_keys + metadata],
            )
            .ok()?;
        }
        let length = bytes + tail.len() as u64;
        let flags = last & !((0x3ff_ffffu64) | (0x3f_ffffu64 << 30));
        words.push(chunk(file.bytes + tail.len() as u64, length)? | flags);
        tracing::info!(pool=%file.name, replaced, added=keys.len()-count, bytes=tail.len(), "Native textures: pool ready");
        // A plugin is only asked about the original compressed blocks. A
        // texture replaced here is read from the tail and never reaches it.
        if replaced != 0 && file.name.ends_with("ttdb_ui.ttpf") && crate::system::storage::client_connected() {
            tracing::warn!(pool=%file.name, replaced, "Native textures: DGTX files override any plugin picture for the same texture (phone icons, photos)");
        }
        if !additions.is_empty() {
            residency::schedule();
        }
        Some(View {
            directory_at: initial.place,
            directory,
            end: file.bytes,
            time: file.time,
            tail,
            table: words,
            bytes: length,
            additions,
            first_read: AtomicBool::new(false),
        })
    }
}

impl View {
    pub(super) fn read(&self, file: &File, at: u64, out: &mut [u8]) -> io::Result<()> {
        let stock = self.end.saturating_sub(at).min(out.len() as u64) as usize;
        if stock != 0 {
            file.read_disk(at, &mut out[..stock])?;
            let start = at.max(self.directory_at);
            let stop = (at + stock as u64).min(self.directory_at + self.directory.len() as u64);
            if start < stop {
                let from = (start - self.directory_at) as usize;
                let offset = (start - at) as usize;
                let n = (stop - start) as usize;
                out[offset..offset + n].copy_from_slice(&self.directory[from..from + n]);
            }
        }
        if stock < out.len() {
            let offset = at.saturating_sub(self.end) as usize;
            let rest = &mut out[stock..];
            let data = self
                .tail
                .get(offset..)
                .and_then(|v| v.get(..rest.len()))
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            rest.copy_from_slice(data);
            for (start, end, id, logged) in &self.additions {
                if offset < *end && offset + rest.len() > *start && !logged.swap(true, Relaxed) {
                    tracing::info!("Native textures: read added texture {id:016X} from {}", file.name);
                }
            }
            if !self.first_read.swap(true, Relaxed) {
                tracing::info!(pool=%file.name, "Native textures: first DGTX payload read");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
