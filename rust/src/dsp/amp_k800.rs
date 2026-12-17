//! The KESTREL K-800 preamp: a single-channel British master-volume lead preamp of the early
//! 1980s (the 2203 circuit family), modelled at circuit level in real volts with the triode
//! stages of `amp_hg`.
//!
//! Signal path, as in the original circuit:
//! - HIGH input: the guitar through a 68k grid stopper into the first 12AX7 stage (100k plate,
//!   2.7k cathode with a small bypass cap: full gain in the upper mids and treble, less below).
//!   LOW input: the same stage behind two 68k resistors, so half the signal (-6 dB).
//! - A small coupling cap, a 470k resistor with a 470 pF "treble peaker" across it, then the 1M
//!   audio-taper PREAMP pot with a 1 nF bright cap from its top to the wiper. The bright cap
//!   matters at low PREAMP settings (a big treble lift) and fades out as the pot comes up.
//!   (The coupling caps and the first bypass cap are smaller than the original's: matched to captures of a real 2203,
//!   whose lows are much tighter going into the clipping than those values give here.)
//! - The cold clipper: a 12AX7 stage with an unbypassed 10k cathode. It idles near cutoff, so it
//!   clips one side early: this is where the amp's crunch and its 2nd harmonic come from.
//! - A small coupling cap, 470k / 470k divider, then the third stage (100k plate, 820R cathode with
//!   0.68 uF): it adds gain and its own, more symmetric clipping on top.
//! - DC-coupled into a cathode follower that drives the tone stack. The follower cuts off when
//!   the plate before it swings down further than its idle current can follow into the tone
//!   stack's load, so it flattens one side of the waveform hard; the other side only meets the
//!   supply. That one-sided squash is the follower's part of the sound.
//! - The tone stack (`ToneStack::JCM800`), MASTER, and an EL34-style power amp with presence in
//!   its feedback loop (in `amp.rs`).
//!
//! The panel's BRIGHT mini toggle adds a treble lift after the first stage (a bright cap's worth,
//! +5 dB above about 2.2 kHz), as on the Onyx head.

use super::amp_hg::{Circuit, Stage};
use super::filters::{Biquad, OnePole};

/// Plate swing of the cathode follower (volts) -> the level the tone stack and power amp expect.
const OUT_SCALE: f64 = 1.0 / 150.0;

/// PREAMP pot, the attenuator resistor in series with it, the treble peaker across that resistor,
/// and the bright cap across the top of the pot.
const POT: f64 = 1e6;
const RS: f64 = 470e3;
const C_PEAKER: f64 = 470e-12;
/// (The original's 1 nF cap: it makes low PREAMP settings bright and edgy, as captures of a real 2203 are.)
const C_BRIGHT: f64 = 1e-9;

/// Cathode follower: how far the plate before it can fall (volts) before the follower cuts off
/// (its idle current into the tone stack's load), and how far it can rise before it meets the supply.
const CF_DOWN: f64 = 105.0;
const CF_UP: f64 = 125.0;

/// PREAMP knob (0..1) -> the turn of the original pot: the same, so that the numbers on the knob are the real amp's,
/// matched to captures of a real 2203: the edge of breakup around 3-4, classic crunch around 5, heavy around 7 and
/// flat out at 10.
fn turn(knob: f64) -> f64 {
    knob.clamp(0.0, 1.0)
}

/// Smooth limit of `x` to `lim`, sharpness `p` (higher = harder knee).
#[inline]
fn knee(x: f64, lim: f64, p: f64) -> f64 {
    let r = (x / lim).abs();
    x / (1.0 + r.powf(p)).powf(1.0 / p)
}

pub struct K800 {
    fs: f64,
    stages: [Stage; 3],
    /// The peaker and bright caps around the PREAMP pot, as a correction on top of the plain
    /// resistive divider the second stage's input network already models.
    caps: Biquad,
    /// The BRIGHT switch's shelf after the first stage.
    bright: Biquad,
    last_bright: Option<bool>,
    dc: OnePole,
    /// Smoothed PREAMP knob, -1 until first set.
    gain: f64,
    /// Input level: 1 for HIGH, 0.5 for LOW.
    input: f64,
}

