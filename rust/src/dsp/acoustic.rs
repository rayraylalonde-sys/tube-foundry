//! The amp's ACOUSTIC channel: turns a magnetic-pickup DI into a miked acoustic guitar.
//! Pickup correction → "sparkle" exciter → modal body IR → air/top resonances → EQ.
//! The body's spectral envelope was tone-matched (1/3-octave LTAS, octave-smoothed below
//! 250 Hz where the notes played dominate) to a steel-string dreadnought recording (Ibanez
//! AAD300CE), played from a real magnetic-pickup DI.
//!
//! Knob meanings on this channel: GAIN = BODY (how much of the body's ringing tail
//! is heard; low = drier, piezo-like), BASS/MIDDLE/TREBLE = EQ (centre = matched, TREBLE 6 dB under),
//! PRESENCE = AIR (sparkle + top shelf), DEPTH = RESO (air-cavity/top-plate
//! resonances), MASTER = LEVEL.

use super::convolver::normalize;
use super::filters::Biquad;
use super::state::AmpState;
use std::f64::consts::PI;

fn db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Body spectral envelope in dB at the 1/3-octave centres 20 Hz · 2^(i/3), i = 0..30.
const BODY_DB: [f64; 31] = [
    26.0, 26.0, 26.0, 26.0, 26.0, 26.0, 26.0, 19.1, 15.8, -4.8, 11.9, 21.2, 14.7, 6.6, 18.7, -10.5, -8.4, -1.9, 2.4, -4.5,
    -0.7, -0.4, 1.2, -11.1, -8.2, -11.8, -9.6, -10.5, -4.9, 0.4, 0.4,
];

/// Loudness make-up so the channel sits near the clean channel's level.
const MAKEUP: f64 = 29.6;

const MAX_TAPS: usize = 2048;
const LANES: usize = 8;

/// xorshift32; the body IR must come out identical in the C# version.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f64 / 16_777_216.0
    }
}

/// Envelope gain (dB) at `f`, interpolated on a log-frequency axis, clamped at the ends.
fn body_db(f: f64) -> f64 {
    let pos = 3.0 * (f / 20.0).log2();
    if pos <= 0.0 {
        return BODY_DB[0];
    }
    let i = pos.floor() as usize;
    if i >= BODY_DB.len() - 1 {
        return BODY_DB[BODY_DB.len() - 1];
    }
    let t = pos - i as f64;
    BODY_DB[i] + (BODY_DB[i + 1] - BODY_DB[i]) * t
}

/// The body's impulse response: a sum of exponentially decaying modes, sparse and
/// long-ringing in the lows, dense and short in the highs. Each mode's amplitude is
/// set so the power spectrum follows `BODY_DB` whatever the mode density and decay.
pub fn body_ir(fs: f64) -> Vec<f32> {
    let n = MAX_TAPS.min((fs * 0.045) as usize);
    let mut ir = vec![0.0f64; n];
    let mut rng = Rng(0x2F6B_9A1D);
    let top = 18000.0f64.min(0.45 * fs);
    let mut f = 70.0;
    while f < top {
        let spacing = (0.30 * (f / 70.0).powf(-0.75)).max(0.018);
        let df = f * spacing;
        let fk = f * (1.0 + (rng.next() - 0.5) * spacing);
        let t60 = (if fk < 250.0 { 0.040 } else { 1.0f64 }).min(0.06 * (fk / 250.0).powf(-0.55));
        let tau = t60 / 6.91;
        let amp = (df / tau).sqrt() * db(body_db(fk)) * (0.55 + 0.9 * rng.next());
        let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
        // decaying sine by recursion: rotate a phasor and shrink it every sample
        let (w, d) = (2.0 * PI * fk / fs, (-1.0 / (fs * tau)).exp());
        let (c, s) = (w.cos() * d, w.sin() * d);
        let (mut re, mut im) = (sign * amp, 0.0);
        for v in ir.iter_mut() {
            *v += im;
            let r2 = re * c - im * s;
            im = re * s + im * c;
            re = r2;
        }
        f += df;
    }
    let mut out: Vec<f32> = ir.iter().map(|&v| v as f32).collect();
    normalize(&mut out, fs);
    out
}

