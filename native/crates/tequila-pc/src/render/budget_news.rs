//! Windows says when it gives the game more or less of the card's memory.
//!
//! What the frames know of that memory is asked for every 50 ms ([`super::card::look`]). That is often enough for what the game itself takes, but
//! when other programs leave it less, up to 50 ms of frames go on with the room there was before. Windows sets an event then: the next frame that
//! ends asks at once.
//!
//! The event says only that the room is another, never how much there is, nor what the game has in use. So the question every 50 ms stays, and is
//! all there is if Windows refuses the event, with `LARP_PC_BUDGET_NEWS=0`, and under Wine: DXVK's DXGI asks for the room on a thread of its own once
//! somebody registers, every one and a half seconds, which is later than we ask.
//!
//! A look at the event is 0.4 us a frame (RTX 4080, a build for tests), a question 0.8. The room changes seldom: with 9.5 of that card's 16 GiB taken
//! by another program it stayed what it was, and Windows said nothing. So this is for cards that are nearly full, and no frame is faster for it.
//!
//! From EngineHook's `crates/enginehook-d3d12/src/residency/news.rs` (`dfd0ad8`, GPL-3.0-or-later).
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dxgi::IDXGIAdapter3;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// The event, for as long as this is there.
struct BudgetNews {
    card: IDXGIAdapter3,
    event: HANDLE,
    cookie: u32,
}

// SAFETY: an event and a card's adapter belong to no thread; both are let go of once, by the drop.
unsafe impl Send for BudgetNews {}
// SAFETY: as above; all that is shared is the question whether the event is set.
unsafe impl Sync for BudgetNews {}

impl BudgetNews {
    fn register(card: &IDXGIAdapter3) -> windows::core::Result<BudgetNews> {
        // SAFETY: a plain creation: an event without a name, which whoever sees it set resets.
        let event = unsafe { CreateEventW(None, false, false, None) }?;
        // SAFETY: a card and an event that are there.
        match unsafe { card.RegisterVideoMemoryBudgetChangeNotificationEvent(event) } {
            Ok(cookie) => Ok(BudgetNews { card: card.clone(), event, cookie }),
            Err(why) => {
                // SAFETY: made above, and nobody else has it.
                let _ = unsafe { CloseHandle(event) };
                Err(why)
            }
        }
    }

