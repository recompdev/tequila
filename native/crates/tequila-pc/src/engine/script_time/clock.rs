//! What a constant that a script uses once an update stands for at the
//! present frame rate (pure).
//!
//! The title runs every script once a frame, and its scripts were tuned at 30
//! frames a second: "after 10 updates" is a third of a second there. At 30
//! frames a second every rule gives the script's own constant.

/// A frame of the console, in seconds.
const CONSOLE_STEP: f64 = 1.0 / 30.0;
/// This near to the console's time the script's own constant stands.
const SAME: f64 = 0.01;
/// The frames the clock remembers: the longest wait of a row (500 updates,
/// 16.7 s) even at the engine's shortest step (50,000 frames).
const FRAMES: usize = 65_536;
const MIN_STEP: f32 = 1.0 / 3000.0;
const MAX_STEP: f32 = 1.0 / 15.0;

/// How a constant follows the frame time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
    /// A limit a counter of updates is compared with (`>=`, `>`): as many of
    /// the last frames as fill the same time. One slow frame is one long
    /// frame of the wait, not the end of it.
    Count,
    /// A count the script compares with `==`: as [`Rule::Count`], but it
    /// moves only when it is off by more than an eighth, so the counter does
    /// not step over it from one frame to the next.
    Mark,
    /// Added or taken off in every update.
    Step,
    /// The share of the way to a target that every update goes.
    Share,
    /// A factor of every update.
    Power,
    /// A length of time each update divides its progress by. A shorter update
    /// divides by a longer one, which is exact as long as the share is small.
    Span,
}

/// How much of the way `updates` console updates go, each taking the share `k`.
pub(super) fn share(k: f64, updates: f64) -> f64 {
    if updates == 1.0 {
        k
    } else {
        1.0 - (1.0 - k).powf(updates)
    }
}

impl Rule {
    /// Whether `constant` makes sense for the rule.
    pub(super) fn admits(self, constant: f32) -> bool {
        match self {
            Rule::Count | Rule::Mark => {
                (1.0..=500.0).contains(&constant) && constant.fract() == 0.0
            }
            Rule::Step => constant.is_finite() && constant != 0.0,
            Rule::Share => constant > 0.0 && constant < 1.0,
            Rule::Power | Rule::Span => constant.is_finite() && constant > 0.0,
        }
    }

    /// The 32 bits the script itself would load.
    pub(super) fn plain(self, constant: f32) -> u32 {
        match self {
            Rule::Count | Rule::Mark => constant as u32,
            Rule::Step | Rule::Share | Rule::Power | Rule::Span => constant.to_bits(),
        }
    }

    /// The 32 bits to load in this frame; `before` are those of the last one.
    pub(super) fn bits(self, constant: f32, before: u32, clock: &Clock) -> u32 {
        let k = f64::from(constant);
        let count = || {
            let frames = clock.frames(k * CONSOLE_STEP);
            if (f64::from(frames) - k).abs() <= k * SAME {
                constant as u32
            } else {
                frames
            }
        };
        let updates = clock.updates();
        let value = match self {
            Rule::Count => return count(),
            Rule::Mark => {
                let now = count();
                return if now.abs_diff(before) > before / 8 {
                    now
                } else {
                    before
                };
            }
            Rule::Step => k * updates,
            Rule::Share => share(k, updates),
            Rule::Power => k.powf(updates),
            Rule::Span => k / updates,
        };
        (value as f32).to_bits()
    }
}

/// The time of the last frames in which the scripts ran.
pub(super) struct Clock {
    /// When each frame ended, in seconds; a ring, the newest at `head`.
    ends: Vec<f64>,
    head: usize,
    step: f64,
}

impl Clock {
    /// Before the first frame: as if the title had run at 30 frames a second.
    pub(super) fn new() -> Self {
        let ends = (0..FRAMES)
            .map(|i| (i as f64 - (FRAMES - 1) as f64) * CONSOLE_STEP)
            .collect();
        Clock {
            ends,
            head: FRAMES - 1,
            step: CONSOLE_STEP,
        }
    }

    /// A frame of `step` seconds. The title keeps its step between 1/3000 and
    /// 1/15 of a second; shorter steps are floored, pauses left out.
    pub(super) fn add(&mut self, step: f32) -> bool {
        // A suspended tick is not elapsed script time. Keep the last good
        // values on resume rather than charging a pause to the counters.
        if !(step > 0.0 && step <= MAX_STEP) {
            return false;
        }
        self.step = f64::from(step.max(MIN_STEP));
        let end = self.ends[self.head] + self.step;
        self.head = (self.head + 1) % FRAMES;
        self.ends[self.head] = end;
        true
    }

    /// How many console updates the last frame stands for. Exactly one while
    /// it is as good as the console's.
    pub(super) fn updates(&self) -> f64 {
        let updates = self.step / CONSOLE_STEP;
        if (updates - 1.0).abs() <= SAME {
            1.0
        } else {
            updates
        }
    }

    /// The time the last `count` frames took.
    fn time(&self, count: usize) -> f64 {
        self.ends[self.head] - self.ends[(self.head + FRAMES - count) % FRAMES]
    }

    /// How many of the last frames come nearest to `seconds`, at least one.
    fn frames(&self, seconds: f64) -> u32 {
        let enough = seconds - self.step / 2.0;
        let (mut low, mut high) = (1, FRAMES - 1);
        while low < high {
            let middle = (low + high) / 2;
            if self.time(middle) >= enough {
                high = middle
            } else {
                low = middle + 1
            }
        }
        low as u32
    }
}
