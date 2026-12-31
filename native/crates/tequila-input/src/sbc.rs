//! An encoder for the Bluetooth subband codec (SBC), in the one format a DualShock 4 is sent sound in:
//! 32 kHz, joint stereo, 16 blocks of 8 subbands, SNR bit allocation, bitpool 48, 109 bytes for 128 samples.
//!
//! Written from the codec's description in the Bluetooth A2DP specification (appendix B); no other encoder's
//! code is in it.

use std::f32::consts::PI;

#[cfg(test)]
const RATE: u32 = 32_000;
const SUBBANDS: usize = 8;
const BLOCKS: usize = 16;
const BITPOOL: i32 = 48;
/// Samples of each channel in one frame.
pub(crate) const SAMPLES: usize = SUBBANDS * BLOCKS;
pub(crate) const FRAME_LEN: usize = 109;

const SYNC: u8 = 0x9c;
/// 32 kHz (01), 16 blocks (11), joint stereo (11), SNR (1), 8 subbands (1).
const FORMAT: u8 = 0x7f;

/// The first half and the middle of the 80-tap prototype low-pass for 8 subbands (the specification's table
/// without the sign it folds into every other sixteen); the rest mirrors it.
const PROTOTYPE: [f32; 41] = [
    0.0, 1.565_754e-4, 3.432_564_3e-4, 5.546_202e-4, 8.239_195e-4, 1.139_925_1e-3, 1.476_401_7e-3, 1.783_717_3e-3,
    2.011_825_4e-3, 2.103_719_9e-3, 1.994_545_5e-3, 1.616_562_8e-3, 9.021_545e-4, -1.788_053_6e-4, -1.649_731e-3, -3.497_174_5e-3,
    -5.659_494_7e-3, -8.029_412e-3, -1.045_844_4e-2, -1.274_723_3e-2, -1.465_252_6e-2, -1.590_456e-2, -1.622_084_7e-2, -1.531_841e-2,
    -1.293_718e-2, -8.857_575e-3, -2.924_084_4e-3, 4.915_78e-3, 1.464_040_8e-2, 2.610_987_5e-2, 3.907_514e-2, 5.318_730_3e-2,
    6.799_894e-2, 8.298_476e-2, 9.757_539e-2, 1.111_966_9e-1, 1.232_645_5e-1, 1.332_644_1e-1, 1.407_535_1e-1, 1.453_898_5e-1,
    1.469_550_7e-1,
];
const TAPS: usize = 80;

fn tap(i: usize) -> f32 {
    PROTOTYPE[i.min(TAPS - i)]
}

/// CRC-8 with polynomial `0x1d`, from `0x0f`.
fn crc8(bytes: impl IntoIterator<Item = u8>) -> u8 {
    bytes.into_iter().fold(0x0f, |crc, byte| {
        (0..8).fold(crc ^ byte, |crc, _| if crc & 0x80 != 0 { crc << 1 ^ 0x1d } else { crc << 1 })
    })
}

/// How many bits each sample of each subband takes, by the scale factors (SNR allocation, one pool for both channels).
fn allocate(scale: &[[u8; SUBBANDS]; 2]) -> [[u8; SUBBANDS]; 2] {
    let need = |ch: usize, sb: usize| i32::from(scale[ch][sb]);
    let mut slice = scale.iter().flatten().copied().max().map_or(0, i32::from) + 1;
    let (mut count, mut step) = (0, 0);
    loop {
        slice -= 1;
        count += step;
        step = scale
            .iter()
            .flatten()
            .map(|&need| match i32::from(need) - slice {
                1 => 2,
                2..=15 => 1,
                _ => 0,
            })
            .sum();
        if count + step >= BITPOOL {
            break;
        }
    }
    if count + step == BITPOOL {
        count += step;
        slice -= 1;
    }
    let mut bits = [[0i32; SUBBANDS]; 2];
    for (ch, bits) in bits.iter_mut().enumerate() {
        for (sb, bits) in bits.iter_mut().enumerate() {
            *bits = if need(ch, sb) < slice + 2 { 0 } else { (need(ch, sb) - slice).min(16) };
        }
    }
    let places = || (0..SUBBANDS).flat_map(|sb| [(0, sb), (1, sb)]);
    for (ch, sb) in places() {
        if count >= BITPOOL {
            break;
        }
        if (2..16).contains(&bits[ch][sb]) {
            bits[ch][sb] += 1;
            count += 1;
        } else if need(ch, sb) == slice + 1 && BITPOOL > count + 1 {
            bits[ch][sb] = 2;
            count += 2;
        }
    }
    for (ch, sb) in places() {
        if count >= BITPOOL {
            break;
        }
        if bits[ch][sb] < 16 {
            bits[ch][sb] += 1;
            count += 1;
        }
    }
    bits.map(|bits| bits.map(|bits| bits as u8))
}

