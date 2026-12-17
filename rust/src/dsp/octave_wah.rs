//! Two pedals at the base rate, in front of the drive: a polyphonic octave (up and down, one and two octaves) and a
//! wah with a manual, a touch and an automatic mode.

use super::filters::OnePole;
use super::pedals::SampleFx;
use crate::spec::{wah_mode, wah_rate_hz, WAH_AUTO, WAH_TOUCH};
use std::f64::consts::PI;

fn db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}
fn coef(fs: f64, seconds: f64) -> f64 {
    1.0 - (-1.0 / (fs * seconds)).exp()
}

// =====================================================================  OCTAVE

/// Bands of the octave's filter bank.
const BANDS: usize = 96;
/// Lowest and highest band centre.
const F_LO: f64 = 60.0;
const F_HI: f64 = 5200.0;
/// Band half-width against the spacing to the next band. Near 1 the bands overlap enough that a note's level doesn't
/// depend on where it falls between two of them.
const OVERLAP: f64 = 0.95;
/// Bands either side a band is weighed against.
const SPAN: usize = 5;
/// How quickly a band's turning is averaged, against the band's own speed.
const SMOOTH: f64 = 0.7;

/// One narrow band of the input as a rotating phasor (two complex one-poles in cascade). Squaring the phasor's angle
/// plays the band an octave up; taking the square root plays it an octave down. Each band holds about one partial, so
/// chords come through as chords.
#[derive(Clone, Copy, Default)]
struct Band {
    /// Pole (re, im) and input gain of each one-pole.
    pr: f64,
    pi: f64,
    g: f64,
    a: (f64, f64),
    b: (f64, f64),
    /// The last half-angle and quarter-angle phasors, which pick the sign of the square roots.
    h: (f64, f64),
    q: (f64, f64),
    /// Turn per sample against the centre's (averaged), the centre's own turn, 1 / half-width, and the averaging.
    d: (f64, f64),
    cw: (f64, f64),
    inv_bw: f64,
    sm: f64,
}

/// Square root of the unit phasor `u`, on the side nearest `prev`, so the angle moves on smoothly.
#[inline]
fn half(u: (f64, f64), prev: (f64, f64)) -> (f64, f64) {
    let re = (0.5 * (1.0 + u.0)).max(0.0).sqrt();
    let im = (0.5 * (1.0 - u.0)).max(0.0).sqrt().copysign(u.1);
    if re * prev.0 + im * prev.1 < 0.0 { (-re, -im) } else { (re, im) }
}

/// OCTAVE: DOWN and UP set how much of the shifted voices is heard, RANGE whether they are one octave away, two, or
/// both, and DRY how much of the untouched guitar is left (0 = the shifted voices alone).
pub struct Octave {
    bands: Vec<Band>,
    hp: OnePole,
    up_lp: OnePole,
    /// Level targets and their smoothed values: down 2, down 1, up 1, up 2, dry.
    to: [f64; 5],
    lv: [f64; 5],
    smooth: f64,
    primed: bool,
}

impl Default for Octave {
    fn default() -> Self {
        Octave { bands: vec![Band::default(); BANDS], hp: OnePole::default(), up_lp: OnePole::default(), to: [0.0; 5], lv: [0.0; 5], smooth: 0.0, primed: false }
    }
}

/// Make-up for what overlapping bands cancel in each voice (down 2, down 1, up 1, up 2), measured by the test below.
const VOICE: [f64; 4] = [0.78, 0.95, 2.75, 2.9];

