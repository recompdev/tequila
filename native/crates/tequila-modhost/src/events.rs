//! The event bus. Delivery works on a copy of the list, so a callback may subscribe,
//! unsubscribe or call the host without deadlocking.

use crate::abi::{EventCallback, Status};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const EVENTS: usize = 7;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Tick = 1,
    Input = 2,
    Camera = 3,
    Text = 4,
    Vfs = 5,
    Present = 6,
    Shutdown = 7,
}

impl Event {
    pub const ALL: [Self; EVENTS] = [
        Self::Tick,
        Self::Input,
        Self::Camera,
        Self::Text,
        Self::Vfs,
        Self::Present,
        Self::Shutdown,
    ];

    pub fn from_raw(raw: u32) -> Result<Self, Status> {
        Self::ALL
            .into_iter()
            .find(|&event| event as u32 == raw)
            .ok_or(Status::InvalidArg)
    }

    fn index(self) -> usize {
        self as usize - 1
    }
}

#[derive(Clone)]
struct Subscriber {
    token: u64,
    priority: i32,
    callback: EventCallback,
    user: usize,
    live: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct EventBus {
    last_token: u64,
    lists: [Vec<Subscriber>; EVENTS],
}

impl EventBus {
    /// Higher priority first; equal priorities in the order they subscribed.
    pub fn subscribe(
        &mut self,
        event: Event,
        priority: i32,
        callback: EventCallback,
        user: *mut c_void,
    ) -> u64 {
        self.last_token += 1;
        let list = &mut self.lists[event.index()];
        let at = list.partition_point(|s| s.priority >= priority);
        let live = Arc::new(AtomicBool::new(true));
        list.insert(
            at,
            Subscriber {
                token: self.last_token,
                priority,
                callback,
                user: user as usize,
                live,
            },
        );
        self.last_token
    }

    pub fn unsubscribe(&mut self, token: u64) -> Result<(), Status> {
        for list in &mut self.lists {
            if let Some(at) = list.iter().position(|s| s.token == token) {
                list.remove(at).live.store(false, Ordering::Release);
                return Ok(());
            }
        }
        Err(Status::NotFound)
    }

    /// Removes everyone. Tokens are not handed out again.
    pub fn clear(&mut self) {
        for list in &mut self.lists {
            for subscriber in list.drain(..) {
                subscriber.live.store(false, Ordering::Release);
            }
        }
    }

    pub fn delivery(&self, event: Event) -> Delivery {
        Delivery {
            event,
            subscribers: self.lists[event.index()].clone(),
        }
    }
}

/// Who receives one event, as of the moment it was raised.
pub struct Delivery {
    event: Event,
    subscribers: Vec<Subscriber>,
}

impl Delivery {
    /// Calls each subscriber that is still subscribed. Returns how many panicked.
    ///
    /// # Safety
    /// Every callback must still be loaded, and `payload` must be what the event's receivers expect.
    pub unsafe fn run(&self, payload: *const c_void, payload_size: usize) -> usize {
        let mut panics = 0;
        for subscriber in &self.subscribers {
            if !subscriber.live.load(Ordering::Acquire) {
                continue;
            }
            let call = AssertUnwindSafe(|| {
                // SAFETY: the subscriber gave this callback and `user`; the rest is the caller's promise.
                unsafe {
                    (subscriber.callback)(
                        self.event as u32,
                        payload,
                        payload_size,
                        subscriber.user as *mut c_void,
                    )
                }
            });
            if catch_unwind(call).is_err() {
                panics += 1;
                tracing::error!(token = subscriber.token, event = ?self.event, "mod host: an event callback panicked");
            }
        }
        panics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Probe {
        log: *const Mutex<Vec<u32>>,
        id: u32,
    }

    unsafe extern "C-unwind" fn record(_: u32, _: *const c_void, _: usize, user: *mut c_void) {
        // SAFETY: each test passes a `Probe` that outlives the delivery.
        let probe = unsafe { &*user.cast::<Probe>() };
        // SAFETY: as above.
        unsafe { &*probe.log }.lock().unwrap().push(probe.id);
    }

    unsafe extern "C-unwind" fn explode(_: u32, _: *const c_void, _: usize, _: *mut c_void) {
        panic!("test panic");
    }

    fn user(probe: &Probe) -> *mut c_void {
        std::ptr::from_ref(probe).cast_mut().cast()
    }

    fn run(bus: &EventBus, event: Event) -> usize {
        // SAFETY: the callbacks are in this test and ignore the payload.
        unsafe { bus.delivery(event).run(std::ptr::null(), 0) }
    }

    #[test]
    fn priority_order_and_unsubscribe() {
        let log = Mutex::new(Vec::new());
        let probes: Vec<_> = (0..4).map(|id| Probe { log: &log, id }).collect();
        let mut bus = EventBus::default();
        let tokens: Vec<_> = [0, 10, -5, 10]
            .into_iter()
            .zip(&probes)
            .map(|(priority, p)| bus.subscribe(Event::Tick, priority, record, user(p)))
            .collect();
        assert!(tokens.windows(2).all(|w| w[0] < w[1]));
        run(&bus, Event::Tick);
        assert_eq!(*log.lock().unwrap(), [1, 3, 0, 2]);
        bus.unsubscribe(tokens[3]).unwrap();
        assert_eq!(bus.unsubscribe(tokens[3]), Err(Status::NotFound));
        log.lock().unwrap().clear();
        run(&bus, Event::Tick);
        assert_eq!(*log.lock().unwrap(), [1, 0, 2]);
    }

    #[test]
    fn all_events_are_separate() {
        let log = Mutex::new(Vec::new());
        let probes: Vec<_> = (1..=7).map(|id| Probe { log: &log, id }).collect();
        let mut bus = EventBus::default();
        for (event, probe) in Event::ALL.into_iter().zip(&probes) {
            assert_eq!(Event::from_raw(event as u32), Ok(event));
            bus.subscribe(event, 0, record, user(probe));
        }
        for event in Event::ALL {
            run(&bus, event);
        }
        assert_eq!(*log.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(Event::from_raw(0), Err(Status::InvalidArg));
        assert_eq!(Event::from_raw(8), Err(Status::InvalidArg));
    }

    #[test]
    fn a_panic_does_not_stop_the_others() {
        let log = Mutex::new(Vec::new());
        let probe = Probe { log: &log, id: 9 };
        let mut bus = EventBus::default();
        bus.subscribe(Event::Input, 1, explode, std::ptr::null_mut());
        bus.subscribe(Event::Input, 0, record, user(&probe));
        assert_eq!(run(&bus, Event::Input), 1);
        assert_eq!(*log.lock().unwrap(), [9]);
    }

    #[test]
    fn removal_after_the_copy_is_honoured_and_tokens_stay_monotonic() {
        let log = Mutex::new(Vec::new());
        let probe = Probe { log: &log, id: 1 };
        let mut bus = EventBus::default();
        let first = bus.subscribe(Event::Tick, 0, record, user(&probe));
        let delivery = bus.delivery(Event::Tick);
        bus.clear();
        // SAFETY: the callback is in this test and ignores the payload.
        unsafe { delivery.run(std::ptr::null(), 0) };
        assert!(log.lock().unwrap().is_empty());
        assert!(bus.subscribe(Event::Tick, 0, record, user(&probe)) > first);
    }
}
