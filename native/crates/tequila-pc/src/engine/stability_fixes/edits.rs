//! Several changes of the title's code that only make sense together: all of them go in, or none.

use crate::engine::patch_pair::SavedPatch;
use crate::engine::title_code::{Site, compare};

/// What is done with a piece of code.
pub(super) enum How {
    /// It is only compared.
    Keep,
    /// The direct call in its last five bytes calls this function.
    Call(usize),
    /// The direct jump in its last five bytes goes to this function.
    Jump(usize),
    /// It becomes this code, which is as long.
    Bytes(Vec<u8>),
    /// A whole function, whose first instructions are so many bytes, becomes this one.
    Function(usize, usize),
}

pub(super) struct Edit {
    pub site: &'static Site,
    pub how: How,
}

/// A piece of code that is only compared.
pub(super) const fn keep(site: &'static Site) -> Edit {
    Edit { site, how: How::Keep }
}

impl Edit {
    /// # Safety
    /// As [`apply`].
    unsafe fn write(&self, base: usize) -> Result<(), String> {
        let (at, bytes) = (base + self.site.at, self.site.bytes);
        let branch = || {
            let (before, branch) = bytes.split_last_chunk::<5>().ok_or("no room for a branch")?;
            Ok::<_, &str>((at + before.len(), branch))
        };
        let first = |len: usize| bytes.get(..len).ok_or("more is displaced than was compared");
        // SAFETY: by contract; each of them compares the bytes again.
        unsafe {
            match &self.how {
                How::Keep => Ok(()),
                How::Call(hook) => {
                    let (at, old) = branch()?;
                    larp_loader::call_site(at, old, *hook)
                }
                How::Jump(hook) => {
                    let (at, old) = branch()?;
                    larp_loader::jmp_site(at, old, *hook)
                }
                How::Bytes(new) => larp_loader::patch(at, bytes, new),
                How::Function(len, hook) => larp_loader::replace(at, first(*len)?, *hook),
            }
        }
        .map_err(|e| e.to_string())
    }
}

/// Compares every place, then changes them in their order. If one cannot be changed, those before it get their
/// bytes back.
///
/// # Safety
/// The program is mapped at `base` past every site and nothing of it runs yet; each change may stand where it
/// goes, and each hook has the signature of what it stands in for.
pub(super) unsafe fn apply(base: usize, edits: &[Edit]) -> Result<(), String> {
    let sites: Vec<&Site> = edits.iter().map(|e| e.site).collect();
    // SAFETY: by contract.
    unsafe { compare(base, &sites) }?;
    for (i, edit) in edits.iter().enumerate() {
        // SAFETY: by contract; compared above.
        let Err(why) = (unsafe { edit.write(base) }) else { continue };
        for done in edits[..i].iter().rev().filter(|e| !matches!(e.how, How::Keep)) {
            let saved = SavedPatch { addr: base + done.site.at, orig: done.site.bytes.to_vec() };
            // SAFETY: what this function just wrote, before the title runs.
            if let Err(e) = unsafe { saved.restore() } {
                tracing::error!("the engine: +{:#x} could not be put back: {e}", done.site.at);
            }
        }
        return Err(format!("+{:#x}: {why}", edit.site.at));
    }
    Ok(())
}

/// Where the 32-bit displacement at `at` in the code `bytes` at `rva` leads, with `behind` bytes of its instruction
/// after it.
pub(super) const fn names(rva: usize, b: &[u8], at: usize, behind: usize) -> usize {
    let by = i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    (rva + at + 4 + behind).wrapping_add_signed(by as isize)
}

/// Where the call or jump in the last five bytes of `site` leads.
pub(super) const fn branches(site: &Site) -> usize {
    names(site.at, site.bytes, site.bytes.len() - 4, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    const FIRST: Site = Site { at: 0x1000, bytes: &[0x90, 0xE8, 1, 0, 0, 0] };
    const SECOND: Site = Site { at: 0x3000, bytes: &[0x31, 0xC0] };

    #[test]
    fn a_change_that_cannot_be_made_takes_the_ones_before_it_back() {
        extern "system" fn hook() {}
        let image = Image::new(&[&FIRST, &SECOND]);
        let edits = |new: Vec<u8>| {
            [Edit { site: &FIRST, how: How::Call(hook as *const () as usize) }, Edit { site: &SECOND, how: How::Bytes(new) }]
        };
        // SAFETY: the test's own image, of which nothing runs.
        assert!(unsafe { apply(image.base, &edits(vec![0x90])) }.unwrap_err().contains("+0x3000"));
        assert_eq!(image.read(FIRST.at, 6), FIRST.bytes);
        // SAFETY: as above.
        unsafe { apply(image.base, &edits(vec![0xB0, 1])) }.unwrap();
        assert_ne!(image.read(FIRST.at, 6), FIRST.bytes);
        assert_eq!(image.read(SECOND.at, 2), [0xB0, 1]);
    }

    #[test]
    fn a_displacement_counts_from_behind_its_instruction() {
        assert_eq!(branches(&FIRST), 0x1007);
        assert_eq!(names(0x1000, &[0x83, 0x3D, 0xFF, 0xFF, 0xFF, 0xFF, 0], 2, 1), 0x1006);
    }
}
