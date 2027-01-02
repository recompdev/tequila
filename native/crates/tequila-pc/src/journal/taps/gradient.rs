//! How the journal listens where the gradient has changed the code, and the rule that holds with it.
use super::*;

/// Puts `ours` around the group selector as it was wrapped above, for the journal, which only listens there: `original` is the wrapper then, so what is
/// heard is what the title gets. `false`: nothing is wrapped, and the selector is as the title has it.
///
/// # Safety
/// As for `engine::install`, after [`install`]; `ours` has the selector's signature.
pub(crate) unsafe fn around_levels(base: usize, ours: usize, original: &AtomicUsize) -> Result<bool, String> {
    if image::matches(base, LEVELS.at, LEVELS.bytes) {
        return Ok(false);
    }
    let other = |why: String| format!("what chooses a group's detail at +{:#x}: {why}", LEVELS.at);
    if LEVELS_ORIGINAL.load(Acquire) == 0 {
        return Err(other("other code".into()));
    }
    original.store(levels as *const () as usize, Release);
    // SAFETY: by contract; the entry is the jump the detour wrote, and anything else is refused.
    unsafe {
        let jump = ((base + LEVELS.at) as *const [u8; 5]).read();
        larp_loader::jmp_site(base + LEVELS.at, &jump, ours).map_err(|e| other(e.to_string()))?;
    }
    Ok(true)
}

/// Where a single object begins to change over a boundary at `end`: a coarser mesh is kept until just inside it.
pub(crate) fn turns_at(end: f32, outward: bool) -> f32 {
    if outward { end } else { end * (1.0 - SLACK) }
}

/// Over how many metres before its end a mesh of a group is blended with the next.
pub(crate) fn band(ends: &[f32; 4], last: usize, mesh: usize) -> f32 {
    widths(ends, last, SHARE).get(mesh).map_or(0.0, |width| width.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_goes_around_what_is_in_and_changes_nothing_else() {
        extern "win64" fn ours() {}
        let image = crate::engine::title_code::image::Image::new(SITES);
        let original = AtomicUsize::new(0);
        let around = || unsafe { around_levels(image.base, ours as *const () as usize, &original) };
        assert_eq!((around(), original.load(Acquire)), (Ok(false), 0), "as the title has it");
        assert!(unsafe { put_in(image.base) }.unwrap());
        let before: Vec<_> = SITES.iter().map(|s| image.read(s.at, s.bytes.len())).collect();
        assert_eq!((around(), original.load(Acquire)), (Ok(true), levels as *const () as usize));
        for (site, before) in SITES.iter().zip(before) {
            assert_eq!(image.read(site.at, site.bytes.len()) == before, site.at != LEVELS.at, "{:#x}", site.at);
        }
        assert_eq!(image.read(LEVELS.at, 1), [0xE9]);
        image.write(LEVELS.at, &[0x90]);
        assert!(around().is_err(), "somebody else's");
    }
}
