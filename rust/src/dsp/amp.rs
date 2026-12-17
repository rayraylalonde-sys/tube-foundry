//! The three heads: preamp, tone stack and power amp. The pedals that clip run inside the same 4x oversampled region, so
//! they don't alias either.
//! - Channel 3 is the WREN: the acoustic-guitar simulator (`acoustic`), at the base rate.
//! - Channels 5 and 6 are the KESTREL K-800's HIGH and LOW inputs: its circuit-level preamp (`amp_k800`), the JCM800 tone
//!   stack and an EL34 power amp, at 8x.
//! - Channels 9 and 10 are the MYNA's NORMAL and OVERDRIVE: its circuit-level preamp (`amp_myna`), the SLO tone stack and
//!   a 6L6 power amp, at 8x.
//! The other numbers belonged to heads this build doesn't have; `spec::live_channel` says which head plays them now.

use super::acoustic::AcousticSim;
use super::amp_hg;
use super::amp_k800::K800;
use super::amp_myna::{self, Myna};
use super::filters::{Biquad, ToneStack};
use super::oversampler::{Doubler, Oversampler, FACTOR};
use super::pedals::Stomp;
use super::power_amp::{self, PowerAmp};
use super::state::AmpState;
use crate::spec;

fn db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Level out of the MYNA's tone stack into its power amp.
const MYNA_TONE_MAKEUP: f64 = 3.2;
/// Level out of the K-800's tone stack into its power amp.
const K800_TONE_MAKEUP: f64 = 4.0;
/// Both heads' treble ahead of the power amp, (Hz, dB): at the player's ears everything past 3 on TREBLE was too much, and
/// below 3 the tone stacks can only take another 4-5 dB off. This puts a comfortable top at 5 with the knob's whole
/// range round it.
const TOP_TRIM: (f64, f64) = (1400.0, -4.0);
/// The K-800 has no DEPTH control: its EL34 power amp's light feedback already lets the 4x12's
/// low resonance through.
const K800_DEPTH: f64 = 0.0;

/// The power amp input's coupling high-pass, at the 8x rate.
fn power_hp(fs: f64) -> Biquad {
    let mut b = Biquad::default();
    b.high_pass(fs, 35.0, 0.7);
    b
}

pub struct AmpEngine {
    fs_os: f64,
    os: Oversampler,
    acoustic: AcousticSim,
    /// The 2x stage that takes the heads from the 4x region up to 8x and back.
    x2: Doubler,
    k800: K800,
    k_tone: ToneStack,
    k_top: Biquad,
    k_hp: Biquad,
    k_pa: PowerAmp,
    myna: Myna,
    m_tone: ToneStack,
    m_top: Biquad,
    m_hp: Biquad,
    m_pa: PowerAmp,
    /// Smoothed: input level, the level into the power amp, and the output ramped down while STANDBY is on.
    s_gain: f64,
    s_master: f64,
    operate: f64,
    smooth: f64,
    last_head: usize,
}

impl AmpEngine {
    pub fn new(sample_rate: f64, max_block: usize) -> Self {
        let fs_os = sample_rate * FACTOR as f64;
        let fs8 = fs_os * 2.0;
        let mut top = Biquad::default();
        top.high_shelf(fs8, TOP_TRIM.0, TOP_TRIM.1);
        AmpEngine {
            fs_os,
            os: Oversampler::new(),
            acoustic: AcousticSim::new(sample_rate, max_block),
            x2: Doubler::new(),
            k800: K800::new(fs8),
            k_tone: ToneStack::with_parts(fs8, ToneStack::JCM800),
            k_top: top,
            k_hp: power_hp(fs8),
            k_pa: PowerAmp::with_voicing(fs8, power_amp::EL34),
            myna: Myna::new(fs8),
            m_tone: ToneStack::with_parts(fs8, ToneStack::SLO),
            m_top: top,
            m_hp: power_hp(fs8),
            m_pa: PowerAmp::new(fs8),
            s_gain: 0.0,
            s_master: 0.0,
            operate: 1.0,
            smooth: 1.0 - (-1.0 / (sample_rate * 0.02)).exp(),
            last_head: usize::MAX,
        }
    }

    pub fn os_rate(&self) -> f64 {
        self.fs_os
    }

    /// The acoustic channel's stereo side signal for the last block (see `AcousticSim::side`).
    pub fn acoustic_side(&self, n: usize) -> &[f32] {
        self.acoustic.side(n)
    }