/// Direct-form FIR that returns the body IR's first 2.5 ms ("head") and the rest
/// ("tail") separately, so BODY can scale the ringing without changing the attack.
struct BodyFir {
    /// Reversed taps; `head` holds only the last (earliest) taps of the reversed IR.
    head: Vec<f32>,
    tail: Vec<f32>,
    hist: Vec<f32>,
    pos: usize,
}

impl BodyFir {
    fn new(ir: &[f32], fs: f64) -> Self {
        let len = ir.len().clamp(1, MAX_TAPS);
        let padded = len.div_ceil(LANES) * LANES;
        let head_len = ((fs * 0.0025) as usize + 1).div_ceil(LANES).min(padded / LANES) * LANES;
        let (mut head, mut tail) = (vec![0.0f32; head_len], vec![0.0f32; padded]);
        for (i, &v) in ir.iter().take(len).enumerate() {
            let fade = if i + 64 > len { (len - i) as f32 / 64.0 } else { 1.0 };
            // tail weight: 0 before 0.5 ms, raised cosine up to 1 at 2.5 ms
            let u = ((i as f64 / fs - 0.0005) / 0.002).clamp(0.0, 1.0);
            let w = (0.5 - 0.5 * (PI * u).cos()) as f32;
            if i < head_len {
                head[head_len - 1 - i] = v * fade * (1.0 - w);
            }
            tail[padded - 1 - i] = v * fade * w;
        }
        BodyFir { head, tail, hist: vec![0.0; padded * 2], pos: 0 }
    }

    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let n = self.tail.len();
        self.pos = (self.pos + 1) % n;
        self.hist[self.pos] = x;
        self.hist[self.pos + n] = x;
        let h = &self.hist[self.pos + 1..self.pos + 1 + n];
        let (mut a, mut b) = ([0.0f32; LANES], [0.0f32; LANES]);
        for (hc, kt) in h.chunks_exact(LANES).zip(self.tail.chunks_exact(LANES)) {
            for k in 0..LANES {
                b[k] += hc[k] * kt[k];
            }
        }
        for (hc, kh) in h[n - self.head.len()..].chunks_exact(LANES).zip(self.head.chunks_exact(LANES)) {
            for k in 0..LANES {
                a[k] += hc[k] * kh[k];
            }
        }
        (a.iter().sum(), b.iter().sum())
    }
}

/// Crossovers of the shaper's four bands. Each band is the residual of the ones below, so
/// the bands always sum back to the input.
const SPLIT_HZ: [f64; 3] = [400.0, 1500.0, 5000.0];

// The DECAY switch.

/// DECAY: the slowest each band may fade after a pick, dB/s (a real top soaks up the
/// string's energy, trebles fastest). Well over what a dreadnought's recording measures: at the measured rates the
/// switch only touched notes held for a second or more, and couldn't be heard in ordinary playing.
const DECAY_DB_S: [f64; 4] = [32.0, 30.0, 38.0, 56.0];
fn coef(fs: f64, ms: f64) -> f64 {
    1.0 - (-1000.0 / (fs * ms)).exp()
}

/// The acoustic channel's DECAY, applied to the pickup-corrected string signal before the body: it caps each band's
/// envelope so a note can't ring on the way an electric's does.
struct Shaper {
    split: [Biquad; 3],
    env: [f64; 4],
    slow: [f64; 4],
    /// The envelope a band may not exceed.
    cap: [f64; 4],
    gain: [f64; 4],
    env_a: f64,
    env_r: [f64; 4],
    slow_a: f64,
    gain_a: [f64; 4],
    decay_k: [f64; 4],
    /// How far the switch has faded in, and its step.
    mix: f64,
    mix_a: f64,
}

