//! The game's controller sounds on a DualShock 4's own speaker or headset over Bluetooth. An experiment, off by
//! default: `LARP_DS4_BT_AUDIO=speaker` or `=headset` turns it on (there is no telling yet whether a headset is
//! in, so the player says which), `LARP_DS4_BT_VOLUME` is the controller's volume, 0 to 100.
//!
//! Two reports are at work. The control report `0x11`, which carries the motors and the light bar anyway, also
//! switches the pad's audio on and sets its volumes; only the pad's reader sends it ([`Arming`] tells it what to
//! add). The stream, report `0x17`, carries 16 ms of sound at a time as four SBC frames, on a handle of its own.
//!
//! The reports' layout is from the protocol notes of DS4 Sound Link (abh1shekbana, MIT), compared with those of
//! DSZ (MIT); the code here and the encoder ([`crate::sbc`]) are ours. See `ATTRIBUTION.md`.

use std::sync::OnceLock;

use crate::sbc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Output {
    Speaker,
    Headset,
}

/// Where the sound goes, and how loud the pad plays it (its own scale, 0 to [`VOLUME_MAX`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) output: Output,
    pub(crate) volume: u8,
}

/// The pad's amplifier gets no louder above this.
const VOLUME_MAX: u8 = 0x4f;

/// Off for whatever is not a clear yes: `1` or `on` do not say where to.
fn parse(output: Option<&str>, volume: Option<&str>) -> Option<Route> {
    let output = match output?.trim().to_ascii_lowercase().as_str() {
        "speaker" => Output::Speaker,
        "headset" | "headphones" => Output::Headset,
        _ => return None,
    };
    // A headset sits on the ears: quieter unless asked.
    let usual = if output == Output::Speaker { 80 } else { 40 };
    let percent = volume.and_then(|v| v.trim().parse::<u32>().ok()).map_or(usual, |v| v.min(100));
    Some(Route { output, volume: (percent * u32::from(VOLUME_MAX) / 100) as u8 })
}

/// What the player asked for; `None`, the default, leaves everything as it was.
pub(crate) fn route() -> Option<Route> {
    static ROUTE: OnceLock<Option<Route>> = OnceLock::new();
    *ROUTE.get_or_init(|| {
        parse(
            std::env::var("LARP_DS4_BT_AUDIO").ok().as_deref(),
            std::env::var("LARP_DS4_BT_VOLUME").ok().as_deref(),
        )
    })
}

/// Whether a pad can be sent the stream: a DualShock 4 itself over Bluetooth (over USB and Sony's adapter it is a
/// sound card of Windows') that takes reports as long as the stream's.
pub(crate) fn takes_stream(dualshock4: bool, dongle: bool, bluetooth: bool, output: usize) -> bool {
    dualshock4 && !dongle && bluetooth && output >= STREAM_LEN
}

/// Audio on, in both reports. (Not `0xa2`, which can leave the pad's input out.)
const AUDIO_ON: u8 = 0xa0;
/// The control report's length without its padding; its CRC is the last four bytes.
const CONTROL_LEN: usize = 78;

/// Adds the audio's part to a Bluetooth control report: `Some` switches it on, `None` off. The motors and the
/// light bar in it stay as they are.
pub(crate) fn put_route(report: &mut [u8], route: Option<Route>) {
    if report.len() < CONTROL_LEN || report[0] != 0x11 {
        return;
    }
    let (headset, speaker) = match route {
        Some(Route { output: Output::Headset, volume }) => (volume, 0),
        Some(Route { output: Output::Speaker, volume }) => (0, volume),
        None => (0, 0),
    };
    report[2] = if route.is_some() { AUDIO_ON } else { 0 };
    // The volumes below count: headset left and right, microphone, speaker.
    report[3] |= 0xf0;
    report[21..25].copy_from_slice(&[headset, headset, 0, speaker]);
    report[25] = if route.is_some() { 0x85 } else { 0 };
    seal(&mut report[..CONTROL_LEN]);
}