/// The smallest `n` with every sample below `2^(n + 1)`.
fn scale_factor(samples: impl Iterator<Item = f32>) -> u8 {
    let peak = samples.fold(0.0f32, |peak, s| peak.max(s.abs()));
    (0..15).find(|&n| peak < (2u32 << n) as f32).unwrap_or(15)
}

struct Bits<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl Bits<'_> {
    fn put(&mut self, value: u32, bits: u8) {
        for bit in (0..bits).rev() {
            self.out[self.at / 8] |= ((value >> bit & 1) as u8) << (7 - self.at % 8);
            self.at += 1;
        }
    }
}

pub(crate) struct Encoder {
    /// Each channel's last samples, the newest first.
    past: [[f32; TAPS]; 2],
    /// The prototype under each subband's cosine.
    bank: Box<[[f32; TAPS]; SUBBANDS]>,
}

impl Encoder {
    pub(crate) fn new() -> Self {
        let mut bank = Box::new([[0.0; TAPS]; SUBBANDS]);
        for (sb, row) in bank.iter_mut().enumerate() {
            for (i, at) in row.iter_mut().enumerate() {
                *at = tap(i) * ((sb as f32 + 0.5) * (i as f32 - 4.0) * PI / 8.0).cos();
            }
        }
        Self { past: [[0.0; TAPS]; 2], bank }
    }