impl Shaper {
    fn new(fs: f64) -> Self {
        let mut split = [Biquad::default(); 3];
        for (b, f) in split.iter_mut().zip(SPLIT_HZ) {
            b.low_pass(fs, f, 0.7071);
        }
        Shaper {
            split,
            env: [0.0; 4],
            slow: [0.0; 4],
            cap: [0.0; 4],
            gain: [1.0; 4],
            env_a: coef(fs, 1.0),
            env_r: [coef(fs, 40.0), coef(fs, 20.0), coef(fs, 10.0), coef(fs, 10.0)],
            slow_a: coef(fs, 30.0),
            gain_a: [coef(fs, 8.0), coef(fs, 4.0), coef(fs, 2.0), coef(fs, 1.0)],
            decay_k: DECAY_DB_S.map(|r| db(-r / fs)),
            mix: 0.0,
            mix_a: coef(fs, 15.0),
        }
    }

    #[inline]
    fn process(&mut self, x: f64, decay: bool) -> f64 {
        self.mix += self.mix_a * ((if decay { 1.0 } else { 0.0 }) - self.mix);
        if !decay && self.mix < 1e-4 {
            self.mix = 0.0;
            return x;
        }
        let mut b = [0.0f64; 4];
        let mut r = x;
        for (bi, f) in b.iter_mut().zip(self.split.iter_mut()) {
            *bi = f.process(r);
            r -= *bi;
        }
        b[3] = r;
        let mut y = 0.0;
        for i in 0..4 {
            let a = b[i].abs();
            let k = if a > self.env[i] { self.env_a } else { self.env_r[i] };
            self.env[i] += k * (a - self.env[i]);
            self.slow[i] += self.slow_a * (self.env[i] - self.slow[i]);
            let e = self.env[i] + 1e-9;
            // the cap follows the band up whenever it jumps 3 dB over its recent level (new energy from a pick in this
            // band; a pick elsewhere doesn't refresh it), then falls at the band's decay rate
            if e > 1.4 * self.slow[i] {
                self.cap[i] = self.cap[i].max(e);
            } else {
                self.cap[i] *= self.decay_k[i];
            }
            let g = if e > self.cap[i] { (self.cap[i] / e).max(0.01) } else { 1.0 };
            self.gain[i] += self.gain_a[i] * (g - self.gain[i]);
            y += self.gain[i] * b[i];
        }
        x + self.mix * (y - x)
    }
}

/// Crossovers of the stereo pair's side bands.
const PAIR_SPLIT_HZ: [f64; 2] = [400.0, 3000.0];
/// Side level per band relative to the mid, set so the Ibanez preset's L/R coherence follows
/// the Ibanez recording's (0.95 at 100-250 Hz, 0.83, 0.59, 0.31, 0.1 at 4-10 kHz).
const PAIR_SIDE: [f64; 3] = [0.03, 0.2, 0.75];
/// Each mic's reflection pattern: length, number of reflections, and decay time constant.
const PAIR_MS: f64 = 400.0;
const PAIR_TAPS: usize = 400;
const PAIR_DECAY_MS: f64 = 150.0;

/// A spaced stereo pair in a room: both mics hear the guitar alike, but each hears its own
/// pattern of reflections. The difference between them (the side) is the mid run through a
/// sparse random-sign reflection pattern ("velvet noise"), weighted per band: long
/// wavelengths reach both mics alike, short ones don't. Left = mid + side, right = mid -
/// side, so the mono sum is the mid alone.
struct Pair {
    split: [Biquad; 2],
    /// Reflection delays (samples) and gains.
    tap_d: [usize; PAIR_TAPS],
    tap_g: [f64; PAIR_TAPS],
    /// History written twice, so a delay never wraps.
    hist: Vec<f64>,
    pos: usize,
}