/// The CRC over the report and the byte Bluetooth puts before it.
fn seal(report: &mut [u8]) {
    let (body, crc) = report.split_at_mut(report.len() - 4);
    crc.copy_from_slice(&crate::playstation::crc32(&[&[0xa2], body]).to_le_bytes());
}

/// What the pad's reader has told the pad about audio.
#[derive(Default)]
pub(crate) struct Arming {
    told: Option<Route>,
    /// The report that said so has arrived.
    arrived: bool,
    /// The pad may have its audio on.
    on: bool,
}

impl Arming {
    /// Whether a control report is due for the audio's sake.
    pub(crate) fn due(&self, wanted: Option<Route>) -> bool {
        wanted != self.told || wanted.is_none() && self.on && !self.arrived
    }

    /// Adds the audio's part to a control report about to go out. A pad whose audio was never on, or is off again,
    /// gets the report untouched.
    pub(crate) fn add(&mut self, report: &mut [u8], wanted: Option<Route>) {
        if wanted.is_none() && !self.on {
            return;
        }
        put_route(report, wanted);
        // A repeated route is still on while the next report travels.
        self.arrived &= wanted.is_some() && wanted == self.told;
        self.told = wanted;
        self.on = true;
    }

    pub(crate) fn arrived(&mut self) {
        self.arrived = true;
        self.on = self.told.is_some();
    }

    /// The last report did not go out: whatever it said is said again.
    pub(crate) fn failed(&mut self) {
        (self.told, self.arrived) = (None, false);
    }

    pub(crate) fn armed(&self) -> bool {
        self.told.is_some() && self.arrived
    }

    pub(crate) fn on(&self) -> bool {
        self.on
    }
}

const FRAMES: usize = 4;
const STREAM_LEN: usize = 462;
/// The mixer's 48 kHz samples in one stream report: 16 ms.
pub(crate) const BLOCK: usize = sbc::SAMPLES * FRAMES * 3 / 2;

/// The stream report: a running count of SBC frames, where to, the frames, zeros, the CRC; padded to `length`.
fn stream_report(count: u16, output: Output, frames: &[[u8; sbc::FRAME_LEN]; FRAMES], length: usize) -> Vec<u8> {
    let mut r = vec![0u8; STREAM_LEN];
    r[..3].copy_from_slice(&[0x17, 0x40, AUDIO_ON]);
    r[3..5].copy_from_slice(&count.to_le_bytes());
    r[5] = match output {
        Output::Speaker => 0x02,
        Output::Headset => 0x24,
    };
    for (to, frame) in r[6..].chunks_exact_mut(sbc::FRAME_LEN).zip(frames) {
        to.copy_from_slice(frame);
    }
    seal(&mut r);
    r.resize(length.max(STREAM_LEN), 0);
    r
}

/// 48 kHz to 32 kHz: up by two, a low-pass under the new half rate, down by three.
struct Resampler {
    /// The filter's taps for each of the two places an output sample has between the input's, the oldest sample's first.
    phases: [[f32; Self::TAPS]; 2],
    past: [f32; Self::TAPS - 1],
}

impl Resampler {
    const TAPS: usize = 64;
    const CUTOFF_HZ: f64 = 14_000.0;

    fn new() -> Self {
        use std::f64::consts::{PI, TAU};
        let all = Self::TAPS * 2;
        let taps: Vec<f64> = (0..all)
            .map(|i| {
                // An odd filter, one tap of the even number left at nothing.
                let x = i as f64 - (all / 2) as f64;
                let turn = TAU * i as f64 / all as f64;
                let window = 0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos();
                let cut = TAU * Self::CUTOFF_HZ / 96_000.0;
                window * if x == 0.0 { cut / PI } else { (cut * x).sin() / (PI * x) }
            })
            .collect();
        let phases = [0, 1].map(|phase| {
            let sum: f64 = taps.iter().skip(phase).step_by(2).sum();
            std::array::from_fn(|i| (taps[(Self::TAPS - 1 - i) * 2 + phase] / sum) as f32)
        });
        Self { phases, past: [0.0; Self::TAPS - 1] }
    }