impl SampleFx for Octave {
    fn init(&mut self, fs: f64) {
        // centres spaced evenly on a scale that is close to linear in the lows and logarithmic above, like the ear
        const KNEE: f64 = 260.0;
        let warp = |f: f64| (1.0 + f / KNEE).ln();
        let hi = F_HI.min(0.2 * fs);
        let (w0, w1) = (warp(F_LO), warp(hi));
        let centre = |i: f64| KNEE * ((w0 + (w1 - w0) * i / (BANDS - 1) as f64).exp() - 1.0);
        for (i, b) in self.bands.iter_mut().enumerate() {
            let f = centre(i as f64);
            let bw = OVERLAP * (centre(i as f64 + 0.5) - centre(i as f64 - 0.5));
            let r = (-2.0 * PI * bw / fs).exp();
            let w = 2.0 * PI * f / fs;
            *b = Band { pr: r * w.cos(), pi: r * w.sin(), g: 1.0 - r, h: (1.0, 0.0), q: (1.0, 0.0), cw: (w.cos(), w.sin()), inv_bw: fs / (2.0 * PI * bw), sm: (SMOOTH * (1.0 - r)).min(1.0), ..Default::default() };
        }
        self.hp.set_low_pass(fs, 45.0);
        self.hp.reset();
        self.up_lp.set_low_pass(fs, 6500.0);
        self.up_lp.reset();
        self.smooth = coef(fs, 0.02);
        self.primed = false;
    }
    fn update(&mut self, p: &[f32]) {
        let level = |v: f32| if v < 0.01 { 0.0 } else { 1.6 * (v as f64).powf(1.6) };
        let (down, up) = (level(p[0]), level(p[1]));
        let (one, two) = match crate::spec::octave_range(p[2]) {
            0 => (1.0, 0.0),
            1 => (0.75, 0.75),
            _ => (0.0, 1.0),
        };
        self.to = [down * two, down * one, up * one, up * two, level(p[3]) / level(0.75)];
        if !self.primed {
            self.primed = true;
            self.lv = self.to;
        }
    }
    fn tick(&mut self, x: f64) -> f64 {
        for (l, t) in self.lv.iter_mut().zip(self.to) {
            *l += self.smooth * (t - *l);
        }
        let v = self.hp.high_pass(x);
        // running sum of the bands' energies, so each can be weighed against its neighbourhood
        let mut e = [0.0f64; BANDS + 1];
        for (i, b) in self.bands.iter_mut().enumerate() {
            b.a = (b.pr * b.a.0 - b.pi * b.a.1 + b.g * v, b.pr * b.a.1 + b.pi * b.a.0);
            let was = b.b;
            b.b = (b.pr * was.0 - b.pi * was.1 + b.g * b.a.0, b.pr * was.1 + b.pi * was.0 + b.g * b.a.1);
            // how far it turned this sample beyond what the band's own centre turns, averaged a little
            let t = (b.b.0 * was.0 + b.b.1 * was.1, b.b.1 * was.0 - b.b.0 * was.1);
            b.d.0 += b.sm * (t.0 * b.cw.0 + t.1 * b.cw.1 - b.d.0);
            b.d.1 += b.sm * (t.1 * b.cw.0 - t.0 * b.cw.1 - b.d.1);
            e[i + 1] = e[i] + b.b.0 * b.b.0 + b.b.1 * b.b.1;
        }
        let mut s = [0.0f64; 4];
        for (i, b) in self.bands.iter_mut().enumerate() {
            let m2 = b.b.0 * b.b.0 + b.b.1 * b.b.1;
            if m2 < 1e-18 {
                continue;
            }
            let m = m2.sqrt();
            let u = (b.b.0 / m, b.b.1 / m);
            b.h = half(u, b.h);
            b.q = half(b.h, b.q);
            // A band on the skirt of a partial hears a mixture of partials, and bending the angle of a mixture makes
            // rubbish going up: there, what counts is the band that sits on the partial. (Going down the mixtures stay
            // low and quiet, and using every band lets the note speak at once.)
            let near = e[(i + SPAN + 1).min(BANDS)] - e[i.saturating_sub(SPAN)];
            let r = m2 / near.max(1e-18);
            let top = m * r;
            // A partial between two bands reaches each with a different phase lag, and doubling the angle doubles the
            // disagreement until they cancel. How fast the band's phasor turns says how far the partial is from the
            // band's centre, so what lag the two one-poles gave it; taking that back, the bands agree.
            let x = (b.d.1 / b.d.0.max(1e-18) * b.inv_bw).clamp(-2.0, 2.0);
            let k = 1.0 / (1.0 + x * x);
            let c = ((1.0 - x * x) * k, 2.0 * x * k);
            let z = (u.0 * c.0 - u.1 * c.1, u.0 * c.1 + u.1 * c.0);
            let c2 = z.0 * z.0 - z.1 * z.1;
            let s2 = 2.0 * z.0 * z.1;
            s[0] += m * b.q.0;
            s[1] += m * b.h.0;
            s[2] += top * c2;
            s[3] += top * (c2 * c2 - s2 * s2);
        }
        let down = self.lv[0] * VOICE[0] * s[0] + self.lv[1] * VOICE[1] * s[1];
        let up = self.up_lp.low_pass(self.lv[2] * VOICE[2] * s[2] + self.lv[3] * VOICE[3] * s[3]);
        self.lv[4] * x + down + up
    }
}

// =====================================================================  WAH

/// Heel and toe of the sweep, and the filter's sharpness at each: an inductor wah is sharper at the heel.
const WAH_LO: f64 = 380.0;
const WAH_HI: f64 = 2100.0;
const WAH_Q: (f64, f64) = (7.0, 4.0);

/// WAH: a resonant peak swept between heel and toe. PEDAL is the treadle (and the middle of the sweep in the other
/// modes), MODE picks who moves it: the knob, the playing (TOUCH) or an oscillator (AUTO) at RATE, and SENS how far.
#[derive(Default)]
pub struct Wah {
    fs: f64,
    pedal: f64,
    mode: usize,
    rate: f64,
    sens: f64,
    env: f64,
    atk: f64,
    rel: f64,
    phase: f64,
    /// Smoothed treadle position.
    pos: f64,
    glide: f64,
    ic1: f64,
    ic2: f64,
    primed: bool,
}

