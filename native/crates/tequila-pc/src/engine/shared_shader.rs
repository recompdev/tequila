//! A shader the engine gives up while a frame still draws with it.
//!
//! When a setting changes that its pictures depend on, the engine makes what it draws with anew. One of its shaders (the pointer at +0x84dca20) it frees at
//! once and makes another. But every frame takes that pointer along when it is put together (+0x7b50da), and is recorded later by other threads: a
//! frame on its way at that moment draws with memory that belongs to somebody else by then, a crash at +0x5387667. Two players met it, one of them
//! 0.4 s after antialiasing was switched on in F1.
//!
//! So the old one stays. That is some kilobytes for every such change, and nothing in play.
//!
//! Adapted from Darner (trustno1-coder, GPL-3.0-or-later), commit aa6a3bd0. `LARP_KEEP_DRAWN_SHADER=0`: as the engine has it.

/// Where the engine frees it: the call that empties it, and the one that gives its 64 bytes back.
const AT: usize = 0x0328_F9A1;
const FREES: [u8; 21] = [
    0x48, 0x89, 0xF1, // mov rcx, rsi
    0xE8, 0x87, 0x06, 0xD2, 0x01, // call +0x4fb0030
    0xBA, 0x40, 0, 0, 0, // mov edx, 40h
    0x48, 0x89, 0xF1, // mov rcx, rsi
    0xE8, 0x7A, 0xC7, 0xB0, 0x01, // call +0x4d9c130
];
/// Past both calls, to where the pointer is set to nothing.
const KEEPS: [u8; 21] = {
    let mut to = FREES;
    (to[0], to[1], to[2]) = (0xEB, FREES.len() as u8 - 2, 0x90);
    to
};

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract; the bytes are compared.
    unsafe { super::mend(base, "LARP_KEEP_DRAWN_SHADER", AT, &FREES, &KEEPS, "a shader that is drawn with") };
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_jump_ends_behind_the_calls() {
        let [jump, by, ..] = super::KEEPS;
        assert_eq!((jump, 2 + usize::from(by)), (0xEB, super::FREES.len()));
        assert_eq!(super::KEEPS[3..], super::FREES[3..]);
    }
}
