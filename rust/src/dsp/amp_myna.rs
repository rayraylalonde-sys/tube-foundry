//! The MYNA head: a two-channel 100 W lead head in the SLO-100 family. Its preamp is the LEAD II channel's circuit-level
//! preamp (`amp_hg`), which already models that family's overdrive channel, with the NORMAL channel built round it from
//! the same triode stages.
//!
//! Signal path, as in the original circuit family:
//! - One 12AX7 input stage feeds both channels: LEAD II's own (`HiGain::input`).
//! - NORMAL: a 470 pF BRIGHT cap across the top of the 1M NORMAL GAIN pot (a treble lift that fades as the pot comes
//!   up), then one gain stage with a partly bypassed cathode, so it stays clean low down and breaks up near the top.
//!   CRUNCH switches in one more stage behind it: a 10k unbypassed cathode puts it on the cold side, so it clips one
//!   side early, and the channel becomes a crunch rhythm sound with the edge of the overdrive channel's grit.
//! - OVERDRIVE: LEAD II's GAIN pot and the four stages behind it (`HiGain::rest`), with its knob's useful travel spread out
//!   and less drive into the fourth stage.
//! - Both channels share one tone stack (`ToneStack::SLO`: the deeper mid scoop), after which each channel's VOLUME is
//!   its own master. Then the MASTER (a master for both channels, before the phase inverter) and LEAD II's power amp:
//!   two pairs of 6L6-style beam tetrodes biased cold with heavy feedback, PRESENCE and DEPTH in its loop (in `amp.rs`).

use super::amp_hg::{Circuit, HiGain, Stage};
use super::filters::{Biquad, OnePole};

/// Plate swing of the NORMAL channel's last stage (volts) -> the level the tone stack expects (LEAD II's scale).
const OUT_SCALE: f64 = 1.0 / 150.0;
/// The NORMAL GAIN pot, and the BRIGHT cap across the part of it above the wiper.
const GAIN_POT: f64 = 1e6;
const C_BRIGHT: f64 = 470e-12;
/// The NORMAL channel's level, clean and with CRUNCH, against the OVERDRIVE channel's: at noon they sit within about
/// 3 dB of each other, as the clipping stages hold their outputs to similar levels.
const CLEAN_TRIM: f64 = 1.0;
const CRUNCH_TRIM: f64 = 1.25;

/// The knobs and switches the preamp needs, knobs 0..1.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Knobs {
    pub normal_gain: f64,
    pub overdrive_gain: f64,
    pub bright: bool,
    pub crunch: bool,
    /// The OVERDRIVE channel's BRIGHT: LEAD II's bright shelf after the input stage.
    pub od_bright: bool,
}

pub struct Myna {
    fs: f64,
    /// LEAD II's preamp: the shared input stage and the OVERDRIVE channel.
    hg: HiGain,
    /// The BRIGHT cap round the NORMAL GAIN pot, as a correction on the resistive divider (flat when off).
    bright: Biquad,
    normal: Stage,
    crunch: Stage,
    crunch_edge: Biquad,
    dc: OnePole,
    /// Smoothed NORMAL GAIN, -1 until first set.
    gain: f64,
    last_bright: Option<bool>,
}