impl K800 {
    /// `fs` is the rate `process` is called at (the oversampled rate).
    pub fn new(fs: f64) -> Self {
        let st = |c: Circuit| Stage::new(fs, c);
        let stages = [
            // first stage: the guitar straight into the grid through the 68k stopper, 1M to ground
            st(Circuit { vb: 300.0, rp: 100e3, rk: 2.7e3, ck: 0.15e-6, ro: 10e3, cc: 0.0, rs: 0.0, rg: 1e6, rgs: 68e3, cm: 110e-12, plate_lp: 0.0 }),
            // cold clipper, behind the 470k and the PREAMP pot (`set` replaces rs and rg)
            st(Circuit { vb: 300.0, rp: 100e3, rk: 10e3, ck: 0.0, ro: 38e3, cc: 2.2e-9, rs: RS, rg: POT, rgs: 0.0, cm: 20e-12, plate_lp: 0.0 }),
            // third stage, behind the 470k / 470k divider; its plate drives the cathode follower
            st(Circuit { vb: 310.0, rp: 100e3, rk: 820.0, ck: 0.68e-6, ro: 91e3, cc: 2.2e-9, rs: 470e3, rg: 330e3, rgs: 0.0, cm: 110e-12, plate_lp: 7500.0 }),
        ];
        let mut dc = OnePole::default();
        dc.set_low_pass(fs, 10.0);
        K800 { fs, stages, caps: Biquad::default(), bright: Biquad::default(), last_bright: None, dc, gain: -1.0, input: 1.0 }
    }

    /// Back to the no-signal operating point (called when the amp is selected).
    pub fn reset(&mut self) {
        for s in self.stages.iter_mut() {
            s.reset();
        }
        self.caps.reset();
        self.bright.reset();
        self.dc.reset();
        self.gain = -1.0;
    }

    /// The divider into the cold clipper with the wiper `w` (0..1) along the pot: sets the stage's
    /// resistive input network, and `caps` to the ratio between the network with its two caps and
    /// without them.
    fn set_pot(&mut self, w: f64) {
        let r1 = (1.0 - w) * POT; // pot track above the wiper
        let r2 = w * POT; // below it
        self.stages[1].set_input(RS + r1, r2);
        // Z1 = (RS || C_PEAKER) + (r1 || C_BRIGHT), H = r2 / (Z1 + r2); divided by H at DC
        let (a, b) = (RS * C_PEAKER, r1 * C_BRIGHT);
        let total = RS + r1 + r2;
        self.caps.analog(
            self.fs,
            [total, total * (a + b), total * a * b],
            [total, r2 * (a + b) + RS * b + r1 * a, r2 * a * b],
        );
    }

    /// Once per block of `n` base-rate samples: the PREAMP knob (0..1), the input jack and BRIGHT.
    pub fn set(&mut self, gain: f64, low_input: bool, bright: bool, n: usize, base_rate: f64) {
        self.input = if low_input { 0.5 } else { 1.0 };
        if self.last_bright != Some(bright) {
            self.last_bright = Some(bright);
            self.bright.high_shelf(self.fs, 2200.0, if bright { 5.0 } else { 0.0 });
        }
        let prev = self.gain;
        if prev < 0.0 {
            self.gain = gain;
        } else {
            self.gain += (1.0 - (-(n as f64) / (base_rate * 0.02)).exp()) * (gain - prev);
        }
        if (self.gain - prev).abs() > 1e-7 {
            // audio-taper pot: the wiper's share of the track
            self.set_pot(turn(self.gain).powf(2.2).max(0.002));
        }
    }