impl Pair {
    fn new(fs: f64) -> Self {
        let mut split = [Biquad::default(); 2];
        for (b, f) in split.iter_mut().zip(PAIR_SPLIT_HZ) {
            b.low_pass(fs, f, 0.7071);
        }
        let len = (fs * PAIR_MS / 1000.0) as usize;
        let mut rng = Rng(0x7C3E_51A9);
        let (mut tap_d, mut tap_g) = ([0usize; PAIR_TAPS], [0.0f64; PAIR_TAPS]);
        let mut energy = 0.0;
        for k in 0..PAIR_TAPS {
            // one reflection per segment, after the first millisecond, decaying like a small room
            let seg = len as f64 / PAIR_TAPS as f64;
            let d = (fs * 0.001) as usize + ((k as f64 + rng.next()) * seg) as usize;
            let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
            let g = sign * (-(d as f64) / (fs * PAIR_DECAY_MS / 1000.0)).exp();
            tap_d[k] = d;
            tap_g[k] = g;
            energy += g * g;
        }
        for g in tap_g.iter_mut() {
            *g /= energy.sqrt();
        }
        Pair { split, tap_d, tap_g, hist: vec![0.0; 2 * (len + (fs * 0.001) as usize + 2)], pos: 0 }
    }

    #[inline]
    fn process(&mut self, mid: f64) -> f64 {
        let lo = self.split[0].process(mid);
        let rest = mid - lo;
        let md = self.split[1].process(rest);
        let x = PAIR_SIDE[0] * lo + PAIR_SIDE[1] * md + PAIR_SIDE[2] * (rest - md);
        let n = self.hist.len() / 2;
        self.pos = (self.pos + 1) % n;
        self.hist[self.pos] = x;
        self.hist[self.pos + n] = x;
        let now = self.pos + n;
        let mut y = 0.0;
        for (&d, &g) in self.tap_d.iter().zip(self.tap_g.iter()) {
            y += g * self.hist[now - d];
        }
        y
    }
}

pub struct AcousticSim {
    fs: f64,
    fir: BodyFir,
    /// The stereo pair, and its side output for the block.
    pair: Pair,
    side: Vec<f32>,
    shaper: Shaper,
    /// Pickup correction: rumble high-pass, coil-resonance cut, top shelf, band limit.
    pick: [Biquad; 4],
    spark_in: [Biquad; 2],
    spark_out: [Biquad; 2],
    spark_env: f64,
    spark_a: f64,
    res: [Biquad; 3],
    eq: [Biquad; 5],
    last: [f32; 4],
    last_bright: bool,
    s_body: f64,
    s_level: f64,
    s_reso: f64,
    s_air: f64,
    smooth: f64,
}

impl AcousticSim {
    /// Builds the body IR and filters; call off the audio thread. `max_block` sizes the
    /// stereo pair's side output.
    pub fn new(fs: f64, max_block: usize) -> Self {
        let mut pick = [Biquad::default(); 4];
        pick[0].high_pass(fs, 70.0, 0.7);
        pick[1].peak(fs, 2540.0, 4.0, -15.0);
        pick[2].high_shelf(fs, 2920.0, 15.0);
        pick[3].low_pass(fs, 17000.0f64.min(0.45 * fs), 0.7);
        let mut spark_in = [Biquad::default(); 2];
        let mut spark_out = [Biquad::default(); 2];
        for b in spark_in.iter_mut() {
            b.high_pass(fs, 2500.0, 0.7);
        }
        for b in spark_out.iter_mut() {
            b.high_pass(fs, 5000.0, 0.7);
        }
        // air cavity (Helmholtz) and the first two top-plate modes
        let mut res = [Biquad::default(); 3];
        res[0].band_pass(fs, 98.0, 5.0);
        res[1].band_pass(fs, 196.0, 7.0);
        res[2].band_pass(fs, 232.0, 8.0);
        AcousticSim {
            fs,
            fir: BodyFir::new(&body_ir(fs), fs),
            pair: Pair::new(fs),
            side: vec![0.0; max_block.max(1)],
            shaper: Shaper::new(fs),
            pick,
            spark_in,
            spark_out,
            spark_env: 0.0,
            spark_a: 1.0 - (-1.0 / (fs * 0.01)).exp(),
            res,
            eq: [Biquad::default(); 5],
            last: [-1.0; 4],
            last_bright: false,
            s_body: -1.0,
            s_level: 0.0,
            s_reso: 0.0,
            s_air: 0.0,
            smooth: 1.0 - (-1.0 / (fs * 0.02)).exp(),
        }
    }