impl SampleFx for Wah {
    fn init(&mut self, fs: f64) {
        *self = Wah { fs, atk: coef(fs, 0.006), rel: coef(fs, 0.16), glide: coef(fs, 0.008), ..Default::default() };
    }
    fn update(&mut self, p: &[f32]) {
        self.pedal = p[0] as f64;
        self.mode = wah_mode(p[1]);
        self.rate = wah_rate_hz(p[2]);
        self.sens = p[3] as f64;
        if !self.primed {
            self.primed = true;
            self.pos = self.pedal;
        }
    }
    fn tick(&mut self, x: f64) -> f64 {
        let a = x.abs();
        self.env += (if a > self.env { self.atk } else { self.rel }) * (a - self.env);
        self.phase += self.rate / self.fs;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let to = if self.mode == WAH_TOUCH {
            // the level in dB over a soft pick opens the filter from the pedal's position upwards
            let over = 20.0 * (self.env + 1e-6).log10() + 46.0;
            self.pedal * 0.5 + (over / 32.0).clamp(0.0, 1.0) * 1.4 * self.sens
        } else if self.mode == WAH_AUTO {
            self.pedal + self.sens * 0.5 * -(2.0 * PI * self.phase).cos()
        } else {
            self.pedal
        };
        self.pos += self.glide * (to.clamp(0.0, 1.0) - self.pos);
        let f = WAH_LO * (WAH_HI / WAH_LO).powf(self.pos);
        let q = WAH_Q.0 + (WAH_Q.1 - WAH_Q.0) * self.pos;
        // trapezoidal state-variable filter: stays stable however fast it is swept
        let g = (PI * f / self.fs).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + g * a1 * v3;
        let v2 = self.ic2 + g * a1 * self.ic1 + g * g * a1 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        // the peak, with some of the lows under it as the real circuit leaves
        db(9.0) * k * v1 + 0.45 * v2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f64 = 48000.0;

    fn run(fx: &mut dyn SampleFx, p: [f32; 4], x: &[f64]) -> Vec<f64> {
        fx.init(FS);
        fx.update(&p);
        x.iter().map(|v| fx.tick(*v)).collect()
    }
    fn sine(f: f64, a: f64, s: f64) -> Vec<f64> {
        (0..(FS * s) as usize).map(|i| a * (2.0 * PI * f * i as f64 / FS).sin()).collect()
    }
    /// Amplitude at `f` over the second half, Hann-windowed.
    fn amp(y: &[f64], f: f64) -> f64 {
        let y = &y[y.len() / 2..];
        let n = y.len() as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in y.iter().enumerate() {
            let w = 1.0 - (2.0 * PI * i as f64 / n).cos();
            let a = 2.0 * PI * f * i as f64 / FS;
            re += v * w * a.cos();
            im += v * w * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / n
    }
    fn rms(y: &[f64]) -> f64 {
        let y = &y[y.len() / 2..];
        (y.iter().map(|v| v * v).sum::<f64>() / y.len() as f64).sqrt()
    }

    /// Each voice lands on its octave, alone, at an even level across the neck.
    #[test]
    fn octaves_are_even_and_clean() {
        for (name, p, ratio) in [("down 1", [0.75f32, 0.0, 0.0, 0.0], 0.5), ("down 2", [0.75, 0.0, 1.0, 0.0], 0.25), ("up 1", [0.0, 0.75, 0.0, 0.0], 2.0), ("up 2", [0.0, 0.75, 1.0, 0.0], 4.0)] {
            let (mut lo, mut hi, mut worst) = (f64::MAX, 0.0f64, 0.0f64);
            for semi in 0..45 {
                let f = 82.41 * 2f64.powf(semi as f64 / 12.0);
                let y = run(&mut Octave::default(), p, &sine(f, 0.2, 1.0));
                let a = amp(&y, f * ratio);
                let rest = ((rms(&y).powi(2) - 0.5 * a * a).max(0.0) * 2.0).sqrt() / a;
                lo = lo.min(a);
                hi = hi.max(a);
                worst = worst.max(rest);
            }
            println!("{name}: level {:+.1}..{:+.1} dB re input, anything else {:.1} dB", 20.0 * (lo / 0.2).log10(), 20.0 * (hi / 0.2).log10(), 20.0 * worst.log10());
            assert!(hi / lo < 1.7, "{name} uneven");
            assert!(worst < 0.1, "{name} not clean");
        }
    }

    /// A power chord comes back as a power chord: the three shifted notes stand well over everything else.
    #[test]
    fn chords_stay_chords() {
        for (name, p, r) in [("down", [0.75f32, 0.0, 0.0, 0.0], 0.5), ("up", [0.0, 0.75, 0.0, 0.0], 2.0)] {
            for chord in [[110.0, 164.81, 220.0], [196.0, 246.94, 293.66]] {
                let mut x = sine(chord[0], 0.1, 1.5);
                for f in &chord[1..] {
                    x.iter_mut().zip(sine(*f, 0.1, 1.5)).for_each(|(a, b)| *a += b);
                }
                let y = run(&mut Octave::default(), p, &x);
                let e: f64 = chord.iter().map(|f| 0.5 * amp(&y, f * r).powi(2)).sum();
                let other = 10.0 * ((rms(&y).powi(2) - e).max(1e-12) / e).log10();
                println!("{name} {chord:?}: other {other:.1} dB");
                assert!(other < -8.0);
            }
        }
    }

    /// How long a picked note takes to come through.
    #[test]
    fn speaks_quickly() {
        for f in [82.41, 196.0, 659.26] {
            let mut x = vec![0.0; 2400];
            x.extend(sine(f, 0.2, 0.5));
            let y = run(&mut Octave::default(), [0.75, 0.0, 0.0, 0.0], &x);
            let top = y[y.len() / 2..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let on = y.iter().position(|v| v.abs() > 0.5 * top).unwrap() as f64 - 2400.0;
            println!("{f} Hz: half level after {:.1} ms", on / FS * 1000.0);
            assert!(on / FS < 0.04);
        }
    }

    #[test]
    fn dry_alone_is_untouched_and_silence_is_silent() {
        let x = sine(220.0, 0.2, 0.3);
        let y = run(&mut Octave::default(), [0.0, 0.0, 0.0, 0.75], &x);
        assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-9));
        assert!(run(&mut Octave::default(), [1.0; 4], &vec![0.0; 9600]).iter().all(|v| v.abs() < 1e-9));
        assert!(run(&mut Wah::default(), [0.5, 1.0, 0.5, 1.0], &vec![0.0; 9600]).iter().all(|v| v.abs() < 1e-9));
    }

    fn peak_hz(p: [f32; 4], level: f64) -> f64 {
        let (mut best, mut at) = (0.0, 0.0);
        for i in 0..60 {
            let f = 250.0 * 12f64.powf(i as f64 / 59.0);
            let a = rms(&run(&mut Wah::default(), p, &sine(f, level, 0.6)));
            if a > best {
                (best, at) = (a, f);
            }
        }
        at
    }

    #[test]
    fn wah_sweeps_heel_to_toe_and_opens_with_touch() {
        let (heel, toe) = (peak_hz([0.0, 0.0, 0.5, 0.5], 0.1), peak_hz([1.0, 0.0, 0.5, 0.5], 0.1));
        let (soft, hard) = (peak_hz([0.1, 0.5, 0.5, 0.7], 0.01), peak_hz([0.1, 0.5, 0.5, 0.7], 0.3));
        println!("pedal: heel {heel:.0} Hz, toe {toe:.0} Hz; touch: soft {soft:.0} Hz, hard {hard:.0} Hz");
        assert!(heel < 450.0 && toe > 1800.0 && hard > 1.8 * soft);
    }

    /// AUTO sweeps at the rate the knob shows, and stays bounded at full speed.
    #[test]
    fn auto_wah_keeps_time() {
        let v = 0.5f32;
        let hz = wah_rate_hz(v);
        let mut rng = 1u32;
        let x: Vec<f64> = (0..(FS * 8.0) as usize).map(|_| { rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5; 0.1 * (rng as f64 / u32::MAX as f64 - 0.5) }).collect();
        let y = run(&mut Wah::default(), [0.5, 1.0, v, 1.0], &x);
        // brightness over time: count its rises through the middle
        let w = 960;
        let b: Vec<f64> = y.chunks(w).map(|c| c.windows(2).filter(|p| p[0] < 0.0 && p[1] >= 0.0).count() as f64).collect();
        let s: Vec<f64> = b.windows(5).map(|c| c.iter().sum::<f64>() / 5.0).collect();
        let (lo, hi) = s.iter().fold((f64::MAX, 0.0f64), |(l, h), v| (l.min(*v), h.max(*v)));
        let (mut up, mut n) = (false, 0);
        for v in &s {
            if !up && *v > lo + 0.65 * (hi - lo) { up = true; n += 1; }
            if up && *v < lo + 0.35 * (hi - lo) { up = false; }
        }
        println!("rate {hz:.2} Hz: {n} sweeps in 8 s");
        assert!((n as f64 / 8.0 - hz).abs() < 0.25);
        assert!(run(&mut Wah::default(), [0.5, 1.0, 1.0, 1.0], &x).iter().all(|v| v.abs() < 2.0));
    }
}