    /// One oversampled sample, in volts at the input jack; the result is at the level the
    /// tone stack expects.
    #[inline]
    pub fn process(&mut self, v: f64) -> f64 {
        let v = self.stages[0].process(v * self.input);
        let v = self.stages[1].process(self.caps.process(self.bright.process(v)));
        let v = self.stages[2].process(v);
        // cathode follower: cuts off hard on the way down, soft against the supply on the way up
        let v = if v < 0.0 { knee(v, CF_DOWN, 2.6) } else { knee(v, CF_UP, 2.2) };
        self.dc.high_pass(v) * OUT_SCALE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const FS: f64 = 192000.0;

    #[test]
    fn operating_points_are_sane() {
        let k = K800::new(FS);
        for (i, s) in k.stages.iter().enumerate() {
            let vp = s.c.vb - s.c.rp * s.ip_q;
            println!("stage {}: Ip {:.3} mA, Vp {:.1} V", i + 1, s.ip_q * 1e3, vp);
            assert!(s.ip_q > 0.0 && vp > 0.3 * s.c.vb && vp < 0.99 * s.c.vb, "stage {} operating point", i + 1);
        }
        // the cold clipper idles far closer to cutoff than the stages around it
        assert!(k.stages[1].ip_q < 0.5 * k.stages[0].ip_q);
    }

    /// Steady-state peak-to-peak output for a sine at the input jack.
    fn pp(k: &mut K800, amp: f64, hz: f64) -> f64 {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for n in 0..(FS as usize / 2) {
            let y = k.process(amp * (2.0 * PI * hz * n as f64 / FS).sin());
            if n > FS as usize / 4 {
                lo = lo.min(y);
                hi = hi.max(y);
            }
        }
        hi - lo
    }

    #[test]
    fn bright_cap_lifts_treble_at_low_preamp_only() {
        let tilt = |g: f64| {
            let mut k = K800::new(FS);
            k.set(g, false, false, 256, 48000.0);
            let lo = pp(&mut k, 0.001, 200.0);
            let mut k = K800::new(FS);
            k.set(g, false, false, 256, 48000.0);
            let hi = pp(&mut k, 0.001, 3000.0);
            20.0 * (hi / lo).log10()
        };
        let (low, high) = (tilt(0.25), tilt(1.0));
        println!("3 kHz over 200 Hz: {low:.1} dB at PREAMP 2.5, {high:.1} dB at 10");
        // the original's 1 nF cap: a big lift low down, as on captures of a real one
        assert!(low > high + 6.0 && low < high + 20.0);
    }

    #[test]
    fn bright_switch_lifts_the_treble() {
        let at = |bright: bool, hz: f64| {
            let mut k = K800::new(FS);
            k.set(0.5, false, bright, 256, 48000.0);
            pp(&mut k, 0.0005, hz)
        };
        let d = 20.0 * (at(true, 5000.0) / at(false, 5000.0)).log10() - 20.0 * (at(true, 200.0) / at(false, 200.0)).log10();
        println!("BRIGHT: {d:+.1} dB at 5 kHz relative to 200 Hz");
        assert!(d > 3.0);
    }

    #[test]
    fn low_input_has_less_gain() {
        let mut k = K800::new(FS);
        k.set(0.3, false, false, 256, 48000.0);
        let hi = pp(&mut k, 0.002, 1000.0);
        let mut k = K800::new(FS);
        k.set(0.3, true, false, 256, 48000.0);
        let lo = pp(&mut k, 0.002, 1000.0);
        let d = 20.0 * (hi / lo).log10();
        println!("HIGH over LOW: {d:.1} dB");
        assert!((4.0..8.0).contains(&d));
    }

    #[test]
    fn clipping_is_asymmetric() {
        // a crunch setting: PREAMP at 6.5, picked moderately
        let mut k = K800::new(FS);
        k.set(0.65, false, false, 256, 48000.0);
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        let (mut h2c, mut h2s, mut h1c, mut h1s) = (0.0, 0.0, 0.0, 0.0);
        let f = 220.0;
        for n in 0..FS as usize {
            let t = n as f64 / FS;
            let y = k.process(0.15 * (2.0 * PI * f * t).sin());
            assert!(y.is_finite());
            if n > FS as usize / 2 {
                lo = lo.min(y);
                hi = hi.max(y);
                h1c += y * (2.0 * PI * f * t).cos();
                h1s += y * (2.0 * PI * f * t).sin();
                h2c += y * (2.0 * PI * 2.0 * f * t).cos();
                h2s += y * (2.0 * PI * 2.0 * f * t).sin();
            }
        }
        let h2 = 20.0 * ((h2c * h2c + h2s * h2s).sqrt() / (h1c * h1c + h1s * h1s).sqrt()).log10();
        println!("driven: +{hi:.2} / {lo:.2}, 2nd harmonic {h2:.1} dB");
        assert!(hi < 2.0 && lo > -2.0);
        assert!(h2 > -30.0, "a 2203-style preamp keeps a clear 2nd harmonic at crunch settings");
    }

    /// PREAMP builds up as the real one does: clean at 1, breaking up by 2-3, crunch at 5, and still building to 10.
    #[test]
    fn preamp_builds_up_over_the_whole_knob() {
        let thd = |g: f64| {
            let mut k = K800::new(FS);
            k.set(g, false, false, 256, 48000.0);
            let (w, n) = (2.0 * PI * 220.0 / FS, FS as usize / 2);
            let (mut c, mut s, mut e) = (0.0, 0.0, 0.0);
            for i in 0..n {
                let y = k.process(0.6 * (w * i as f64).sin());
                if i >= n / 2 {
                    c += y * (w * i as f64).cos();
                    s += y * (w * i as f64).sin();
                    e += y * y;
                }
            }
            let m = (n / 2) as f64;
            let fund = 2.0 * (c * c + s * s) / (m * m);
            ((e / m - fund).max(0.0) / fund).sqrt()
        };
        let t: Vec<f64> = (1..=10).map(|i| thd(i as f64 / 10.0)).collect();
        println!("distortion at PREAMP 1..10: {}", t.iter().map(|v| format!("{:.0}%", v * 100.0)).collect::<Vec<_>>().join(" "));
        assert!(t[0] < 0.04 && (0.2..0.4).contains(&t[4]) && t[9] > 0.35);
        assert!(t.windows(2).all(|w| w[1] > w[0]), "a dead spot on the knob");
    }

    #[test]
    fn silence_stays_silent_and_recovers() {
        let mut k = K800::new(FS);
        k.set(1.0, false, false, 256, 48000.0);
        for n in 0..FS as usize / 2 {
            k.process(2.0 * (2.0 * PI * 110.0 * n as f64 / FS).sin());
        }
        let mut tail: f64 = 0.0;
        for n in 0..2 * FS as usize {
            let y = k.process(0.0);
            if n > FS as usize {
                tail = tail.max(y.abs());
            }
        }
        println!("tail after drive: {tail:e}");
        assert!(tail < 1e-3);
    }
}