    fn process(&mut self, input: &[f32; BLOCK]) -> [f32; BLOCK * 2 / 3] {
        let mut line = [0.0f32; BLOCK + Self::TAPS - 1];
        line[..Self::TAPS - 1].copy_from_slice(&self.past);
        line[Self::TAPS - 1..].copy_from_slice(input);
        self.past.copy_from_slice(&line[BLOCK..]);
        std::array::from_fn(|n| {
            let at = n * 3;
            line[at / 2..][..Self::TAPS].iter().zip(&self.phases[at % 2]).map(|(x, h)| x * h).sum()
        })
    }
}

/// The game's sound made into stream reports.
pub(crate) struct Stream {
    resampler: Resampler,
    encoder: sbc::Encoder,
    count: u16,
}

impl Stream {
    pub(crate) fn new() -> Self {
        Self { resampler: Resampler::new(), encoder: sbc::Encoder::new(), count: 0 }
    }

    /// The report with the next 16 ms, `length` long. Silence is sent like sound: the pad's decoder never runs dry.
    pub(crate) fn next(&mut self, sound: &[f32; BLOCK], output: Output, length: usize) -> Vec<u8> {
        let sound = self.resampler.process(sound);
        // One voice, on both sides of a headset and whole on the speaker.
        let mut inputs = sound.as_chunks::<{ sbc::SAMPLES }>().0.iter().map(|sound| sound.map(|x| [x, x]));
        let frames = std::array::from_fn(|_| self.encoder.encode(&inputs.next().unwrap_or([[0.0; 2]; sbc::SAMPLES])));
        let report = stream_report(self.count, output, &frames, length);
        self.count = self.count.wrapping_add(FRAMES as u16);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playstation::{Sony, crc32, output_report, release_report};
    use crate::sbc::tests::Decoder;

    const SPEAKER: Route = Route { output: Output::Speaker, volume: 0x3f };
    const HEADSET: Route = Route { output: Output::Headset, volume: 0x1f };

    fn control(motors: (u16, u16), light: Option<[u8; 3]>) -> Vec<u8> {
        output_report(Sony::DualShock4, true, 547, Some(motors), Default::default(), light)
    }

    fn sealed(report: &[u8]) -> bool {
        let (body, crc) = report.split_at(report.len() - 4);
        crc == crc32(&[&[0xa2], body]).to_le_bytes()
    }

    #[test]
    fn off_unless_the_output_is_named() {
        for off in [None, Some(""), Some("0"), Some("1"), Some("on"), Some("true"), Some("off"), Some("auto"), Some("both")] {
            assert_eq!(parse(off, Some("50")), None, "{off:?}");
        }
        assert_eq!(parse(Some(" Speaker "), None), Some(SPEAKER));
        assert_eq!(parse(Some("headset"), None), Some(HEADSET));
        assert_eq!(parse(Some("headphones"), Some("loud")), Some(HEADSET));
        let volume = |text| parse(Some("speaker"), Some(text)).unwrap().volume;
        assert_eq!((volume("0"), volume("100"), volume("9999")), (0, VOLUME_MAX, VOLUME_MAX));
    }

    #[test]
    fn only_a_dualshock_4_itself_over_bluetooth_takes_the_stream() {
        assert!(takes_stream(true, false, true, 547));
        for (dualshock4, dongle, bluetooth, output) in
            [(false, false, true, 547), (true, true, true, 547), (true, false, false, 547), (true, false, true, 78), (true, false, true, 0)]
        {
            assert!(!takes_stream(dualshock4, dongle, bluetooth, output));
        }
    }

    #[test]
    fn a_pad_without_audio_gets_every_report_byte_for_byte_as_before() {
        let mut arming = Arming::default();
        for (motors, light) in [((0, 0), None), ((0x8000, 0x4000), None), ((0xffff, 0), Some([1, 2, 3]))] {
            assert!(!arming.due(None));
            let before = control(motors, light);
            let mut report = before.clone();
            arming.add(&mut report, None);
            assert_eq!(report, before);
            arming.arrived();
            arming.failed();
        }
        assert!(!arming.on());
    }

    #[test]
    fn audio_shares_the_control_report_with_the_motors_and_the_light_bar() {
        let before = control((0x8000, 0x4000), Some([10, 20, 30]));
        for (route, volumes) in [(SPEAKER, [0, 0, 0, 0x3f]), (HEADSET, [0x1f, 0x1f, 0, 0])] {
            let mut report = before.clone();
            put_route(&mut report, Some(route));
            assert_eq!((report[2], report[3], report[25]), (0xa0, 0xf3, 0x85));
            assert_eq!(report[21..25], volumes);
            assert_eq!(report[4..21], before[4..21], "motors, light bar and blinking");
            assert_eq!(report.len(), before.len());
            assert!(sealed(&report[..78]) && report[78..].iter().all(|&b| b == 0));
        }
        let mut off = before.clone();
        put_route(&mut off, None);
        assert_eq!((off[2], off[3], off[25]), (0, 0xf3, 0));
        assert_eq!(off[4..21], before[4..21]);
        assert_eq!(off[21..25], [0; 4]);
        assert!(sealed(&off[..78]));
    }

    #[test]
    fn a_dualsense_or_wired_report_is_never_touched() {
        for (pad, bluetooth) in [(Sony::DualSense, true), (Sony::DualSense, false), (Sony::DualShock4, false)] {
            let before = output_report(pad, bluetooth, 547, Some((0x8000, 0x4000)), Default::default(), Some([1, 2, 3]));
            let mut report = before.clone();
            put_route(&mut report, Some(SPEAKER));
            assert_eq!(report, before);
        }
    }

    #[test]
    fn audio_is_armed_kept_and_switched_off_once() {
        let mut arming = Arming::default();
        let quiet = control((0, 0), None);
        assert!(arming.due(Some(SPEAKER)));
        let mut report = quiet.clone();
        arming.add(&mut report, Some(SPEAKER));
        assert!(!arming.armed(), "not before the report arrived");
        arming.arrived();
        assert!(arming.armed() && !arming.due(Some(SPEAKER)));

        // Rumble while it plays: the audio stays on, before the report arrives too.
        let mut rumble = control((0xffff, 0xffff), None);
        arming.add(&mut rumble, Some(SPEAKER));
        assert_eq!((rumble[2], rumble[6], rumble[7], rumble[24]), (0xa0, 0xff, 0xff, 0x3f));
        assert!(arming.armed());
        arming.arrived();

        // Off, once, and only then as before.
        assert!(arming.due(None));
        let mut off = quiet.clone();
        arming.add(&mut off, None);
        assert_eq!(off[2], 0);
        assert_ne!(off, quiet);
        assert!(!arming.armed() && arming.on());
        arming.arrived();
        assert!(!arming.on() && !arming.due(None));
        let mut report = quiet.clone();
        arming.add(&mut report, None);
        assert_eq!(report, quiet);
    }

    #[test]
    fn a_report_that_did_not_go_out_is_said_again() {
        let mut arming = Arming::default();
        arming.add(&mut control((0, 0), None), Some(HEADSET));
        arming.failed();
        assert!(!arming.armed() && arming.on() && arming.due(Some(HEADSET)) && arming.due(None));
        arming.add(&mut control((0, 0), None), Some(HEADSET));
        arming.arrived();
        assert!(arming.armed());
        arming.add(&mut control((0, 0), None), None);
        arming.failed();
        assert!(arming.due(None), "the pad may still have its audio on");
        arming.add(&mut control((0, 0), None), None);
        arming.arrived();
        assert!(!arming.due(None));
    }

    #[test]
    fn leaving_the_game_switches_audio_off_with_the_motors_and_the_light() {
        let mut arming = Arming::default();
        arming.add(&mut control((0, 0), None), Some(SPEAKER));
        let before = release_report(Sony::DualShock4, true, 547, true);
        let mut report = before.clone();
        arming.add(&mut report, None);
        assert_eq!((report[2], report[24], report[25]), (0, 0, 0));
        assert_eq!(report[4..21], before[4..21]);
    }

    #[test]
    fn the_stream_report_is_laid_out_as_the_pad_reads_it() {
        let frames = std::array::from_fn(|i| [i as u8 + 1; sbc::FRAME_LEN]);
        for (output, target) in [(Output::Speaker, 0x02), (Output::Headset, 0x24)] {
            let r = stream_report(0x1234, output, &frames, 547);
            assert_eq!(r.len(), 547);
            assert_eq!(r[..6], [0x17, 0x40, 0xa0, 0x34, 0x12, target]);
            for (i, frame) in frames.iter().enumerate() {
                assert_eq!(&r[6 + i * 109..][..109], frame);
            }
            assert!(r[442..458].iter().chain(&r[462..]).all(|&b| b == 0));
            assert!(sealed(&r[..462]));
        }
    }

    #[test]
    fn reports_follow_each_other_and_carry_the_game_s_sound() {
        let mut stream = Stream::new();
        let mut decoder = Decoder::new();
        // To where the count of frames starts over.
        stream.count = u16::MAX - 11;
        let mut heard = Vec::new();
        for block in 0..24usize {
            let sound = std::array::from_fn(|i| {
                0.5 * (std::f32::consts::TAU * 1000.0 * (block * BLOCK + i) as f32 / 48_000.0).sin()
            });
            let report = stream.next(&sound, Output::Speaker, 547);
            assert_eq!(u16::from_le_bytes([report[3], report[4]]), (u16::MAX - 11).wrapping_add(block as u16 * 4));
            for frame in report[6..442].chunks_exact(109) {
                heard.extend(decoder.decode(frame));
            }
        }
        // 16 ms of sound in every 16 ms: 1 kHz stays 1 kHz, as loud, on both sides, without a break between reports.
        let steady = &heard[1024..];
        let (sin, cos) = steady.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, x)| {
            let turn = std::f32::consts::TAU * 1000.0 * i as f32 / 32_000.0;
            (s + x[0] * turn.sin(), c + x[0] * turn.cos())
        });
        let scale = 2.0 / steady.len() as f32;
        let (sin, cos) = (sin * scale, cos * scale);
        assert!((sin.hypot(cos) - 0.5).abs() < 0.01, "{}", sin.hypot(cos));
        for (i, x) in steady.iter().enumerate() {
            let turn = std::f32::consts::TAU * 1000.0 * i as f32 / 32_000.0;
            assert!((x[0] - sin * turn.sin() - cos * turn.cos()).abs() < 0.02, "{i}");
            assert!((x[0] - x[1]).abs() < 1e-3);
        }
        // Silence after it.
        for _ in 0..3 {
            heard = stream.next(&[0.0; BLOCK], Output::Speaker, 547)[6..442].chunks_exact(109).flat_map(|f| decoder.decode(f)).collect();
        }
        assert!(heard.iter().flatten().all(|x| x.abs() < 1e-3));
    }

    #[test]
    fn what_32_khz_cannot_hold_does_not_fold_back() {
        let level = |hz: f32| {
            let mut resampler = Resampler::new();
            let mut out = [0.0; BLOCK * 2 / 3];
            for block in 0..3 {
                out = resampler.process(&std::array::from_fn(|i| {
                    (std::f32::consts::TAU * hz * (block * BLOCK + i) as f32 / 48_000.0).sin()
                }));
            }
            out.iter().fold(0.0f32, |peak, x| peak.max(x.abs()))
        };
        assert!((level(1000.0) - 1.0).abs() < 0.01 && level(10_000.0) > 0.9);
        assert!(level(17_500.0) < 0.01 && level(21_000.0) < 0.001);
    }
}
