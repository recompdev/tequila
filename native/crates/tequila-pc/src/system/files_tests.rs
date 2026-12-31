use super::*;
use std::path::PathBuf;

/// A folder of a test's own, which goes with it.
pub(in crate::system) struct Folder(pub(in crate::system) PathBuf);
impl Folder {
    pub(in crate::system) fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("tequila-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    /// Makes a file of these bytes and opens it as the engine does.
    pub(in crate::system) fn file(&self, name: &str, bytes: &[u8]) -> &'static GameFile {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        open_at(&path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file whose copy in memory is another than what the drive has: `kept` is what reads get, `drive` what is there past Windows' memory.
pub(in crate::system) fn went_bad(kept: &Path, drive: &Path) -> &'static File {
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let mut file = File::open(&wide(kept), &format!("g:\\{}", kept.file_name().unwrap().to_string_lossy())).unwrap();
    file.path = wide(drive).into();
    file.time = File::open(&file.path, "").unwrap().time;
    Box::leak(Box::new(file))
}

/// Any part of a file is had from the drive as it is from memory, and what is behind its end is not.
#[test]
fn the_drive_gives_the_same_bytes() {
    let folder = Folder::new("drive");
    let all = bytes(20_000, 3);
    let file = folder.file("a.bin", &all).file();
    for (at, n) in [(0, 20_000), (0, 1), (4096, 4096), (4095, 2), (5000, 9001), (19_999, 1)] {
        assert_eq!(*file.from_drive(at, n).unwrap(), all[at as usize..][..n], "{at} {n}");
    }
    for (at, n) in [(19_999, 2), (20_000, 1), (16_384, 4096), (40_960, 10), (u64::MAX, 2)] {
        assert!(file.from_drive(at, n).is_err(), "{at} {n}");
    }
}

/// Another file by the same name is not taken for the one that was opened.
#[test]
fn the_drive_gives_nothing_of_another_file() {
    let folder = Folder::new("another");
    let file = folder.file("a.bin", &bytes(5000, 4)).file();
    std::fs::rename(folder.0.join("a.bin"), folder.0.join("b.bin")).unwrap();
    std::fs::write(folder.0.join("a.bin"), bytes(6000, 5)).unwrap();
    assert!(file.from_drive(0, 100).is_err());
}

pub(in crate::system) fn open_at(path: &Path) -> &'static GameFile {
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let name = format!("g:\\{}", path.file_name().unwrap().to_string_lossy());
    Box::leak(Box::new(GameFile::new(File::open(&there, &name).unwrap()).unwrap()))
}

/// The threads that read, for all tests.
pub(in crate::system) fn threads() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| reads::install(3, None).unwrap());
}

/// Bytes that are not alike.
pub(in crate::system) fn bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    let next = || {
        x = x.wrapping_mul(0x9E37_79B1).rotate_left(13) ^ 0x5bd1_e995;
        (x >> 7) as u8
    };
    std::iter::repeat_with(next).take(n).collect()
}

/// A zlib stream that says these bytes as they are.
pub(in crate::system) fn stream(bytes: &[u8]) -> Vec<u8> {
    let mut all = vec![0x78, 0x01];
    let mut parts = bytes.chunks(0xFFFF).peekable();
    while let Some(part) = parts.next() {
        all.push(u8::from(parts.peek().is_none()));
        all.extend_from_slice(&(part.len() as u16).to_le_bytes());
        all.extend_from_slice(&(!(part.len() as u16)).to_le_bytes());
        all.extend_from_slice(part);
    }
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    all.extend_from_slice(&(b << 16 | a).to_be_bytes());
    all
}

