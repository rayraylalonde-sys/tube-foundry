//! The circuit-level power amp: phase inverter, a push-pull pair, output transformer and
//! speaker load, wrapped in a global negative-feedback loop that holds the PRESENCE and DEPTH
//! controls. Its part values come from a `Voicing`: `LEAD_II` (a cold-biased pair of beam
//! tetrodes under heavy feedback, for the LEAD II channel) or `EL34` (the KESTREL K-800's).
//!
//! Power valves are current sources, so without feedback the voltage on the speaker follows
//! its impedance: a bump at the cabinet resonance and a rise towards the treble. Feedback
//! flattens that. PRESENCE and DEPTH work by taking feedback away above and below the mids,
//! which lets the speaker's own shape come back there. Once the valves clip there is no loop
//! gain left, so the feedback (and with it both controls) lets go: the amp gets looser and
//! brighter exactly when it is pushed. A plain EQ in front of a clipper cannot do that.
//!
//! The loop has no delay in it. Per sample the forward path is a rising function of the
//! error voltage at the phase inverter, and every filter's output is its input times a
//! constant plus a term from its state, so the loop closes by solving one scalar equation.
//!
//! Levels: input and output are normalised so that 1.0 is the clipping point, as for the
//! other channels' power stage. Inside, grid voltages are in volts.

use super::filters::OnePole;
use std::f64::consts::PI;

/// Everything that makes one power amp differ from another.
#[derive(Clone, Copy)]
pub struct Voicing {
    /// Phase inverter: volts of drive per unit of error, and the most it can swing per side.
    pub pi_gain: f64,
    pub pi_swing: f64,
    /// One side of the phase inverter has a little less gain than the other, as in a real
    /// long-tailed pair; the mismatch is what leaves some even harmonics after the push-pull.
    pub pi_balance: f64,
    /// Power valve bias and cutoff (volts below the cathode); the gap between them sets the idle
    /// current, so how much crossover region there is.
    pub bias: f64,
    pub cutoff: f64,
    /// Exponent of the plate current against grid drive above cutoff.
    pub law: f64,
    /// Sharpness of the knee where the valves run out of plate voltage (higher = squarer).
    pub knee: f64,
    /// Speaker load: mid-band volts per unit of valve current, the height of the resonance bump
    /// and of the inductive rise above it.
    pub load: f64,
    pub spk_res_hz: f64,
    pub spk_res_q: f64,
    pub spk_res: f64,
    pub spk_rise_hz: f64,
    pub spk_rise: f64,
    /// Fraction of the output fed back to the phase inverter.
    pub feedback: f64,
    /// The most of that feedback PRESENCE and DEPTH can take away, and where they act.
    pub tone_range: f64,
    pub presence_hz: f64,
    pub depth_hz: f64,
    /// Supply droop at full continuous current.
    pub sag: f64,
    /// Output transformer bandwidth (Hz).
    pub ot_hz: f64,
    /// Output level, so each voicing matches the other channels' loudness at the same peak.
    pub out_trim: f64,
    /// Input level into the phase inverter: with less feedback the stage has more gain, and this
    /// keeps the MASTER knob's range where it is.
    pub drive: f64,
}

/// LEAD II: two 6L6-style beam tetrodes biased cold (8 V between bias and cutoff, about 5% of
/// peak current at idle, so there is a crossover region), a square knee, heavy feedback.
pub const LEAD_II: Voicing = Voicing {
    pi_gain: 190.0,
    pi_swing: 70.0,
    pi_balance: 0.95,
    bias: 52.0,
    cutoff: 60.0,
    law: 1.5,
    knee: 4.0,
    load: 1.15,
    spk_res_hz: 100.0,
    spk_res_q: 1.5,
    spk_res: 1.5,
    spk_rise_hz: 4000.0,
    spk_rise: 2.0,
    feedback: 0.75,
    tone_range: 0.8,
    presence_hz: 1200.0,
    depth_hz: 250.0,
    sag: 0.10,
    ot_hz: 18000.0,
    out_trim: 0.78,
    drive: 1.0,
};