    /// Whether the room has changed since this was asked the last time. Never waits.
    fn came(&self) -> bool {
        // SAFETY: our event.
        unsafe { WaitForSingleObject(self.event, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for BudgetNews {
    fn drop(&mut self) {
        // SAFETY: Windows is told to forget the event before it goes.
        unsafe {
            self.card.UnregisterVideoMemoryBudgetChangeNotification(self.cookie);
            let _ = CloseHandle(self.event);
        }
    }
}

fn wanted(asked: Option<&str>, wine: impl FnOnce() -> bool) -> bool {
    super::dlss_inputs::unless_off(asked) && !wine()
}

/// A frame ended: whether what is known of the room on the card is out of date. `card`: the renderer's, once there is one.
pub(super) fn came(card: impl FnOnce() -> Option<&'static IDXGIAdapter3>) -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    static NEWS: OnceLock<Option<BudgetNews>> = OnceLock::new();
    if !*WANTED.get_or_init(|| wanted(std::env::var("LARP_PC_BUDGET_NEWS").ok().as_deref(), crate::panels::f1::base::rig::on_wine)) {
        return false;
    }
    let news = match NEWS.get() {
        Some(news) => news,
        None => {
            let Some(card) = card() else { return false };
            NEWS.get_or_init(|| match BudgetNews::register(card) {
                Ok(news) => {
                    tracing::info!("PC renderer: Windows says when the room on the card changes (LARP_PC_BUDGET_NEWS)");
                    Some(news)
                }
                Err(why) => {
                    tracing::info!("PC renderer: Windows does not say when the room on the card changes ({why}): it is asked every 50 ms");
                    None
                }
            })
        }
    };
    news.as_ref().is_some_and(BudgetNews::came)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::System::Threading::SetEvent;

    use super::*;

    /// Windows' own card, which every PC has.
    fn warp() -> IDXGIAdapter3 {
        // SAFETY: plain creations.
        unsafe { CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap().EnumWarpAdapter() }.unwrap()
    }

    #[test]
    fn an_event_is_news_once() {
        let card = warp();
        let news = BudgetNews::register(&card).unwrap();
        // (Windows sets it at once, for whoever begins to listen.)
        news.came();
        assert!(!news.came());
        for _ in 0..3 {
            // SAFETY: an event of the test's.
            unsafe { SetEvent(news.event) }.unwrap();
            assert!(news.came() && !news.came());
        }
        // Twice before anybody looks is once: the question that follows is about now.
        // SAFETY: as above.
        unsafe { SetEvent(news.event).and_then(|()| SetEvent(news.event)) }.unwrap();
        assert!(news.came() && !news.came());
    }

    #[test]
    fn listeners_come_and_go_by_themselves() {
        let card = warp();
        let [first, second] = [(); 2].map(|()| BudgetNews::register(&card).unwrap());
        assert_ne!(first.cookie, second.cookie);
        drop(first);
        second.came();
        // SAFETY: an event of the test's.
        unsafe { SetEvent(second.event) }.unwrap();
        assert!(second.came());
        // Nothing is left behind: neither the events nor Windows' part of it.
        let handles = || {
            let mut n = 0;
            // SAFETY: a plain query of this process.
            unsafe { windows_sys::Win32::System::Threading::GetProcessHandleCount(windows_sys::Win32::System::Threading::GetCurrentProcess(), &mut n) };
            n
        };
        let before = handles();
        (0..2000).for_each(|_| drop(BudgetNews::register(&card).unwrap()));
        // (Other tests of this process open some meanwhile.)
        assert!(handles() < before + 1000, "{before} handles became {}", handles());
    }

    #[test]
    fn it_is_off_under_wine_and_when_the_player_says_so() {
        assert!(wanted(None, || false) && wanted(Some("1"), || false));
        assert!(!wanted(None, || true) && !wanted(Some("1"), || true));
        for off in ["0", " off ", "FALSE", "no"] {
            assert!(!wanted(Some(off), || panic!("asked for nothing")));
        }
    }

    /// Before there is a card nothing is settled; the first frame that has one registers, once, and it is not asked for again.
    #[test]
    fn the_first_frame_with_a_card_registers() {
        assert!(!came(|| None) && !came(|| None));
        came(|| Some(Box::leak(Box::new(warp()))));
        assert!(!came(|| panic!("registered already")));
    }

    fn own(device: &ID3D12Device) -> IDXGIAdapter3 {
        // SAFETY: plain creations.
        unsafe { CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap().EnumAdapterByLuid(device.GetAdapterLuid()) }.unwrap()
    }

    /// What it costs a frame, and whether Windows speaks up when the room is another. `TEQUILA_TEST_SECONDS`: watches for so long.
    /// `TEQUILA_TEST_TAKES`: another program takes so many MiB of the card meanwhile (no more than are free: it is not to push anybody out).
    #[test]
    #[ignore = "a measurement on the PC's own card"]
    fn what_the_news_cost_and_when_they_come() {
        let asked = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let card = own(&gpu.device);
        let room = || {
            let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: a plain question.
            unsafe { card.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut said) }.unwrap();
            said.Budget
        };
        let began = Instant::now();
        let news = BudgetNews::register(&card).unwrap();
        println!("registering: {:?}; set at once: {}", began.elapsed(), news.came());
        let each = |what: &str, times: u32, run: &mut dyn FnMut()| {
            let mut took: Vec<Duration> = (0..times).map(|_| { let began = Instant::now(); run(); began.elapsed() }).collect();
            took.sort_unstable();
            println!("{what}: {:?} at the median, {:?} at 99 %", took[took.len() / 2], took[took.len() * 99 / 100]);
        };
        each("a look at the event", 20_000, &mut || { std::hint::black_box(news.came()); });
        each("a question to Windows", 20_000, &mut || { std::hint::black_box(room()); });
        let mut other = asked("TEQUILA_TEST_TAKES").map(|_| {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "render::budget_news::tests::a_program_that_takes_some_of_the_card"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        });
        // What a frame every millisecond would see: the event first, then the room.
        let seconds = asked("TEQUILA_TEST_SECONDS").unwrap_or(10);
        let (mut before, mut came, mut changed, mut unsaid) = (room(), 0, 0, 0);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(seconds) {
            let (news, now) = (news.came(), room());
            came += u32::from(news);
            changed += u32::from(now != before);
            unsaid += u32::from(now != before && !news);
            if news || now != before {
                println!("{:>9.1?}: news {news}, room {} -> {} MiB", began.elapsed(), before >> 20, now >> 20);
            }
            before = now;
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("{came} news in {seconds} s, {changed} changes, {unsaid} of them without news in the same look");
        if let Some(other) = &mut other {
            assert!(other.wait().unwrap().success());
        }
    }

    #[test]
    #[ignore = "the other program of the measurement above"]
    fn a_program_that_takes_some_of_the_card() {
        let Some(most) = std::env::var("TEQUILA_TEST_TAKES").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        std::thread::sleep(Duration::from_secs(2));
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: 512 << 20,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..Default::default()
        };
        let mut heaps = Vec::new();
        for _ in 0..most / 512 {
            let mut heap: Option<ID3D12Heap> = None;
            // SAFETY: a plain creation.
            unsafe { gpu.device.CreateHeap(&desc, &mut heap) }.unwrap();
            heaps.push(heap);
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