    fn update(&mut self, p: &AmpState) {
        let fs = self.fs;
        let k = [p.bass, p.middle, p.treble, p.presence];
        if k != self.last || p.bright != self.last_bright {
            self.last = k;
            self.last_bright = p.bright;
            self.eq[0].low_shelf(fs, 120.0, -9.0 + 18.0 * p.bass as f64);
            self.eq[1].peak(fs, 700.0, 0.8, -8.0 + 16.0 * p.middle as f64);
            // (centred 6 dB below the matched recording: from a real guitar the treble was too much past 3)
            self.eq[2].high_shelf(fs, 4000.0, -16.0 + 20.0 * p.treble as f64);
            self.eq[3].high_shelf(fs, 9000.0, -4.0 + 10.0 * p.presence as f64);
            // BRIGHT lifts the strings' bite and jangle, where an acoustic's brightness is heard, not only the air on top
            self.eq[4].high_shelf(fs, 2600.0, if p.bright { 5.0 } else { 0.0 });
        }
    }

    /// The stereo pair's side signal for the last block: left = mid + side, right = mid - side.
    pub fn side(&self, n: usize) -> &[f32] {
        &self.side[..n]
    }

    /// Processes a mono block in place (the pair's mid; the side goes to `side`).
    pub fn process(&mut self, buf: &mut [f32], p: &AmpState) {
        self.update(p);
        let t_body = p.gain as f64;
        let t_level = db(-20.0 + 30.0 * p.master as f64) * MAKEUP;
        let t_reso = 2.0 * (p.depth as f64).powi(2);
        let t_air = 0.5 * p.presence as f64;
        if self.s_body < 0.0 {
            // first block: start at the targets instead of fading in
            (self.s_body, self.s_level, self.s_reso, self.s_air) = (t_body, t_level, t_reso, t_air);
        }
        for (i, s) in buf.iter_mut().enumerate() {
            self.s_body += self.smooth * (t_body - self.s_body);
            self.s_level += self.smooth * (t_level - self.s_level);
            self.s_reso += self.smooth * (t_reso - self.s_reso);
            self.s_air += self.smooth * (t_air - self.s_air);

            let mut x = *s as f64;
            for b in self.pick.iter_mut() {
                x = b.process(x);
            }
            // sparkle: a level-independent 2nd-harmonic generator on the top octaves,
            // for the string zing a magnetic pickup doesn't hear
            let e0 = self.spark_in[0].process(x);
            let e = self.spark_in[1].process(e0);
            self.spark_env += self.spark_a * (e.abs() - self.spark_env);
            let d = e * e / (self.spark_env + 1e-5);
            let d0 = self.spark_out[0].process(d);
            x += self.s_air * self.spark_out[1].process(d0);
            x = self.shaper.process(x, p.decay);

            let (head, tail) = self.fir.process(x as f32);
            let mut y = head as f64 + self.s_body * tail as f64;
            y += self.s_reso * (self.res[0].process(y) + 0.7 * self.res[1].process(y) + 0.4 * self.res[2].process(y));
            for b in self.eq.iter_mut() {
                y = b.process(y);
            }
            *s = (y * self.s_level) as f32;
            self.side[i] = (self.pair.process(y) * self.s_level) as f32;
        }
    }
}