/// A packed file of these blocks: each one's kind, and what it says.
pub(in crate::system) fn packed(blocks: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let head = BEFORE + (blocks.len() + 1) * 8 + 16;
    let (mut place, mut first) = (head.next_multiple_of(STEP as usize), 0usize);
    let (mut words, mut data) = (Vec::new(), Vec::new());
    for (kind, says) in blocks {
        assert!(says.len().is_multiple_of(PART as usize));
        let stored = if *kind == 0 { says.clone() } else { stream(says) };
        let room = stored.len().next_multiple_of(STEP as usize);
        let unused = if *kind == 0 { 0 } else { (room - stored.len()) as u64 };
        words.push(place as u64 / STEP | kind << 26 | (first as u64 / PART) << 30 | unused << 52);
        data.resize(place, 0);
        data.extend_from_slice(&stored);
        place += room;
        first += says.len();
    }
    words.push(place as u64 / STEP | (first as u64 / PART) << 30);
    data.resize(place, 0);
    data[..4].copy_from_slice(PACKED);
    data[4..8].copy_from_slice(&(words.len() as u32).to_le_bytes());
    data[8..16].copy_from_slice(&(first as u64).to_le_bytes());
    for (i, word) in words.iter().enumerate() {
        data[BEFORE + i * 8..BEFORE + i * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    let first_bytes = BEFORE + words.len() * 8;
    data[first_bytes..first_bytes + 16].copy_from_slice(b"behind its table");
    data
}

#[test]
fn a_path_goes_to_its_drive() {
    let drives = [
        Drive::new(b'g', Path::new(r"C:\a game")),
        Drive::new(b't', Path::new(r"D:\while\")),
        Drive::new(b'r', Path::new(r"G:\profiles\one\storage")),
    ];
    let real = |path: &str| String::from_utf16(&real(&drives, &spelled(path))).unwrap();
    assert_eq!(real("g:/common/data.meta"), r"C:\a game\common\data.meta");
    assert_eq!(real(r"G:\one\two"), r"C:\a game\one\two");
    assert_eq!(real("G://settings/"), r"C:\a game\settings\");
    assert_eq!(real("xg:/xbs_splash.png"), r"C:\a game\xbs_splash.png");
    assert_eq!(real("g:"), r"C:\a game\");
    assert_eq!(real("/??/T:"), r"D:\while\");
    assert_eq!(real(r"\??\t:\x.tmp"), r"D:\while\x.tmp");
    assert_eq!(real("/?/T:"), r"D:\while\");
    assert_eq!(real(r"\\?\g:\x"), r"C:\a game\x");
    // A host G: must not be translated a second time as the package drive.
    assert_eq!(real(r"R:\*"), r"G:\profiles\one\storage\*");
    assert_eq!(real(r"r:\/GA0001"), r"G:\profiles\one\storage\GA0001");
    assert_eq!(real(r"\??\R:\settings/"), r"G:\profiles\one\storage\settings\");
    assert_eq!(real(r"R:\settings\..\..\GA0001"), r"G:\profiles\one\storage\GA0001");
    // What is on none of them stays as it is.
    assert_eq!(real("D:/LocalDumps"), r"D:\LocalDumps");
    assert_eq!(real("S:/other"), r"S:\other");
    assert_eq!(real("a name.txt"), "a name.txt");
    assert_eq!(real(""), "");
}

/// An isolated test process stands in for a title with its own mounts.
pub(in crate::system) fn mount_gallery(profile: &Path) {
    assert!(DRIVES.set(mounts(&profile.join("game"), &profile.join("temporary"), &profile.join("storage"))).is_ok());
}

pub(in crate::system) fn widened(name: &str) -> Vec<u16> {
    let name = std::ffi::CString::new(name).unwrap();
    let mut buffer = [0xFFFF; ROOM];
    assert_eq!(path(buffer.as_mut_ptr(), name.as_ptr()), buffer.as_mut_ptr());
    buffer[..=buffer.iter().position(|&word| word == 0).unwrap()].to_vec()
}

/// Pin the assumptions behind the gallery drive to the retail program, without running any of it.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_gallery_uses_local_storage_and_a_wide_directory_search() {
    let file = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").unwrap()).unwrap();
    let info = larp_pe::ImageInfo::parse(&file).unwrap();
    let at = |rva| &file[info.rva_to_file_offset(rva).unwrap() as usize..];
    let target = |rva: u32, opcode: &[u8]| {
        let code = at(rva);
        let n = opcode.len();
        assert_eq!(&code[..n], opcode, "+{rva:x}");
        (rva + n as u32 + 4).wrapping_add_signed(i32::from_le_bytes(code[n..n + 4].try_into().unwrap()))
    };
    // The device selector compares the first two bytes with R:. The gallery asks for the path in 0x100 bytes and keeps GA files.
    assert_eq!(&at(target(0x96_8616, &[0x48, 0x8D, 0x15]))[..3], b"R:\0");
    assert_eq!(&at(0x28D_0E19)[..5], &[0xB9, 0, 1, 0, 0]);
    assert_eq!(target(0x28D_0E1E, &[0xE8]), 0x55E_09A0);
    assert_eq!(target(0x28D_1BF6, &[0xE8]), 0x28D_0E00);
    // An invalid search handle takes the error branch. Exhausting the search, even with no GA entries, succeeds.
    assert_eq!(&at(0x28D_1C2E)[..4], &[0x48, 0x83, 0xF8, 0xFF]);
    assert_eq!(target(0x28D_1C32, &[0x0F, 0x84]), 0x28D_1D8A);
    assert_eq!(&at(0x28D_1D8A)[..5], &[0xB9, 1, 0, 0, 0]);
    assert_eq!(&at(0x28D_1D83)[..5], &[0xB9, 3, 0, 0, 0]);
    assert_eq!(&at(0x28D_1C6E)[..7], &[0x66, 0x81, 0x7C, 0x24, 0x50, b'G', b'A']);
    // The local device widens the root and formats "%s*" in 256 words before FindFirstFileW.
    assert_eq!(&at(target(0x5BB_755F, &[0x48, 0x8D, 0x05]))[..8], b"%\0s\0*\0\0\0");
    assert_eq!(target(0x5BB_757F, &[0xE8]), 0x113_48F0);
    assert_eq!(&at(0x5BB_7638)[..6], &[0x41, 0xB8, 0, 1, 0, 0]);
    let slot = target(0x5BB_75A2, &[0xFF, 0x15]);
    assert!(super::super::imports::of_library(&info, "api-ms-win-core-file-l1-1-0.dll")
        .any(|(rva, name)| rva == slot && name.to_string() == "FindFirstFileW"));
}

/// A file that is not packed is read as it is, in pieces if it is long, and not beyond its end.
#[test]
fn a_plain_file_is_read_anywhere() {
    threads();
    let folder = Folder::new("plain");
    let says = bytes(70_000, 7);
    let file = folder.file("Plain.DAT", &says);
    assert_eq!((file.bytes, &*file.file.name, &file.mark[..]), (70_000, "g:\\plain.dat", &says[..16]));
    assert!(file.time > 0 && file.table().is_empty());
    let mut out = vec![0; 30_001];
    read(file, 12_345, out.as_mut_ptr(), 30_001);
    assert_eq!(out, says[12_345..42_346]);
    assert_eq!(file.reads(0, 0, 70_000).unwrap().len(), 1);
    assert!(file.reads(1, 0, 70_000).is_none());
    assert!(file.reads(70_000, 0, 0).unwrap().is_empty());
}

/// Of a packed one, the bytes asked for come out of its blocks.
#[test]
fn a_packed_file_is_read_by_its_blocks() {
    threads();
    let folder = Folder::new("packed");
    let parts = [(0, bytes(8192, 1)), (8, bytes(12_288, 2)), (10, bytes(4096, 3)), (0, bytes(4096, 4)), (0, bytes(16_384, 5)), (8, bytes(131_072, 6))];
    let says: Vec<u8> = parts.iter().flat_map(|(_, says)| says.clone()).collect();
    let file = folder.file("packed.bin", &packed(&parts));
    assert_eq!((file.bytes, file.table().len(), &file.mark), (says.len() as u64, 7, b"behind its table"));
    let get = |at: usize, n: usize| {
        let mut out = vec![0xCC; n];
        read(file, at as u64, out.as_mut_ptr(), n as u32);
        out
    };
    assert_eq!(get(0, says.len()), says);
    // How it begins is what its first block says. (What stands behind its table is something else.)
    assert_eq!(get(0, 16), says[..16]);
    // One packed block, and two that are not with what is between them.
    assert_eq!(get(8192, 12_288), says[8192..20_480]);
    assert_eq!(get(100, 8092 + 12_288 + 4096 + 50), says[100..24_626]);
    assert_eq!(get(24_600, 5000), says[24_600..29_600]);
    let count = |at: u64, n: u64| file.reads(at, 0, n).map(|reads| reads.len());
    assert_eq!((count(0, says.len() as u64), count(8192, 12_288), count(24_600, 5000)), (Some(6), Some(1), Some(2)));
    // A packed one can only be had whole, and there is nothing behind the last one.
    assert_eq!((count(8192, 100), count(9000, 11_480), count(0, says.len() as u64 + 1)), (None, None, None));
}

#[test]
fn a_file_with_a_table_beyond_its_end_is_not_opened() {
    let folder = Folder::new("broken");
    let path = folder.0.join("broken.bin");
    let mut all = PACKED.to_vec();
    all.extend_from_slice(&1000u32.to_le_bytes());
    all.resize(600, 0);
    std::fs::write(&path, all).unwrap();
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    assert!(GameFile::new(File::open(&there, "").unwrap()).is_err());
}

/// Many files at once, by several threads: each one's place gets its file, and who waits is told once.
#[test]
fn many_files_are_opened_at_once() {
    use windows_sys::Win32::System::Threading::CreateEventW;
    let folder = Folder::new("many");
    for i in 0..6 {
        std::fs::write(folder.0.join(format!("{i}.x")), vec![i as u8; 100 + i]).unwrap();
    }
    let names: Vec<_> = (0..8).map(|i| std::ffi::CString::new(folder.0.join(format!("{i}.x")).to_str().unwrap()).unwrap()).collect();
    let paths: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).chain([std::ptr::null()]).collect();
    // SAFETY: an event of this test's.
    let done = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    let left = Left { parts: std::sync::atomic::AtomicU32::new(3 | 0x8000_0000), _0: 0, done };
    let mut files = [std::ptr::dangling::<GameFile>(); 9];
    let there = files.as_mut_ptr() as usize;
    std::thread::scope(|scope| {
        for (i, paths) in paths.chunks(3).enumerate() {
            let many = Many { _0: [0; 4], paths: paths.as_ptr(), count: 3, left: &left, first: i * 3, files: there as *mut _ };
            let many = &raw const many as usize;
            assert_eq!(scope.spawn(move || open_many(many as *const Many)).join().unwrap(), 1);
        }
    });
    assert_eq!(left.parts.load(Relaxed), 0x8000_0000);
    // SAFETY: the event, and files that were opened for good.
    unsafe {
        assert_eq!(windows_sys::Win32::System::Threading::WaitForSingleObject(done, 0), 0);
        for (i, file) in files.iter().enumerate() {
            assert_eq!(file.as_ref().map(|file| file.bytes), (i < 6).then_some(100 + i as u64), "{i}");
        }
        CloseHandle(done);
    }
}

/// Every file of the game's can be opened, and a block of every kind in it be read.
#[test]
#[ignore = "needs the game's folder (TEQUILA_TEST_GAME)"]
fn the_games_own_files_can_be_read() {
    threads();
    let mut folders = vec![PathBuf::from(std::env::var("TEQUILA_TEST_GAME").unwrap())];
    let (mut files, mut blocks, mut bytes) = (0, [0; 16], 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap()) {
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let file = open_at(&entry.path());
            files += 1;
            let table = file.table();
            let step = (table.len() / 150).max(1);
            for i in (0..table.len().saturating_sub(1)).step_by(step) {
                let block = Block::between(table[i], table[i + 1]);
                let mut out = vec![0; block.bytes as usize];
                let reads = file.reads(block.first, out.as_mut_ptr() as usize, block.bytes).unwrap();
                assert!(block.packing.is_some() && reads.len() == usize::from(block.bytes != 0), "{} block {i}: {block:?}", file.file.name);
                assert!(reads::now(reads), "{} block {i}: {block:?}", file.file.name);
                blocks[(table[i] >> 26 & 0xF) as usize] += 1;
                bytes += out.len();
            }
        }
    }
    println!("{files} files, blocks by kind {blocks:?}, {} MiB", bytes >> 20);
    assert!(files > 100 && blocks[8] > 1000 && blocks[1] > 100 && blocks[7] > 10);
}

// Darner 4fa35c6 (GPL-3.0-or-later), including Tequila's prefetch and low-priority pools.
#[test]
fn independent_reads_reuse_synchronous_handles_and_keep_their_offsets() {
    let folder = Folder::new("parallel-reads");
    let all = bytes(1 << 20, 77);
    let path = folder.0.join("a.bin");
    std::fs::write(&path, &all).unwrap();
    let there: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let file = File::open(&there, "a.bin").unwrap();
    let (file, all) = (&file, &all);
    std::thread::scope(|scope| {
        for i in 0..8 {
            scope.spawn(move || {
                let mut out = vec![0; 65537];
                for j in 0..32 {
                    let at = (i * 16771 + j * 99733) % (all.len() - out.len());
                    file.soon(at as u64, out.len() as u64);
                    file.read(at as u64, &mut out).unwrap();
                    assert_eq!(out, all[at..at + out.len()]);
                }
            });
        }
    });
    assert_eq!(file.some(all.len() as u64, &mut [0; 8]).unwrap(), 0);
    assert_eq!(file.read(all.len() as u64 - 4, &mut [0; 8]).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    assert!((1..=8).contains(&file.free[0].lock().unwrap().len()));
    file.with_handle(true, |_| Ok(())).unwrap();
    assert_eq!(file.free[1].lock().unwrap().len(), 1);
    file.anew();
    assert_eq!(file.free[0].lock().unwrap().len(), 1);
    assert!(file.free[1].lock().unwrap().is_empty());
}

/// Both ways of reading a file give what a mod lays over it, and what is kept of those bytes is told apart from the stock ones.
#[test]
fn a_patched_file_is_read_patched() {
    let folder = Folder::new("overlay");
    let stock = bytes(20_000, 7);
    let path = folder.0.join("levels.rpf");
    std::fs::write(&path, &stock).unwrap();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let plain = File::open(&wide, "g:\\levels.rpf").unwrap();
    let mut file = File::open(&wide, "g:\\levels.rpf").unwrap();
    let range = |offset: u64, n: usize| larp_modman::lcp1::Range { file: "levels.rpf".into(), offset, old: [0; 32], new: [1; 32], bytes: vec![0xAB; n].into() };
    file.overlay = Some(vec![range(4090, 10), range(9000, 3)].into());
    let mut patched = stock.clone();
    patched[4090..4100].fill(0xAB);
    patched[9000..9003].fill(0xAB);
    for (at, n) in [(0, 20_000), (4095, 2), (4000, 100), (4096, 5000), (10_000, 100)] {
        let mut out = vec![0; n];
        file.read(at, &mut out).unwrap();
        assert_eq!(out, patched[at as usize..][..n], "{at} {n}");
        assert_eq!(*file.from_drive(at, n).unwrap(), patched[at as usize..][..n], "drive {at} {n}");
        plain.read(at, &mut out).unwrap();
        assert_eq!(out, stock[at as usize..][..n]);
    }
    let key = |file: &File, at| crate::system::store::Key::new(file, at, 16, 32, 1);
    assert!(key(&file, 4096) != key(&plain, 4096));
    assert!(key(&file, 0) == key(&plain, 0));
    assert_eq!(std::fs::read(&path).unwrap(), stock);
}