/// EL34s as in a British 100 W master-volume head. Against `LEAD_II`:
/// - true pentodes with a short grid base: biased around -37 V and cut off near -46 V, so the
///   same phase-inverter swing drives them much further, into grid current and blocking, and they
///   idle warmer (about 10% of peak current), with less crossover;
/// - a softer plate knee: they compress gradually as they near saturation instead of flattening
///   all at once, so the breakup comes in earlier and more smoothly;
/// - much less feedback (a few dB, taken from the 4 ohm tap through 100k into a 4.7k tail): a low
///   damping factor, so the 4x12's low resonance and its upper-mid rise come through on the
///   speaker (+3.7 dB at 90 Hz and +5.2 dB at 3 kHz over 500 Hz, against +1.0 and +3.5 for
///   LEAD II). That is most of the thump and the mid-forward bark. With so little feedback the
///   stage has more gain, so `drive` brings its breakup back to about 3 dB before LEAD II's;
/// - an output transformer that rolls off from 8 kHz, a stiff solid-state supply (less sag), and the
///   presence network acting higher up.
pub const EL34: Voicing = Voicing {
    pi_gain: 190.0,
    pi_swing: 70.0,
    pi_balance: 0.95,
    bias: 37.0,
    cutoff: 46.0,
    law: 1.4,
    knee: 2.6,
    load: 1.15,
    spk_res_hz: 90.0,
    spk_res_q: 1.4,
    spk_res: 2.6,
    spk_rise_hz: 3000.0,
    spk_rise: 3.0,
    feedback: 0.12,
    tone_range: 0.85,
    presence_hz: 1600.0,
    depth_hz: 250.0,
    sag: 0.08,
    ot_hz: 8000.0,
    out_trim: 0.93,
    drive: 0.2,
};

/// Range and size of the valve table: drive at one grid, in volts either side of zero.
const TAB_U: f64 = 160.0;
const TAB_N: usize = 4096;
const TAB_STEP: f64 = 2.0 * TAB_U / TAB_N as f64;
/// Bound on the forward path's output, for bracketing the solve.
const OUT_MAX: f64 = 1.05;

/// (softplus, its slope): a smooth max(a, 0) with a knee `w` wide.
#[inline]
fn softplus(a: f64, w: f64) -> (f64, f64) {
    let t = a / w;
    if t > 30.0 {
        (a, 1.0)
    } else if t < -30.0 {
        (0.0, 0.0)
    } else {
        let e = t.exp();
        (w * e.ln_1p(), e / (1.0 + e))
    }
}

/// (soft clip to +-1, its slope), gentle knee: the phase inverter.
#[inline]
fn clip_soft(x: f64) -> (f64, f64) {
    let r = 1.0 / (1.0 + x * x).sqrt();
    (x * r, r * r * r)
}

/// (soft clip to +-1, its slope), knee sharpness `n`: the valves running out of plate voltage.
#[inline]
fn clip_knee(x: f64, n: f64) -> (f64, f64) {
    if n == 4.0 {
        let x2 = x * x;
        let iq = 1.0 / (1.0 + x2 * x2);
        let r = iq.sqrt().sqrt();
        return (x * r, r * iq);
    }
    let iq = 1.0 / (1.0 + x.abs().powf(n));
    let r = iq.powf(1.0 / n);
    (x * r, r * iq)
}

/// Trapezoidal one-pole low-pass whose output is available as `gain * input + state term`
/// before the input is known.
#[derive(Default, Clone, Copy)]
struct Pole {
    /// g / (1 + g) and 1 / (1 + g) for the prewarped g.
    a: f64,
    b: f64,
    s: f64,
}

impl Pole {
    fn set(&mut self, fs: f64, hz: f64) {
        let g = (PI * hz / fs).tan();
        self.a = g / (1.0 + g);
        self.b = 1.0 / (1.0 + g);
    }
    /// The low-pass output will be `.0 * x + .1`.
    #[inline]
    fn peek(&self) -> (f64, f64) {
        (self.a, self.s * self.b)
    }
    #[inline]
    fn push(&mut self, x: f64) {
        let v = (x - self.s) * self.a;
        self.s += 2.0 * v;
    }
}

/// Trapezoidal state-variable band-pass (unity gain at the centre), same idea.
#[derive(Default, Clone, Copy)]
struct Band {
    k: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    ic1: f64,
    ic2: f64,
}

impl Band {
    fn set(&mut self, fs: f64, hz: f64, q: f64) {
        let g = (PI * hz / fs).tan();
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    #[inline]
    fn peek(&self) -> (f64, f64) {
        (self.k * self.a2, self.k * (self.a1 * self.ic1 - self.a2 * self.ic2))
    }
    #[inline]
    fn push(&mut self, x: f64) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
    }
}

