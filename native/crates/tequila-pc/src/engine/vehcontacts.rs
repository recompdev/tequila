//! What the wheels of a vehicle touch is kept in an object of its own (0x4360 bytes, at `+0xc0` of the vehicle's wheels). `sub_14518D310` lets go
//! of it: it reads the pointer, ends the object, and only then clears the pointer. The title calls it from the task of the vehicle's physics and from
//! whatever freezes a vehicle (`FREEZE_ENTITY_POSITION`), on two threads and under no common lock: where both have read the pointer, the second gives
//! back memory nobody has any more, and the title ends at the `int3` of its own free (title+0x3BF4, 0x80000003).
//!
//! Here the pointer is taken and cleared in one step before the title's function runs, so one of the two ends the object and the other finds none.
//! On unless `LARP_VEH_CONTACTS=0`.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const LET_GO: usize = 0x518_D310;
/// `push rsi; push rdi; push rbx; sub rsp, 0x20`.
const ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
/// `mov rax, [rcx + 0xc0]; test rax, rax; jne; mov qword [rcx + 0xc0], 0`: where the pointer is, and that it is cleared last.
const REST: [u8; 23] = [
    0x48, 0x8B, 0x81, 0xC0, 0, 0, 0, 0x48, 0x85, 0xC0, 0x75, 0x55, 0x48, 0xC7, 0x81, 0xC0, 0, 0, 0,
    0, 0, 0, 0,
];
const CONTACTS: usize = 0xC0;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The wheels being seen to, each at a place of its address.
static BUSY: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
static MET: AtomicU64 = AtomicU64::new(0);

type LetGo = unsafe extern "system" fn(usize);
type End = unsafe extern "system" fn(usize, u32) -> usize;

/// Takes the pointer out of its place: whoever gets it ends the object.
///
/// # Safety
/// `wheels` are a vehicle's, which has its pointer at [`CONTACTS`].
unsafe fn take(wheels: usize) -> usize {
    // SAFETY: by contract; aligned, and in the title's memory for as long as the call lasts.
    unsafe { &*((wheels + CONTACTS) as *const AtomicUsize) }.swap(0, Ordering::AcqRel)
}

unsafe extern "system" fn let_go(wheels: usize) {
    let busy = &BUSY[(wheels >> 4) % BUSY.len()];
    if busy.swap(wheels, Ordering::AcqRel) == wheels {
        let n = MET.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(
                "vehicle contacts: two threads let go of one vehicle's at the same time ({n} so far)"
            );
        }
    }
    // SAFETY: the title's own call: `wheels` are a vehicle's, the object has its destructor second in its table, and the original takes the same.
    unsafe {
        let object = take(wheels);
        if object != 0 {
            let end: End = std::mem::transmute(*((*(object as *const usize) + 8) as *const usize));
            end(object, 1);
        }
        let original: LetGo = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        original(wheels);
    }
    let _ = busy.compare_exchange(wheels, 0, Ordering::AcqRel, Ordering::Relaxed);
}

/// # Safety
/// The program of `build` is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(build: &str, base: usize) {
    if !super::vehfree::on(std::env::var("LARP_VEH_CONTACTS").ok().as_deref(), true) {
        tracing::info!("vehicle contacts: let go of as the title does it (LARP_VEH_CONTACTS=0)");
        return;
    }
    if build != crate::title::BUILD {
        return;
    }
    let rest = base + LET_GO + ENTRY.len();
    // SAFETY: in the program of this build; the entry is compared by `detour`.
    let done = unsafe {
        if std::slice::from_raw_parts(rest as *const u8, REST.len()) != REST {
            Err("other code there".to_owned())
        } else {
            larp_loader::detour(
                base + LET_GO,
                &ENTRY,
                &[],
                let_go as *const () as usize,
                &ORIGINAL,
            )
            .map_err(|e| e.to_string())
        }
    };
    match done {
        Ok(()) => tracing::info!(
            "vehicle contacts: let go of once, whichever thread is first (LARP_VEH_CONTACTS=0 turns it off)"
        ),
        Err(why) => tracing::warn!("vehicle contacts: as the title has them: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENDED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn end(_: usize, _: u32) -> usize {
        ENDED.fetch_add(1, Ordering::Relaxed)
    }

    unsafe extern "system" fn nothing(_: usize) {}

    #[test]
    fn of_two_threads_one_ends_the_object() {
        ORIGINAL.store(nothing as *const () as usize, Ordering::Release);
        let table = [0, end as *const () as usize];
        let object = [table.as_ptr() as usize];
        let wheels: [AtomicUsize; 0x20] = std::array::from_fn(|_| AtomicUsize::new(0));
        let (at, gate) = (wheels.as_ptr() as usize, std::sync::Barrier::new(3));
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    for _ in 0..2000 {
                        gate.wait();
                        // SAFETY: as long as the vehicle's, with a table of the test's own.
                        unsafe { let_go(at) };
                        gate.wait();
                    }
                });
            }
            for n in 0..2000 {
                wheels[CONTACTS / 8].store(object.as_ptr() as usize, Ordering::Release);
                gate.wait();
                gate.wait();
                assert_eq!(
                    (
                        ENDED.load(Ordering::Relaxed),
                        wheels[CONTACTS / 8].load(Ordering::Acquire)
                    ),
                    (n + 1, 0)
                );
            }
        });
    }
}