impl Myna {
    /// `fs` is the rate `process` is called at (the oversampled rate).
    pub fn new(fs: f64) -> Self {
        let st = |c: Circuit| Stage::new(fs, c);
        // behind the NORMAL GAIN pot (`set` replaces rs and rg): a 1.5k cathode with a small bypass cap, so its full
        // gain only comes in above the low mids
        let normal = st(Circuit { vb: 350.0, rp: 100e3, rk: 1.5e3, ck: 1e-6, ro: 49e3, cc: 22e-9, rs: 0.0, rg: GAIN_POT, rgs: 0.0, cm: 120e-12, plate_lp: 0.0 });
        // CRUNCH: a cold stage behind a 560k / 100k divider, its 10k cathode unbypassed. On a recording of the real amp its
        // crunch is fuller below 130 Hz and brighter above 4 kHz than its clean channel, hence no plate cap, and the edge
        let crunch = st(Circuit { vb: 350.0, rp: 100e3, rk: 10e3, ck: 0.0, ro: 40e3, cc: 22e-9, rs: 560e3, rg: 100e3, rgs: 0.0, cm: 20e-12, plate_lp: 0.0 });
        let mut dc = OnePole::default();
        dc.set_low_pass(fs, 10.0);
        let mut crunch_edge = Biquad::default();
        crunch_edge.high_shelf(fs, 4200.0, 4.0);
        Myna { fs, hg: HiGain::new(fs), bright: Biquad::default(), normal, crunch, crunch_edge, dc, gain: -1.0, last_bright: None }
    }

    /// Back to the no-signal operating point (called when the head is selected).
    pub fn reset(&mut self) {
        self.hg.reset();
        self.bright.reset();
        self.normal.reset();
        self.crunch.reset();
        self.crunch_edge.reset();
        self.dc.reset();
        self.gain = -1.0;
        self.last_bright = None;
    }