/// One power valve against the drive `u` arriving at its grid: [plate current as a fraction of
/// its peak, volts by which the grid was driven past the point where it conducts].
fn valve(u: f64, v: &Voicing) -> [f64; 2] {
    // the grid cannot go above the cathode: past that it conducts and clamps
    let (over, _) = softplus(u - v.bias, 1.5);
    // a power law above cutoff
    let (s, _) = softplus(u - over - v.bias + v.cutoff, 2.0);
    [(s / v.cutoff).powf(v.law), over]
}

/// Everything the forward path produces for one error voltage.
struct Fwd {
    /// Speaker voltage and its slope against the error voltage.
    y: f64,
    dy: f64,
    /// How far each grid was driven past the point where it conducts (volts).
    over: [f64; 2],
    /// Valve currents.
    i: [f64; 2],
}

pub struct PowerAmp {
    fs: f64,
    v: Voicing,
    spk_res: Band,
    spk_rise: Pole,
    pres: Pole,
    dep: Pole,
    kp: f64,
    kd: f64,
    /// Charge on the two coupling caps into the power valve grids: grid current pushes the
    /// bias colder after the valves have been driven hard, and it leaks back over a few ms.
    vc: [f64; 2],
    cap_charge: f64,
    cap_leak: f64,
    /// Supply droop, the same seen more slowly by the preamp's rail, and its smoothing.
    droop: f64,
    droop_slow: f64,
    droop_k: f64,
    droop_slow_k: f64,
    /// Output transformer core flux and the share of the output it takes when pushed further.
    flux: f64,
    flux_leak: f64,
    flux_sat: f64,
    loss: f64,
    ot: OnePole,
    /// Current the pair draws at rest.
    idle: f64,
    /// `valve` tabulated over -TAB_U..TAB_U, so the solve needs no exponentials.
    tab: Vec<[f64; 2]>,
    /// The last two solutions.
    e: f64,
    e1: f64,
}

impl PowerAmp {
    /// The LEAD II power amp; `fs` is the rate `process` is called at (the oversampled rate).
    pub fn new(fs: f64) -> Self {
        Self::with_voicing(fs, LEAD_II)
    }