    /// Processes a mono block in place. `pedals` run inside the oversampled region,
    /// `pedal_on[i]` is each pedal's bypass state (their `update` has been called this block).
    pub fn process(&mut self, buf: &mut [f32], p: &AmpState, pedals: &mut [(usize, Stomp)], pedal_on: &[bool]) {
        let ch = p.channel as i32;
        let head = spec::head_of(ch);
        if head == spec::HEAD_WREN {
            // the drive pedal still runs oversampled, then the body simulator at the base rate
            let mut ob = [0.0f64; FACTOR];
            for s in buf.iter_mut() {
                self.os.up(*s as f64, &mut ob);
                for o in ob.iter_mut() {
                    for ((_, e), on) in pedals.iter_mut().zip(pedal_on) {
                        *o = e.run(*o, *on);
                    }
                }
                *s = self.os.down(&ob) as f32;
            }
            self.acoustic.process(buf, p);
            self.last_head = head;
            return;
        }
        // between a head's own channels the amp keeps running; a newly selected one starts from rest
        if head != self.last_head {
            self.last_head = head;
            self.x2 = Doubler::new();
            if head == spec::HEAD_MYNA {
                self.myna.reset();
                self.m_pa.reset();
                self.m_hp.reset();
            } else {
                self.k800.reset();
                self.k_pa.reset();
                self.k_hp.reset();
            }
        }

        let base = self.fs_os / FACTOR as f64;
        let overdrive = ch == spec::MYNA_OVERDRIVE;
        let t_master = if head == spec::HEAD_MYNA {
            use spec::myna as m;
            let q = |i: usize| p.myna[i] as f64;
            self.myna.set(
                &amp_myna::Knobs { normal_gain: q(m::NORMAL_GAIN), overdrive_gain: q(m::OVERDRIVE_GAIN), bright: p.myna_bright, crunch: p.myna_crunch, od_bright: p.myna_od_bright },
                buf.len(),
                base,
            );
            self.m_tone.set(q(m::TREBLE), q(m::MIDDLE), q(m::BASS));
            self.m_pa.set(q(m::PRESENCE), q(m::DEPTH));
            let (v, a) = (if overdrive { q(m::OVERDRIVE_VOLUME) } else { q(m::NORMAL_VOLUME) }, q(m::MASTER));
            // each channel's VOLUME, then the MASTER, where 7.5 is 0 dB; both close completely at 0
            db(-16.0 + 26.0 * v) * (v * 8.0).min(1.0) * db(30.0 * (a - 0.75)) * (a * 8.0).min(1.0)
        } else {
            self.k800.set(p.gain as f64, ch == spec::K800_LOW, p.k800_bright, buf.len(), base);
            self.k_tone.set(p.treble as f64, p.middle as f64, p.bass as f64);
            self.k_pa.set(p.presence as f64, K800_DEPTH);
            // past noon the MASTER leans on the power amp instead of only getting louder; it closes completely at 0
            let m = p.master as f64;
            db(-20.0 + 38.0 * m) * (m * 12.0).min(1.0)
        };

        let mut ob = [0.0f64; FACTOR];
        for s in buf.iter_mut() {
            self.s_gain += self.smooth * (amp_hg::INPUT_VOLTS - self.s_gain);
            self.s_master += self.smooth * (t_master - self.s_master);
            self.operate += self.smooth * ((if p.standby { 0.0 } else { 1.0 }) - self.operate);
            self.os.up(*s as f64, &mut ob);
            for o in ob.iter_mut() {
                let mut v = *o;
                for ((_, e), on) in pedals.iter_mut().zip(pedal_on) {
                    v = e.run(v, *on);
                }
                let mut pair = self.x2.up(v * self.s_gain);
                for w in pair.iter_mut() {
                    // the preamp's rail droops a little with the power amp's supply
                    *w = if head == spec::HEAD_MYNA {
                        let t = self.myna.process(*w, overdrive, p.myna_crunch) * self.m_pa.rail();
                        let t = self.m_top.process(self.m_tone.process(t)) * MYNA_TONE_MAKEUP;
                        self.m_pa.process(self.m_hp.process(t) * self.s_master)
                    } else {
                        let t = self.k800.process(*w) * self.k_pa.rail();
                        let t = self.k_top.process(self.k_tone.process(t)) * K800_TONE_MAKEUP;
                        self.k_pa.process(self.k_hp.process(t) * self.s_master)
                    };
                }
                *o = self.x2.down(pair[0], pair[1]) * self.operate;
            }
            *s = self.os.down(&ob) as f32;
        }
    }
}
