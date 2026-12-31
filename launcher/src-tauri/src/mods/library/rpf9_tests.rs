use super::*;

#[test]
fn only_loose_hash_named_files_are_members() {
    assert!(is_member("Pack/data/clips/hash_00ff00ff00ff00ff"));
    assert!(is_member("hash_00FF00FF00FF00FF"));
    for other in [
        "data/hash_00ff",
        "data/hash_00ff00ff00ff00ff.bin",
        "mods/stream/hash_00ff00ff00ff00ff",
        "Pack/scripts/hash_00ff00ff00ff00ff",
        "data/hash_00ff00ff00ff00fg",
    ] {
        assert!(!is_member(other), "{other}");
    }
}

#[test]
fn folders_name_the_archive_they_belong_to() -> Result<()> {
    let game = tempfile::tempdir()?;
    std::fs::write(game.path().join("clips.rpf"), b"")?;
    let rel = "Pack/one/clips/a/hash_00ff00ff00ff00ff";
    assert_eq!(
        candidates(game.path(), rel),
        [
            (
                "clips.rpf".to_owned(),
                "clips/a/hash_00ff00ff00ff00ff".to_owned()
            ),
            ("clips.rpf".to_owned(), "a/hash_00ff00ff00ff00ff".to_owned()),
        ]
    );
    assert_eq!(
        candidates(game.path(), "x/Clips.rpf/a/hash_00ff00ff00ff00ff"),
        [("clips.rpf".to_owned(), "a/hash_00ff00ff00ff00ff".to_owned())]
    );
    assert!(candidates(game.path(), "x/other/hash_00ff00ff00ff00ff").is_empty());
    Ok(())
}

#[test]
fn a_stream_is_filled_to_its_exact_size_and_still_unpacks() {
    let content: Vec<u8> = (0..4000u32).map(|i| (i % 17) as u8).collect();
    for zlib in [false, true] {
        let shortest = (0..=9)
            .filter_map(|l| deflate(&content, l, zlib))
            .map(|s| s.len())
            .min()
            .unwrap();
        for len in shortest..shortest + 40 {
            let out = deflate_to(&content, zlib, len).unwrap();
            assert_eq!(out.len(), len);
            let chunk = Chunk {
                inflated: content.len() as u32,
                stored: len as u32,
                zlib: true,
            };
            assert_eq!(
                chunk_content(&out, &chunk).unwrap(),
                (zlib, content.clone()),
                "{len}"
            );
        }
    }
    assert!(deflate_to(&content, true, 8).is_none());
}

/// Converts a real package's members against a real game folder, which is only read:
/// `TQ_REAL=a.zip TQ_GAME=dir cargo test real_members -- --ignored --nocapture`
/// `TQ_OUT=dir` keeps the patches there. With `TQ_COPY=1` it also has `or-io` itself write a patched copy of each archive to the temporary folder and compares.
#[test]
#[ignore]
fn real_members() -> Result<()> {
    use or_io::container::rpf::gta6_patch::{BodyPatch, read_row_by_chunks, write_patched_copy};

    let source = PathBuf::from(std::env::var("TQ_REAL").context("no archive")?);
    let game = PathBuf::from(std::env::var("TQ_GAME").context("no game folder")?);
    let dir = tempfile::tempdir()?;
    let mut zip = zip::ZipArchive::new(File::open(source)?)?;
    let mut members = Vec::new();
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at)?;
        let rel = entry.name().to_owned();
        if entry.is_file() && is_member(&rel) {
            let path = dir.path().join(format!("{at}.bin"));
            std::io::copy(&mut entry, &mut File::create(&path)?)?;
            members.push((rel, path));
        }
    }
    let began = std::time::Instant::now();
    let (done, refused) = convert(&game, &members);
    println!(
        "{} members converted in {:?}",
        members.len(),
        began.elapsed()
    );
    assert!(refused.is_empty(), "{refused:?}");
    assert!(!done.is_empty());
    let keys = keys(&game)?;
    for one in done {
        let ranges =
            lcp1::parse(&one.patch, |b| Sha256::digest(b).into()).map_err(anyhow::Error::msg)?;
        let mut stock = File::open(game.join(&one.archive))?;
        for range in &ranges {
            let held = read_at(&mut stock, range.offset, range.bytes.len() as u64)?;
            assert_eq!(<[u8; 32]>::from(Sha256::digest(&held)), range.old);
        }
        let bytes: usize = ranges.iter().map(|r| r.bytes.len()).sum();
        println!(
            "{}: {} members, {} ranges, {bytes} bytes, patch file {} bytes; every old SHA-256 matches",
            one.archive,
            one.members,
            ranges.len(),
            one.patch.len()
        );
        if let Some(out) = std::env::var_os("TQ_OUT") {
            std::fs::write(
                PathBuf::from(out).join(format!("{}.patch", one.archive)),
                &one.patch,
            )?;
        }
        if std::env::var_os("TQ_COPY").is_none() {
            continue;
        }
        let mut patches = Vec::new();
        for (rel, from) in &members {
            for (archive, inner) in candidates(&game, rel) {
                if archive == one.archive
                    && let Some((mount, index)) = locate(&mut stock, &keys, &inner)?
                {
                    let entry = mount.archive.entries[index].index;
                    patches.push(BodyPatch {
                        base: mount.base,
                        entry,
                        body: std::fs::read(from)?,
                    });
                    break;
                }
            }
        }
        let out = dir.path().join("copy.rpf");
        let report = write_patched_copy(&game.join(&one.archive), &out, &keys, &patches)?;
        assert_eq!(report.bytes_written, bytes as u64);
        let mut copy = File::open(&out)?;
        for range in &ranges {
            assert!(
                read_at(&mut copy, range.offset, range.bytes.len() as u64)?[..] == range.bytes[..]
            );
        }
        for patch in &patches {
            let mount = Gta6Mount {
                base: patch.base,
                archive: or_io::container::rpf::open_at(&mut copy, patch.base, &keys)?,
            };
            assert!(read_row_by_chunks(&mount, &mut copy, &keys, patch.entry)? == patch.body);
        }
        println!(
            "{}: or-io's own patched copy has the same {} bytes at the same places, and all {} bodies read back",
            one.archive,
            bytes,
            patches.len()
        );
        drop(copy);
        std::fs::remove_file(out)?;
    }
    Ok(())
}