    pub fn with_voicing(fs: f64, v: Voicing) -> Self {
        let t = 1.0 / fs;
        let (mut spk_res, mut spk_rise, mut pres, mut dep) = (Band::default(), Pole::default(), Pole::default(), Pole::default());
        spk_res.set(fs, v.spk_res_hz, v.spk_res_q);
        spk_rise.set(fs, v.spk_rise_hz);
        pres.set(fs, v.presence_hz);
        dep.set(fs, v.depth_hz);
        let mut ot = OnePole::default();
        ot.set_low_pass(fs, v.ot_hz);
        PowerAmp {
            fs,
            v,
            spk_res,
            spk_rise,
            pres,
            dep,
            kp: 0.0,
            kd: 0.0,
            vc: [0.0; 2],
            // 22 nF fed from ~91k charges in 2 ms and leaks through the 220k grid resistor in 4.8 ms
            cap_charge: t / 0.002,
            cap_leak: t / 0.0048,
            droop: 0.0,
            droop_slow: 0.0,
            droop_k: 1.0 - (-t / 0.025).exp(),
            droop_slow_k: 1.0 - (-t / 0.15).exp(),
            flux: 0.0,
            flux_leak: t * 2.0 * PI * 8.0,
            // the core starts to saturate around a full-level 45 Hz sine
            flux_sat: 1.0 / (2.0 * PI * 45.0),
            loss: 0.0,
            ot,
            idle: 2.0 * valve(0.0, &v)[0],
            tab: (0..=TAB_N).map(|i| valve(-TAB_U + i as f64 * TAB_STEP, &v)).collect(),
            e: 0.0,
            e1: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.spk_res.ic1 = 0.0;
        self.spk_res.ic2 = 0.0;
        self.spk_rise.s = 0.0;
        self.pres.s = 0.0;
        self.dep.s = 0.0;
        self.vc = [0.0; 2];
        self.droop = 0.0;
        self.droop_slow = 0.0;
        self.flux = 0.0;
        self.loss = 0.0;
        self.ot.reset();
        self.e = 0.0;
        self.e1 = 0.0;
    }

    /// (valve current, grid overdrive, and their slopes) for drive `u` at a grid. Below the
    /// table the valve is cut off; above it the grid is clamped, which the last segment's
    /// slopes continue.
    #[inline]
    fn lookup(&self, u: f64) -> (f64, f64, f64, f64) {
        let p = (u + TAB_U) * (1.0 / TAB_STEP);
        if p <= 0.0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let i = (p as usize).min(TAB_N - 1);
        let f = p - i as f64;
        let (a, b) = (self.tab[i], self.tab[i + 1]);
        let (di, dover) = (b[0] - a[0], b[1] - a[1]);
        (a[0] + f * di, a[1] + f * dover, di * (1.0 / TAB_STEP), dover * (1.0 / TAB_STEP))
    }

    /// PRESENCE and DEPTH, 0..1.
    pub fn set(&mut self, presence: f64, depth: f64) {
        self.kp = self.v.tone_range * presence.clamp(0.0, 1.0);
        self.kd = self.v.tone_range * depth.clamp(0.0, 1.0);
    }

    /// What the supply droop leaves of the preamp's rail (1.0 at rest).
    #[inline]
    pub fn rail(&self) -> f64 {
        1.0 - 0.5 * self.droop_slow
    }

    /// Phase inverter -> grids -> valves -> speaker load -> supply limit, for error voltage `e`.
    /// `z0` and `sz` are the speaker load's gain and state term for this sample; `headroom` is
    /// what the sagging supply leaves, `screen` what that leaves of the valves' current.
    #[inline]
    fn forward(&self, e: f64, z0: f64, sz: f64, headroom: f64, inv_headroom: f64, screen: f64) -> Fwd {
        let v = &self.v;
        let (d, dd) = clip_soft(e * (v.pi_gain / v.pi_swing));
        let (d, dd) = (d * v.pi_swing, dd * v.pi_gain);
        let mut f = Fwd { y: 0.0, dy: 0.0, over: [0.0; 2], i: [0.0; 2] };
        let mut di = 0.0;
        for (k, sign) in [(0, 1.0), (1, -v.pi_balance)] {
            // drive at the grid, less what has collected on its coupling cap
            let u = sign * d - self.vc[k];
            let (i, over, di_du, _) = self.lookup(u);
            f.over[k] = over;
            f.i[k] = screen * i;
            di += sign.abs() * screen * di_du * dd;
        }
        let v = z0 * (f.i[0] - f.i[1]) + sz;
        let (c, dc) = clip_knee(v * inv_headroom, self.v.knee);
        // a core near saturation only resists being pushed further the same way
        let keep = if c * self.flux > 0.0 { 1.0 - self.loss } else { 1.0 };
        f.y = headroom * c * keep;
        f.dy = dc * z0 * di * keep;
        f
    }

    /// One oversampled sample.
    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        // the filters around the loop, each as gain * input + state term
        let (gb, sb) = self.spk_res.peek();
        let (gh, sh) = self.spk_rise.peek();
        let vo = &self.v;
        let z0 = vo.load * (1.0 + vo.spk_res * gb + vo.spk_rise * (1.0 - gh));
        let sz = vo.load * (vo.spk_res * sb - vo.spk_rise * sh);
        let (gp, sp) = self.pres.peek();
        let (gd, sd) = self.dep.peek();
        let g0 = vo.feedback * (1.0 - self.kp * (1.0 - gp) - self.kd * gd);
        let sg = vo.feedback * (self.kp * sp - self.kd * sd);

        // error = input - feedback: e + g0 * y(e) = x - sg. The left side rises with e, so
        // Newton is kept inside a bracket and falls back to bisection.
        // screens sag with the supply, and the valves pass less current for the same grid voltage
        let headroom = 1.0 - self.droop;
        let inv_headroom = 1.0 / headroom;
        let screen = headroom * headroom.sqrt();
        let target = x * self.v.drive - sg;
        let (mut lo, mut hi) = (target - g0 * OUT_MAX, target + g0 * OUT_MAX);
        // start from where the last two solutions were heading
        let mut e = (2.0 * self.e - self.e1).clamp(lo, hi);
        self.e1 = self.e;
        let mut f = self.forward(e, z0, sz, headroom, inv_headroom, screen);
        for _ in 0..40 {
            let r = e + g0 * f.y - target;
            if r.abs() < 1e-6 {
                break;
            }
            if r > 0.0 {
                hi = e;
            } else {
                lo = e;
            }
            let en = e - r / (1.0 + g0 * f.dy);
            e = if en > lo && en < hi { en } else { 0.5 * (lo + hi) };
            f = self.forward(e, z0, sz, headroom, inv_headroom, screen);
        }
        self.e = e;
        let y = f.y;

        // advance the state
        let id = f.i[0] - f.i[1];
        self.spk_res.push(id);
        self.spk_rise.push(id);
        self.pres.push(y);
        self.dep.push(y);
        for k in 0..2 {
            self.vc[k] += self.cap_charge * f.over[k] - self.cap_leak * self.vc[k];
        }
        // the supply sags with the current drawn beyond idle
        let draw = self.v.sag * (f.i[0] + f.i[1] - self.idle).max(0.0);
        self.droop += self.droop_k * (draw - self.droop);
        self.droop_slow += self.droop_slow_k * (self.droop - self.droop_slow);
        // the transformer core integrates the output; near saturation it takes some of it back
        self.flux += y / self.fs - self.flux_leak * self.flux;
        let fl = (self.flux / self.flux_sat).abs();
        self.loss = (0.2 * fl * fl * fl).min(0.6);

        self.ot.low_pass(y) * self.v.out_trim
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 192000.0;

    /// Peak output for a sine of amplitude `a` at `hz`, after settling.
    fn gain(pa: &mut PowerAmp, hz: f64, a: f64) -> f64 {
        pa.reset();
        let n = FS as usize / 2;
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for i in 0..n {
            let y = pa.process(a * (2.0 * PI * hz * i as f64 / FS).sin());
            assert!(y.is_finite());
            if i > n / 2 {
                lo = lo.min(y);
                hi = hi.max(y);
            }
        }
        (hi - lo) / (2.0 * a * pa.v.out_trim)
    }

    /// Small-signal response (dB re 500 Hz) at a few frequencies, and the input level (dB re 1.0)
    /// at which the output has compressed by 1 dB, for one voicing.
    fn profile(v: Voicing) -> ([f64; 5], f64, f64) {
        let mut pa = PowerAmp::with_voicing(FS, v);
        pa.set(0.5, 0.0);
        let r500 = gain(&mut pa, 500.0, 0.01);
        let fr = [90.0, 1500.0, 3000.0, 6000.0, 12000.0].map(|f| 20.0 * (gain(&mut pa, f, 0.01) / r500).log10());
        // 1 dB compression point at 500 Hz, stepping the input up in 0.5 dB steps
        let mut c1 = 0.0;
        for i in 0..80 {
            let db = -30.0 + 0.5 * i as f64;
            let a = 10f64.powf(db / 20.0);
            if 20.0 * (gain(&mut pa, 500.0, a) / r500).log10() < -1.0 {
                c1 = db;
                break;
            }
        }
        // odd-harmonic content when pushed 6 dB past that point (3rd relative to fundamental)
        pa.reset();
        let a = 10f64.powf((c1 + 6.0) / 20.0);
        let (f, n) = (220.0, FS as usize);
        let (mut c, mut s, mut c3, mut s3) = (0.0, 0.0, 0.0, 0.0);
        for i in 0..n {
            let t = i as f64 / FS;
            let y = pa.process(a * (2.0 * PI * f * t).sin());
            if i > n / 2 {
                c += y * (2.0 * PI * f * t).cos();
                s += y * (2.0 * PI * f * t).sin();
                c3 += y * (2.0 * PI * 3.0 * f * t).cos();
                s3 += y * (2.0 * PI * 3.0 * f * t).sin();
            }
        }
        let h3 = 20.0 * ((c3 * c3 + s3 * s3).sqrt() / (c * c + s * s).sqrt()).log10();
        (fr, c1, h3)
    }

    #[test]
    fn el34_voicing_against_lead_ii() {
        let (fl, cl, hl) = profile(LEAD_II);
        let (fe, ce, he) = profile(EL34);
        for (name, f, c, h) in [("LEAD II", fl, cl, hl), ("EL34", fe, ce, he)] {
            println!(
                "{name:8} 90 Hz {:+.1}  1.5k {:+.1}  3k {:+.1}  6k {:+.1}  12k {:+.1} dB | 1 dB compression at {c:+.1} dB in | 3rd harmonic 6 dB past it {h:.1} dB",
                f[0], f[1], f[2], f[3], f[4]
            );
        }
        // lower damping: more of the cab's low resonance and upper-mid rise on the speaker
        assert!(fe[0] > fl[0] + 1.0 && fe[2] > fl[2] + 1.0);
        // the transformer rolls off sooner
        assert!(fe[4] - fe[3] < fl[4] - fl[3]);
        // it breaks up earlier
        assert!(ce < cl - 1.0);
        // and with its softer knee, more gradually: fewer high-order harmonics once pushed
        assert!(he < hl + 3.0);
    }

    #[test]
    fn el34_presence_works_and_overdrive_is_bounded() {
        let mut pa = PowerAmp::with_voicing(FS, EL34);
        pa.set(0.0, 0.0);
        let flat = gain(&mut pa, 5000.0, 0.01);
        pa.set(1.0, 0.0);
        let pres = gain(&mut pa, 5000.0, 0.01);
        println!("EL34 presence 0 -> 1 at 5 kHz: {:+.1} dB", 20.0 * (pres / flat).log10());
        assert!(pres > 1.2 * flat);
        let mut peak: f64 = 0.0;
        for i in 0..FS as usize {
            let y = pa.process(20.0 * (2.0 * PI * 82.0 * i as f64 / FS).sin());
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        let mut tail: f64 = 0.0;
        for i in 0..FS as usize {
            let y = pa.process(0.0);
            if i > FS as usize / 2 {
                tail = tail.max(y.abs());
            }
        }
        println!("EL34 overdriven peak {peak:.2}, tail {tail:e}");
        assert!(peak < OUT_MAX && tail < 1e-4);
    }

    #[test]
    fn mid_band_gain_is_near_unity() {
        let mut pa = PowerAmp::new(FS);
        pa.set(0.5, 0.4);
        let g = gain(&mut pa, 500.0, 0.01);
        println!("gain at 500 Hz: {g:.2}");
        assert!((0.6..1.6).contains(&g));
    }

    #[test]
    fn presence_and_depth_act_through_the_loop() {
        let mut pa = PowerAmp::new(FS);
        let mut row = |p: f64, d: f64| {
            pa.set(p, d);
            let r = [gain(&mut pa, 100.0, 0.01), gain(&mut pa, 500.0, 0.01), gain(&mut pa, 5000.0, 0.01)];
            println!("presence {p} depth {d}: 100 Hz {:+.1} dB, 500 Hz {:+.1} dB, 5 kHz {:+.1} dB", 20.0 * r[0].log10(), 20.0 * r[1].log10(), 20.0 * r[2].log10());
            r
        };
        let (flat, pres, dep) = (row(0.0, 0.0), row(1.0, 0.0), row(0.0, 1.0));
        assert!(pres[2] > 2.0 * flat[2] && (pres[0] / flat[0] - 1.0).abs() < 0.2);
        assert!(dep[0] > 2.0 * flat[0] && (dep[2] / flat[2] - 1.0).abs() < 0.2);
    }

    #[test]
    fn controls_let_go_when_the_valves_clip() {
        // driven far into clipping, the output is set by the supply, not by the feedback network
        let mut pa = PowerAmp::new(FS);
        pa.set(0.0, 0.0);
        let a = gain(&mut pa, 5000.0, 8.0);
        pa.set(1.0, 0.0);
        let b = gain(&mut pa, 5000.0, 8.0);
        println!("clipped 5 kHz output, presence 0 vs 1: {:.3} vs {:.3}", a * 8.0, b * 8.0);
        assert!((b / a - 1.0).abs() < 0.25);
    }

    #[test]
    fn overdrive_is_bounded_and_recovers() {
        let mut pa = PowerAmp::new(FS);
        pa.set(0.5, 0.4);
        let mut peak: f64 = 0.0;
        for i in 0..FS as usize {
            let y = pa.process(20.0 * (2.0 * PI * 82.0 * i as f64 / FS).sin());
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        println!("overdriven peak {peak:.2}, cap bias shift {:.1} V, droop {:.3}", pa.vc[0], pa.droop);
        assert!(peak < OUT_MAX);
        let mut tail: f64 = 0.0;
        for i in 0..FS as usize {
            let y = pa.process(0.0);
            if i > FS as usize / 2 {
                tail = tail.max(y.abs());
            }
        }
        println!("tail {tail:e}");
        assert!(tail < 1e-4);
    }
}