    fn set_gain_pot(&mut self, w: f64, bright: bool) {
        let r1 = (1.0 - w) * GAIN_POT;
        let r2 = w * GAIN_POT;
        self.normal.set_input(r1, r2);
        if bright {
            // Z1 = r1 || C, H = r2 / (Z1 + r2), divided by H at DC
            let t = r1 * C_BRIGHT;
            self.bright.analog(self.fs, [r1 + r2, (r1 + r2) * t, 0.0], [r1 + r2, r2 * t, 0.0]);
        } else {
            self.bright.analog(self.fs, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        }
    }

    /// Once per block of `n` base-rate samples.
    pub fn set(&mut self, k: &Knobs, n: usize, base_rate: f64) {
        // the OVERDRIVE channel's GAIN pot and BRIGHT shelf are LEAD II's (NORMAL's BRIGHT is the cap on its own pot)
        self.hg.set(k.overdrive_gain, k.od_bright, n, base_rate);
        let prev = self.gain;
        self.gain = if prev < 0.0 { k.normal_gain } else { prev + (1.0 - (-(n as f64) / (base_rate * 0.02)).exp()) * (k.normal_gain - prev) };
        if (self.gain - prev).abs() > 1e-7 || self.last_bright != Some(k.bright) {
            self.last_bright = Some(k.bright);
            // audio-taper pot: the wiper's share of the track
            // (the last sixth of the original's travel only adds blocking splatter, so the knob stops short of it)
            self.set_gain_pot((0.85 * self.gain.clamp(0.0, 1.0)).powf(2.2).max(0.0005), k.bright);
        }
    }

    /// One oversampled sample, in volts at the input jack. Returns the selected channel at the level the tone stack
    /// expects.
    #[inline]
    pub fn process(&mut self, v: f64, overdrive: bool, crunch: bool) -> f64 {
        let v = self.hg.input(v);
        if overdrive {
            return self.hg.rest(v);
        }
        let mut v = self.normal.process(self.bright.process(v));
        let trim = if crunch {
            v = self.crunch_edge.process(self.crunch.process(v));
            CRUNCH_TRIM
        } else {
            CLEAN_TRIM
        };
        self.dc.high_pass(v) * OUT_SCALE * trim
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const FS: f64 = 192000.0;

    /// RMS and the share of the output that is not the input's fundamental (a rough THD+N), for a 220 Hz note.
    fn drive(m: &mut Myna, amp: f64, od: bool, crunch: bool) -> (f64, f64) {
        let n = FS as usize / 2;
        let w = 2.0 * PI * 220.0 / FS;
        let (mut s, mut c, mut e) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let y = m.process(amp * (w * i as f64).sin(), od, crunch);
            if i >= n / 2 {
                s += y * (w * i as f64).sin();
                c += y * (w * i as f64).cos();
                e += y * y;
            }
        }
        let k = (n - n / 2) as f64;
        let fund = 2.0 * (s * s + c * c) / (k * k); // power of the fundamental
        let tot = e / k;
        (tot.sqrt(), ((tot - fund).max(0.0) / tot).sqrt())
    }

    #[test]
    fn channels_are_sane_and_ordered() {
        let mut out = vec![];
        for (od, crunch) in [(false, false), (false, true), (true, false)] {
            let mut m = Myna::new(FS);
            m.set(&Knobs { normal_gain: 0.5, overdrive_gain: 0.5, bright: false, crunch, od_bright: false }, 256, 48000.0);
            // a picked note at a typical DI level (0.2 peak), in volts at the jack
            let (rms, thd) = drive(&mut m, 0.2 * crate::dsp::amp_hg::INPUT_VOLTS, od, crunch);
            println!("od {od} crunch {crunch}: rms {rms:.3}, thd+n {:.1}%", thd * 100.0);
            assert!(rms.is_finite() && rms > 1e-3 && rms < 4.0);
            out.push(thd);
        }
        // clean < crunch < overdrive in distortion
        assert!(out[0] < out[1] && out[1] < out[2], "{out:?}");
    }

    #[test]
    fn normal_cleans_up_low_down() {
        let mut m = Myna::new(FS);
        m.set(&Knobs { normal_gain: 0.3, overdrive_gain: 0.5, bright: false, crunch: false, od_bright: false }, 256, 48000.0);
        let (_, thd) = drive(&mut m, 0.15 * crate::dsp::amp_hg::INPUT_VOLTS, false, false);
        assert!(thd < 0.08, "NORMAL at 3 should be clean: {:.1}%", thd * 100.0);
    }

    #[test]
    fn bright_lifts_treble_at_low_gain() {
        let tone = |bright: bool, f: f64| {
            let mut m = Myna::new(FS);
            m.set(&Knobs { normal_gain: 0.25, overdrive_gain: 0.5, bright, crunch: false, od_bright: false }, 256, 48000.0);
            let n = FS as usize / 4;
            let w = 2.0 * PI * f / FS;
            let mut e = 0.0;
            for i in 0..n {
                let y = m.process(0.01 * (w * i as f64).sin(), false, false);
                if i > n / 2 {
                    e += y * y;
                }
            }
            e
        };
        let lift = 10.0 * (tone(true, 5000.0) / tone(false, 5000.0)).log10();
        let low = 10.0 * (tone(true, 200.0) / tone(false, 200.0)).log10();
        println!("BRIGHT at NORMAL GAIN 2.5: {lift:.1} dB at 5 kHz, {low:.1} dB at 200 Hz");
        assert!(lift > 6.0 && low < 3.0);
    }

    #[test]
    #[ignore]
    fn gain_table() {
        for (od, crunch) in [(false, false), (false, true), (true, false)] {
            for g in [0.2, 0.35, 0.5, 0.7, 1.0] {
                let mut m = Myna::new(FS);
                m.set(&Knobs { normal_gain: g, overdrive_gain: g, bright: false, crunch, od_bright: false }, 256, 48000.0);
                let (rms, thd) = drive(&mut m, 0.15 * crate::dsp::amp_hg::INPUT_VOLTS, od, crunch);
                println!("od {od:5} crunch {crunch:5} gain {g:.2}: rms {rms:.3} ({:+.1} dB), thd+n {:.1}%", 20.0 * rms.log10(), thd * 100.0);
            }
        }
    }

    #[test]
    fn silence_stays_silent() {
        let mut m = Myna::new(FS);
        m.set(&Knobs { normal_gain: 1.0, overdrive_gain: 1.0, bright: true, crunch: true, od_bright: false }, 256, 48000.0);
        let mut peak: f64 = 0.0;
        for i in 0..FS as usize {
            let y = m.process(0.0, i % 2 == 0, true);
            if i > FS as usize / 2 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 1e-4, "idle output {peak:e}");
    }
}