    /// One frame from the next [`SAMPLES`] stereo samples in -1.0..=1.0.
    pub(crate) fn encode(&mut self, input: &[[f32; 2]; SAMPLES]) -> [u8; FRAME_LEN] {
        let mut bands = [[[0.0f32; SUBBANDS]; BLOCKS]; 2];
        for (block, samples) in input.as_chunks::<SUBBANDS>().0.iter().enumerate() {
            for ch in 0..2 {
                let past = &mut self.past[ch];
                past.copy_within(..TAPS - SUBBANDS, SUBBANDS);
                for (to, sample) in past.iter_mut().zip(samples.iter().rev()) {
                    let x = sample[ch];
                    *to = if x.is_finite() { (x.clamp(-1.0, 1.0) * 32767.0).round() } else { 0.0 };
                }
                for (to, row) in bands[ch][block].iter_mut().zip(self.bank.iter()) {
                    *to = row.iter().zip(past.iter()).map(|(h, x)| h * x).sum();
                }
            }
        }

        let factor = |bands: &[[f32; SUBBANDS]; BLOCKS], sb: usize| scale_factor(bands.iter().map(|block| block[sb]));
        let mut scale = [[0u8; SUBBANDS]; 2];
        let mut join = 0u8;
        for sb in 0..SUBBANDS {
            for ch in 0..2 {
                scale[ch][sb] = factor(&bands[ch], sb);
            }
            // The last subband is never joined.
            if sb == SUBBANDS - 1 {
                break;
            }
            let both: [(f32, f32); BLOCKS] = std::array::from_fn(|b| {
                let (l, r) = (bands[0][b][sb], bands[1][b][sb]);
                ((l + r) / 2.0, (l - r) / 2.0)
            });
            let joined = [scale_factor(both.iter().map(|b| b.0)), scale_factor(both.iter().map(|b| b.1))];
            if joined[0] + joined[1] < scale[0][sb] + scale[1][sb] {
                join |= 0x80 >> sb;
                for (b, (mid, side)) in both.into_iter().enumerate() {
                    (bands[0][b][sb], bands[1][b][sb]) = (mid, side);
                }
                (scale[0][sb], scale[1][sb]) = (joined[0], joined[1]);
            }
        }

        let mut out = [0u8; FRAME_LEN];
        out[..3].copy_from_slice(&[SYNC, FORMAT, BITPOOL as u8]);
        out[4] = join;
        let mut writer = Bits { out: &mut out, at: 40 };
        for &factor in scale.iter().flatten() {
            writer.put(factor.into(), 4);
        }
        let bits = allocate(&scale);
        for block in 0..BLOCKS {
            for ch in 0..2 {
                for sb in 0..SUBBANDS {
                    let width = bits[ch][sb];
                    if width == 0 {
                        continue;
                    }
                    let levels = (1u32 << width) - 1;
                    let unit = bands[ch][block][sb] / (2u32 << scale[ch][sb]) as f32;
                    let step = ((unit + 1.0) * levels as f32 / 2.0) as u32;
                    writer.put(step.min(levels - 1), width);
                }
            }
        }
        out[3] = crc8(out[1..3].iter().chain(&out[4..13]).copied());
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The decoder of the same specification, for these tests: what the controller does with a frame.
    pub(crate) struct Decoder {
        v: [[f32; 160]; 2],
    }

    impl Decoder {
        pub(crate) fn new() -> Self {
            Self { v: [[0.0; 160]; 2] }
        }

        pub(crate) fn decode(&mut self, frame: &[u8]) -> Vec<[f32; 2]> {
            assert_eq!(frame.len(), FRAME_LEN);
            assert_eq!(&frame[..3], &[0x9c, 0x7f, 48]);
            assert_eq!(frame[3], crc8(frame[1..3].iter().chain(&frame[4..13]).copied()));
            let mut at = 32;
            let mut take = |n: u8| {
                (0..n).fold(0u32, |v, _| {
                    let bit = frame[at / 8] >> (7 - at % 8) & 1;
                    at += 1;
                    v << 1 | u32::from(bit)
                })
            };
            let join = take(8) as u8;
            let mut scale = [[0u8; 8]; 2];
            for factor in scale.iter_mut().flatten() {
                *factor = take(4) as u8;
            }
            let bits = allocate(&scale);
            assert!(bits.iter().flatten().all(|&bits| bits <= 16));
            assert!(bits.iter().flatten().map(|&bits| i32::from(bits)).sum::<i32>() <= BITPOOL);
            let mut out = Vec::new();
            for _ in 0..BLOCKS {
                let mut s = [[0.0f32; 8]; 2];
                for ch in 0..2 {
                    for sb in 0..8 {
                        if bits[ch][sb] != 0 {
                            let levels = ((1u32 << bits[ch][sb]) - 1) as f32;
                            let q = take(bits[ch][sb]) as f32;
                            s[ch][sb] = (2u32 << scale[ch][sb]) as f32 * ((q * 2.0 + 1.0) / levels - 1.0);
                        }
                    }
                }
                for sb in 0..8 {
                    if join & 0x80 >> sb != 0 {
                        (s[0][sb], s[1][sb]) = (s[0][sb] + s[1][sb], s[0][sb] - s[1][sb]);
                    }
                }
                let mut pcm = [[0.0f32; 2]; 8];
                for ch in 0..2 {
                    let v = &mut self.v[ch];
                    v.copy_within(..144, 16);
                    for (k, to) in v[..16].iter_mut().enumerate() {
                        *to = (0..8).map(|sb| ((sb as f32 + 0.5) * (k as f32 + 4.0) * PI / 8.0).cos() * s[ch][sb]).sum();
                    }
                    for (j, pcm) in pcm.iter_mut().enumerate() {
                        let mut sum = 0.0;
                        for i in 0..5 {
                            // The specification's window has the sign of every other sixteen taps turned.
                            for (window, from) in [(16 * i + j, 32 * i + j), (16 * i + 8 + j, 32 * i + 24 + j)] {
                                let sign = if i % 2 == 0 { -8.0 } else { 8.0 };
                                sum += v[from] * tap(window) * sign;
                            }
                        }
                        pcm[ch] = sum / 32767.0;
                    }
                }
                out.extend(pcm);
            }
            out
        }
    }

    /// Worked out by another decoder's code (FFmpeg's): encoder and decoder here would agree on a wrong one.
    #[test]
    fn bits_are_shared_out_as_every_decoder_does() {
        for (scale, bits) in [
            // Both second rounds have something to give away.
            ([[14, 9, 6, 10, 7, 6, 4, 1], [10, 10, 9, 8, 6, 1, 1, 0]], [[11, 5, 2, 6, 3, 0, 0, 0], [6, 6, 5, 4, 0, 0, 0, 0]]),
            ([[14, 12, 8, 7, 6, 6, 3, 2], [11, 8, 7, 9, 7, 4, 1, 1]], [[10, 8, 4, 3, 2, 0, 0, 0], [7, 4, 3, 5, 2, 0, 0, 0]]),
            ([[11, 8, 9, 6, 2, 5, 3, 1], [10, 9, 10, 8, 3, 2, 3, 1]], [[9, 5, 6, 3, 0, 0, 0, 0], [7, 6, 7, 5, 0, 0, 0, 0]]),
            // One loud tone, and silence.
            ([[0, 15, 0, 0, 0, 0, 0, 0], [0; 8]], [[3, 16, 2, 2, 2, 2, 2, 2], [3, 2, 2, 2, 2, 2, 2, 2]]),
            ([[0; 8]; 2], [[3; 8]; 2]),
        ] {
            assert_eq!(allocate(&scale), bits, "{scale:?}");
        }
    }

    fn encode_all(encoder: &mut Encoder, input: &[[f32; 2]]) -> Vec<u8> {
        input.as_chunks::<SAMPLES>().0.iter().flat_map(|input| encoder.encode(input)).collect()
    }

    /// Signal to noise in dB, at the delay that fits best.
    fn snr(input: &[[f32; 2]], output: &[[f32; 2]], ch: usize) -> (usize, f32) {
        (0..160)
            .map(|delay| {
                let (mut signal, mut noise) = (0.0f64, 1e-12f64);
                for i in 400..input.len() - 200 {
                    let x = f64::from(input[i][ch]);
                    signal += x * x;
                    noise += (x - f64::from(output[i + delay][ch])).powi(2);
                }
                (delay, (10.0 * (signal / noise).log10()) as f32)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    }

    fn tones(left: f32, right: f32) -> Vec<[f32; 2]> {
        (0..SAMPLES * 32)
            .map(|i| [left, right].map(|hz| 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()))
            .collect()
    }

    #[test]
    fn frames_have_the_dualshock_4_header_length_and_crc() {
        let frame = Encoder::new().encode(&[[0.0; 2]; SAMPLES]);
        assert_eq!(FRAME_LEN, 4 + 8 + (SUBBANDS + BLOCKS * BITPOOL as usize).div_ceil(8));
        assert_eq!(&frame[..3], &[0x9c, 0x7f, 0x30]);
        assert!(frame[4..13].iter().all(|&b| b == 0), "no joined subband and no scale factor in silence");
        // CRC-8 of the specification over 7f 30 and nine zero bytes, worked out bit by bit on its own.
        let mut crc = 0x0fu8;
        for bit in (0..88).map(|i| i < 16 && 0x7f30u16 >> (15 - i) & 1 == 1) {
            let top = crc & 0x80 != 0;
            crc <<= 1;
            if top != bit {
                crc ^= 0x1d;
            }
        }
        assert_eq!(frame[3], crc);
    }

    #[test]
    fn silence_decodes_to_silence_and_sound_ends_in_it() {
        let mut encoder = Encoder::new();
        let mut decoder = Decoder::new();
        for _ in 0..4 {
            assert!(decoder.decode(&encoder.encode(&[[0.0; 2]; SAMPLES])).iter().flatten().all(|s| s.abs() < 1e-4));
        }
        for input in tones(440.0, 440.0).as_chunks::<SAMPLES>().0 {
            decoder.decode(&encoder.encode(input));
        }
        for _ in 0..2 {
            decoder.decode(&encoder.encode(&[[0.0; 2]; SAMPLES]));
        }
        assert!(decoder.decode(&encoder.encode(&[[0.0; 2]; SAMPLES])).iter().flatten().all(|s| s.abs() < 1e-4));
    }

    #[test]
    fn what_goes_in_comes_out() {
        // Mono, stereo, a subband's edge, and near the top.
        for (left, right) in [(440.0, 440.0), (300.0, 5200.0), (2000.0, 2000.0), (14_000.0, 1000.0)] {
            let input = tones(left, right);
            let (mut encoder, mut decoder) = (Encoder::new(), Decoder::new());
            let frames = encode_all(&mut encoder, &input);
            let output: Vec<_> = frames.chunks_exact(FRAME_LEN).flat_map(|f| decoder.decode(f)).collect();
            for ch in 0..2 {
                let (delay, db) = snr(&input, &output, ch);
                // A whole tone more or less fits as well.
                assert!(delay >= 73, "{left}/{right} channel {ch}: {delay}");
                assert!(db > 55.0, "{left}/{right} channel {ch}: {db} dB");
            }
        }
    }

    #[test]
    fn full_scale_and_broken_samples_stay_in_the_format() {
        let (mut encoder, mut decoder) = (Encoder::new(), Decoder::new());
        let mut input = [[0.0; 2]; SAMPLES];
        for (i, sample) in input.iter_mut().enumerate() {
            *sample = match i % 7 {
                0 => [f32::NAN, f32::INFINITY],
                n if n % 2 == 0 => [9.0, -9.0],
                _ => [-9.0, 9.0],
            };
        }
        for _ in 0..8 {
            assert!(decoder.decode(&encoder.encode(&input)).iter().flatten().all(|s| s.is_finite() && s.abs() < 3.0));
        }
    }

    /// Several tones a side, as in speech, so that no subband takes all the bits.
    fn voices() -> Vec<[f32; 2]> {
        let [low, middle, high] = [tones(440.0, 700.0), tones(3100.0, 5200.0), tones(9300.0, 7400.0)];
        (0..low.len()).map(|i| [0, 1].map(|ch| 0.6 * low[i][ch] + 0.3 * middle[i][ch] + 0.2 * high[i][ch])).collect()
    }

    /// `SBC_OUT=<file>`: writes a stream for a decoder that is not ours (`ffmpeg -i <file> ...`).
    #[test]
    #[ignore = "writes a file to look at by hand"]
    fn a_stream_for_another_decoder() {
        let Ok(to) = std::env::var("SBC_OUT") else { return };
        std::fs::write(to, encode_all(&mut Encoder::new(), &voices())).unwrap();
    }
}
