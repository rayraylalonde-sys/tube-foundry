//! Cabinet simulation: a zero-latency partitioned convolver that runs several IRs at once into a
//! stereo pair, the built-in cabs, and IR utilities (normalizing, resampling).
//!
//! The convolver splits each IR into blocks of `B` taps. The first block runs directly, sample by
//! sample, so there is no latency; the rest runs in the frequency domain once per block, sharing one
//! FFT of the (mono) input across every IR. A new IR set takes over the running input history and fades in.
//!
//! The built-in cabs are designed in the frequency domain: the original voicing curve, the mic's EQ at
//! that position, distance and angle, and dozens of narrow cone-breakup peaks and dips whose depth and
//! frequency shift with the mic position. Each response is made minimum-phase, then gets filtered cabinet
//! reflections, the other speakers' bleed and a short diffuse tail. One or two mics (`CabSetup`) stand at the
//! speakers chosen for them, the further one hearing the cab later, and are blended; the same pair moved on by one
//! speaker is the right channel.

use super::filters::Biquad;
use std::f64::consts::PI;

/// Longest IR kept, in samples (user IRs are truncated here).
pub const MAX_LENGTH: usize = 16384;
/// Taps run directly per sample; also the FFT partition size (FFT size is 2·B).
const B: usize = 64;
const BINS: usize = B + 1;
const LANES: usize = 8;
/// Length of the built-in cab IRs, in seconds.
const BUILTIN_SECONDS: f64 = 0.045;

/// Mic types (`spec::MICS`).
const M57: u8 = 0;
const M421: u8 = 1;
const M609: u8 = 2;
const RIBBON: u8 = 3;
const CONDENSER: u8 = 4;

/// One mic on the cab.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mic {
    pub kind: u8,
    /// 0 = the dust cap's centre .. 1 = the cone's edge.
    pub pos: f32,
    /// From the grille.
    pub cm: f32,
    /// Off axis, degrees.
    pub angle: f32,
}

/// Everything a cab's IRs are built from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CabSetup {
    /// 0..2 and 4 built-in, 3 = user IR.
    pub model: u8,
    /// Which of the cab's speakers each mic is on.
    pub speaker: [u8; 2],
    pub mic: [Mic; 2],
    /// Whether the second mic is up, its share of the blend, and its polarity.
    pub two: bool,
    pub blend: f32,
    pub flip: bool,
}

impl Default for CabSetup {
    /// The original's pair, a dynamic near the cap's edge with 30% of a ribbon halfway out, each now on its own speaker:
    /// the ribbon on the left, the dynamic on the right.
    fn default() -> Self {
        let m = |kind, pos| Mic { kind, pos, cm: 5.5, angle: 0.0 };
        CabSetup { model: 0, speaker: [1, 0], mic: [m(RIBBON, 0.5), m(M57, 0.3)], two: true, blend: 0.7, flip: false }
    }
}

impl CabSetup {
    /// With everything that makes no difference set to its default, so it doesn't cause a rebuild.
    pub fn settled(mut self) -> Self {
        if self.model == 3 {
            return CabSetup { model: 3, ..Default::default() };
        }
        self.speaker = self.speaker.map(|s| s % speakers(self.model as usize) as u8);
        if !self.two || self.blend <= 0.0 {
            (self.two, self.blend, self.flip, self.mic[1], self.speaker[1]) = (false, 0.0, false, Self::default().mic[1], 0);
        }
        self
    }
}

/// How many speakers a cab model has.
pub fn speakers(model: usize) -> usize {
    match model {
        1 => 2,
        2 => 1,
        _ => 4,
    }
}

// ------------------------------------------------------------------ FFT

/// In-place radix-2 complex FFT.
pub struct Fft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
    rev: Vec<usize>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 2);
        let bits = n.trailing_zeros();
        let rev = (0..n).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        let cos = (0..n / 2).map(|k| (2.0 * PI * k as f64 / n as f64).cos()).collect();
        let sin = (0..n / 2).map(|k| (2.0 * PI * k as f64 / n as f64).sin()).collect();
        Fft { n, cos, sin, rev }
    }

    /// Forward transform uses e^-iwt; the inverse is unscaled (divide by n yourself).
    pub fn run(&self, re: &mut [f64], im: &mut [f64], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (c, s) = (self.cos[k * step], sign * self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * c - im[b] * s;
                    let ti = re[b] * s + im[b] * c;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }
}

// ------------------------------------------------------------------ convolver

/// A set of IRs ready to swap into the convolver: everything is allocated off the audio thread.
pub struct PreparedIr {
    n_ir: usize,
    /// FFT partitions after the direct head (0 for IRs no longer than `B`).
    parts: usize,
    /// First `B` taps of each IR.
    head: Vec<f32>,
    /// Spectra of each IR's later partitions: `[ir][part][bin]`.
    h_re: Vec<f32>,
    h_im: Vec<f32>,
    /// Gain of each IR into L and R.
    gain: Vec<[f32; 2]>,
    /// True for the built-in cabs (the mics are part of the IRs); false for one IR on both sides.
    positional: bool,
    // running state
    fft: Fft,
    hist: Vec<f32>,
    hp: usize,
    kernel: [Vec<f32>; 2],
    x_re: Vec<f32>,
    x_im: Vec<f32>,
    x_pos: usize,
    frame: Vec<f64>,
    tail: [Vec<f32>; 2],
    pos: usize,
    f_re: Vec<f64>,
    f_im: Vec<f64>,
    acc: [(Vec<f64>, Vec<f64>); 2],
    t_re: Vec<f64>,
    t_im: Vec<f64>,
}

impl PreparedIr {
    /// One IR, the same on both sides.
    pub fn single(ir: &[f32]) -> Self {
        Self::build(&[ir.to_vec()], vec![[1.0, 1.0]], false)
    }

    /// A built-in cab: its left and right IRs.
    fn stereo(l: Vec<f32>, r: Vec<f32>) -> Self {
        Self::build(&[l, r], vec![[1.0, 0.0], [0.0, 1.0]], true)
    }

    fn build(irs: &[Vec<f32>], gains: Vec<[f32; 2]>, positional: bool) -> Self {
        let n_ir = irs.len();
        let len = irs.iter().map(|v| v.len()).max().unwrap_or(1).clamp(1, MAX_LENGTH);
        let parts = len.div_ceil(B) - 1;
        let fft = Fft::new(2 * B);
        let mut head = vec![0.0f32; n_ir * B];
        let (mut h_re, mut h_im) = (vec![0.0f32; n_ir * parts * BINS], vec![0.0f32; n_ir * parts * BINS]);
        let (mut re, mut im) = (vec![0.0f64; 2 * B], vec![0.0f64; 2 * B]);
        let fade = (len / 8).clamp(1, 256);
        for (i, ir) in irs.iter().enumerate() {
            // fade the truncated end so it can't click
            let tap = |k: usize| -> f64 {
                let v = *ir.get(k).unwrap_or(&0.0) as f64;
                if k >= len {
                    0.0
                } else if k + fade > len {
                    v * 0.5 * (1.0 - (PI * (len - k) as f64 / fade as f64).cos())
                } else {
                    v
                }
            };
            for k in 0..B {
                head[i * B + k] = tap(k) as f32;
            }
            for p in 0..parts {
                for k in 0..2 * B {
                    re[k] = if k < B { tap((p + 1) * B + k) } else { 0.0 };
                    im[k] = 0.0;
                }
                fft.run(&mut re, &mut im, false);
                let o = (i * parts + p) * BINS;
                for k in 0..BINS {
                    h_re[o + k] = re[k] as f32;
                    h_im[o + k] = im[k] as f32;
                }
            }
        }
        let mut ir = PreparedIr {
            n_ir,
            parts,
            head,
            h_re,
            h_im,
            gain: gains,
            positional,
            fft,
            hist: vec![0.0; 2 * B],
            hp: 0,
            kernel: [vec![0.0; B], vec![0.0; B]],
            x_re: vec![0.0; parts.max(1) * BINS],
            x_im: vec![0.0; parts.max(1) * BINS],
            x_pos: 0,
            frame: vec![0.0; 2 * B],
            tail: [vec![0.0; B], vec![0.0; B]],
            pos: 0,
            f_re: re,
            f_im: im,
            acc: [(vec![0.0; BINS], vec![0.0; BINS]), (vec![0.0; BINS], vec![0.0; BINS])],
            t_re: vec![0.0; BINS],
            t_im: vec![0.0; BINS],
        };
        ir.update_kernels();
        ir
    }

    /// Takes over the running input history of `old`, so a fade from it to this IR set has nothing missing.
    fn adopt(&mut self, old: &PreparedIr) {
        self.hist.copy_from_slice(&old.hist);
        self.hp = old.hp;
        self.frame.copy_from_slice(&old.frame);
        self.pos = old.pos;
        for (a, b) in self.tail.iter_mut().zip(&old.tail) {
            a.copy_from_slice(b);
        }
        if self.parts == old.parts {
            self.x_re.copy_from_slice(&old.x_re);
            self.x_im.copy_from_slice(&old.x_im);
            self.x_pos = old.x_pos;
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        self.hp = (self.hp + 1) % B;
        self.hist[self.hp] = x;
        self.hist[self.hp + B] = x;
        let h = &self.hist[self.hp + 1..self.hp + 1 + B];
        let (mut al, mut ar) = ([0.0f32; LANES], [0.0f32; LANES]);
        for ((hc, kl), kr) in h.chunks_exact(LANES).zip(self.kernel[0].chunks_exact(LANES)).zip(self.kernel[1].chunks_exact(LANES)) {
            for k in 0..LANES {
                al[k] += hc[k] * kl[k];
                ar[k] += hc[k] * kr[k];
            }
        }
        let out = (al.iter().sum::<f32>() + self.tail[0][self.pos], ar.iter().sum::<f32>() + self.tail[1][self.pos]);
        self.frame[B + self.pos] = x as f64;
        self.pos += 1;
        if self.pos == B {
            self.pos = 0;
            self.end_block();
        }
        out
    }

    /// Blends the direct-form heads with the current gains (reversed, for the dot product).
    fn update_kernels(&mut self) {
        for (c, kern) in self.kernel.iter_mut().enumerate() {
            kern.fill(0.0);
            for (i, g) in self.gain.iter().enumerate() {
                if g[c] != 0.0 {
                    for k in 0..B {
                        kern[B - 1 - k] += g[c] * self.head[i * B + k];
                    }
                }
            }
        }
    }

    /// A block of input is complete: compute the next block's contribution of every later partition.
    fn end_block(&mut self) {
        let n = 2 * B;
        if self.parts > 0 {
            // spectrum of [previous block, this block] (overlap-save)
            self.f_re.copy_from_slice(&self.frame);
            self.f_im.fill(0.0);
            self.fft.run(&mut self.f_re, &mut self.f_im, false);
            self.x_pos = (self.x_pos + 1) % self.parts;
            let o = self.x_pos * BINS;
            for k in 0..BINS {
                self.x_re[o + k] = self.f_re[k] as f32;
                self.x_im[o + k] = self.f_im[k] as f32;
            }
            for (a, b) in self.acc.iter_mut() {
                a.fill(0.0);
                b.fill(0.0);
            }
            for i in 0..self.n_ir {
                let g = self.gain[i];
                if g[0] == 0.0 && g[1] == 0.0 {
                    continue;
                }
                self.t_re.fill(0.0);
                self.t_im.fill(0.0);
                for p in 0..self.parts {
                    // partition p+1 meets the input spectrum from p blocks before the newest
                    let xo = ((self.x_pos + self.parts - p) % self.parts) * BINS;
                    let ho = (i * self.parts + p) * BINS;
                    let (hr, hi) = (&self.h_re[ho..ho + BINS], &self.h_im[ho..ho + BINS]);
                    let (xr, xi) = (&self.x_re[xo..xo + BINS], &self.x_im[xo..xo + BINS]);
                    for k in 0..BINS {
                        self.t_re[k] += (hr[k] * xr[k] - hi[k] * xi[k]) as f64;
                        self.t_im[k] += (hr[k] * xi[k] + hi[k] * xr[k]) as f64;
                    }
                }
                for (c, (ar, ai)) in self.acc.iter_mut().enumerate() {
                    if g[c] != 0.0 {
                        for k in 0..BINS {
                            ar[k] += g[c] as f64 * self.t_re[k];
                            ai[k] += g[c] as f64 * self.t_im[k];
                        }
                    }
                }
            }
            for c in 0..2 {
                let (ar, ai) = &self.acc[c];
                for k in 0..BINS {
                    self.f_re[k] = ar[k];
                    self.f_im[k] = ai[k];
                }
                for k in 1..B {
                    self.f_re[n - k] = ar[k];
                    self.f_im[n - k] = -ai[k];
                }
                self.fft.run(&mut self.f_re, &mut self.f_im, true);
                for k in 0..B {
                    self.tail[c][k] = (self.f_re[B + k] / n as f64) as f32;
                }
            }
        }
        self.frame.copy_within(B.., 0);
    }
}

pub struct Convolver {
    ir: PreparedIr,
    /// The IR set being faded out; kept after the fade until the next swap hands it back to be dropped elsewhere.
    prev: Option<PreparedIr>,
    /// Share of `prev` in the output, 1 -> 0.
    fade: f32,
    /// Whether anything has been played through it yet (the first IR needs no fade).
    used: bool,
}

/// Length of the crossfade between two IR sets, in samples.
const FADE: f32 = 960.0;

impl Default for Convolver {
    fn default() -> Self {
        Convolver { ir: PreparedIr::single(&[1.0]), prev: None, fade: 0.0, used: false }
    }
}

impl Convolver {
    /// Swaps in a new IR set without allocating, fading over from the current one; returns one that is done with, so
    /// it can be dropped elsewhere. Wait for `fading()` to end before the next one.
    pub fn swap(&mut self, mut ir: PreparedIr) -> Option<PreparedIr> {
        if !self.used {
            return Some(std::mem::replace(&mut self.ir, ir));
        }
        ir.adopt(&self.ir);
        self.fade = 1.0;
        self.prev.replace(std::mem::replace(&mut self.ir, ir))
    }

    pub fn fading(&self) -> bool {
        self.fade > 0.0
    }

    /// True when the mics are part of the IRs (built-in cabs) rather than an EQ after them.
    pub fn positional(&self) -> bool {
        self.ir.positional
    }

    /// Mono in, stereo out.
    pub fn process(&mut self, input: &[f32], l: &mut [f32], r: &mut [f32]) {
        self.used = true;
        for i in 0..input.len() {
            let (mut a, mut b) = self.ir.tick(input[i]);
            if self.fade > 0.0 {
                if let Some(p) = self.prev.as_mut() {
                    let (pa, pb) = p.tick(input[i]);
                    // raised cosine
                    let w = 0.5 - 0.5 * (std::f32::consts::PI * self.fade).cos();
                    a += w * (pa - a);
                    b += w * (pb - b);
                }
                self.fade = (self.fade - 1.0 / FADE).max(0.0);
            }
            l[i] = a;
            r[i] = b;
        }
    }
}

// ------------------------------------------------------------------ IR utilities

/// Peak gain and mean power gain of an IR between 100 Hz and 6 kHz (log-spaced).
fn band_stats(ir: &[f32], fs: f64) -> (f64, f64) {
    let (mut peak, mut sum, mut count): (f64, f64, f64) = (1e-9, 0.0, 0.0);
    let n = ir.len().min(MAX_LENGTH);
    let mut f = 100.0;
    while f < 6000.0 {
        let (mut re, mut im) = (0.0, 0.0);
        let w = 2.0 * PI * f / fs;
        for (i, &v) in ir[..n].iter().enumerate() {
            re += v as f64 * (w * i as f64).cos();
            im -= v as f64 * (w * i as f64).sin();
        }
        let p = re * re + im * im;
        peak = peak.max(p.sqrt());
        (sum, count) = (sum + p, count + 1.0);
        f *= 1.06;
    }
    (peak, sum / count)
}

fn band_peak(ir: &[f32], fs: f64) -> f64 {
    band_stats(ir, fs).0
}

/// Scales an IR so its loudest band (100 Hz–6 kHz) sits at unity gain.
pub fn normalize(ir: &mut [f32], fs: f64) {
    let g = (1.0 / band_peak(ir, fs)) as f32;
    for v in ir.iter_mut() {
        *v *= g;
    }
}

/// Windowed-sinc resampler (Blackman window, 24 zero crossings each side, anti-aliased when
/// downsampling).
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() || from == 0 || to == 0 {
        return x.to_vec();
    }
    let n = (x.len() as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    let cut = (to as f64 / from as f64).min(1.0) * 0.96;
    let hw = 24.0 / cut;
    let last = x.len() as isize - 1;
    (0..n)
        .map(|i| {
            let t = i as f64 * step;
            let (a, b) = ((t - hw).ceil() as isize, (t + hw).floor() as isize);
            let mut acc = 0.0;
            for k in a.max(0)..=b.min(last) {
                let d = t - k as f64;
                let u = d / hw;
                let win = 0.42 + 0.5 * (PI * u).cos() + 0.08 * (2.0 * PI * u).cos();
                let s = if d.abs() < 1e-9 { 1.0 } else { (PI * cut * d).sin() / (PI * cut * d) };
                acc += x[k as usize] as f64 * cut * s * win;
            }
            acc as f32
        })
        .collect()
}

// ------------------------------------------------------------------ built-in cabs

/// Small deterministic RNG (splitmix64) so the built-in cabs sound the same every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    }
    /// Uniform in -1..1.
    fn bi(&mut self) -> f64 {
        self.next() * 2.0 - 1.0
    }
}

/// Each cab's voicing: the tonal balance of the speaker in its cabinet (this was the whole cab
/// before; the detail below is layered on top so presets keep their balance).
fn voicing(fs: f64, model: usize) -> [Biquad; 8] {
    let mut f = [Biquad::default(); 8];
    match model {
        1 => {
            // 2x12 alnico: lighter, looser lows, a smooth scoop and a bright, chimey top that reaches higher
            f[0].high_pass(fs, 95.0, 0.7);
            f[1].peak(fs, 110.0, 1.2, 1.0);
            f[2].peak(fs, 650.0, 0.8, -2.5);
            f[3].peak(fs, 1700.0, 1.3, 2.5);
            f[4].peak(fs, 3400.0, 1.3, 6.5);
            f[5].peak(fs, 5600.0, 2.5, 3.5);
            f[6].low_pass(fs, 7800.0, 0.75);
            f[7].low_pass(fs, 9500.0, 0.6);
        }
        2 => {
            // 1x12 open back: thin, open bass, a deep low-mid dip and a forward, barking midrange
            f[0].high_pass(fs, 135.0, 0.6);
            f[1].peak(fs, 160.0, 1.0, 1.0);
            f[2].peak(fs, 420.0, 1.0, -5.0);
            f[3].peak(fs, 1100.0, 1.2, 5.0);
            f[4].peak(fs, 2000.0, 1.5, 3.0);
            f[5].peak(fs, 3800.0, 2.0, 1.5);
            f[6].low_pass(fs, 5600.0, 0.7);
            f[7].low_pass(fs, 7000.0, 0.6);
        }
        _ => {
            // 4x12 V30: tight thump, mid scoop, aggressive upper mids
            f[0].high_pass(fs, 70.0, 0.8);
            f[1].peak(fs, 115.0, 1.4, 5.0);
            f[2].peak(fs, 420.0, 1.0, -4.0);
            f[3].peak(fs, 1300.0, 2.0, 1.5);
            f[4].peak(fs, 2600.0, 1.6, 5.0);
            f[5].peak(fs, 4100.0, 3.0, 2.5);
            f[6].low_pass(fs, 5200.0, 0.75);
            f[7].low_pass(fs, 6500.0, 0.6);
        }
    }
    f
}

/// One cone-breakup resonance (or dip, when `amp` is negative).
struct Mode {
    f: f64,
    q: f64,
    amp: f64,
    /// How fast the mode changes as the mic moves across the cone, and where it starts.
    k: f64,
    ph: f64,
}

/// The cone's breakup modes as heard by one speaker. `jitter` is how much this speaker differs from
/// the cab's other speakers (0 = identical).
fn breakup_modes(fs: f64, model: usize, speaker: usize, jitter: f64) -> Vec<Mode> {
    let mut base = Rng(0x5EED_CAB0 + model as u64 * 7919);
    let mut spk = Rng(0xC0FF_EE00 ^ (model as u64 * 131 + speaker as u64 * 977 + 1));
    let f_lo = 1100.0;
    let f_hi = 9500.0f64.min(0.42 * fs);
    let m = 44;
    (0..m)
        .map(|i| {
            let t = (i as f64 + 0.15 + 0.7 * base.next()) / m as f64;
            let f = f_lo * (f_hi / f_lo).powf(t);
            let q = 5.0 + 13.0 * base.next();
            let env = 2.0 + 5.0 * (t * t * (3.0 - 2.0 * t)); // breakup grows toward the top
            let mut amp = env * (0.35 + 0.65 * base.next());
            if base.next() < 0.4 {
                amp *= -1.3; // cancellations dip deeper than resonances peak
            }
            let k = 0.6 + 2.4 * t;
            let ph = 2.0 * base.next();
            Mode {
                f: f * (1.0 + jitter * 0.08 * spk.bi()),
                q,
                amp: amp * (1.0 + jitter * 0.6 * spk.bi()),
                k,
                ph: ph + jitter * 0.6 * spk.bi(),
            }
        })
        .collect()
}

/// The filters for one mic on one speaker.
/// Real recordings of a Mesa Oversized 4x12 with Vintage 30s, one per speaker, for the 4x12 V30 cab (see
/// `assets/ir/SOURCE.md`). Their speaker, cabinet and close mic are in the recording; the mic choice and placement are
/// layered on top.
const V30_IRS: [&[u8]; 2] = [include_bytes!("../../../assets/ir/mesa_os_v30_a.wav"), include_bytes!("../../../assets/ir/mesa_os_v30_b.wav")];

/// One speaker of the real V30 cab at `fs`.
fn v30_ir(fs: f64, speaker: usize) -> Vec<f64> {
    let mut r = hound::WavReader::new(std::io::Cursor::new(V30_IRS[speaker % 2])).expect("built-in IR");
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let x: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|v| v.unwrap_or(0.0)).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|v| v.unwrap_or(0) as f32 * scale).collect()
        }
    };
    let x: Vec<f32> = x.chunks(ch).map(|f| f[0]).collect();
    resample(&x, spec.sample_rate, fs as u32).into_iter().map(|v| v as f64).collect()
}

/// `a` convolved with `b`, the first `len` samples.
fn convolve(a: &[f64], b: &[f64], len: usize) -> Vec<f64> {
    (0..len).map(|n| (n.saturating_sub(b.len() - 1)..a.len().min(n + 1)).map(|k| a[k] * b[n - k]).sum()).collect()
}

/// The filters for one mic on one speaker. With `real`, only the mic's own colour and placement: the speaker and its
/// cabinet come from a recording (`v30_ir`).
fn mic_filters(fs: f64, model: usize, speaker: usize, mic: &Mic, steep: bool, real: bool) -> Vec<Biquad> {
    let pos = mic.pos.clamp(0.0, 1.0) as f64;
    // distance in units of 30 cm past the grille, and how much of it is beyond ordinary close miking
    let d = ((mic.cm as f64 - 1.0) / 30.0).max(0.0);
    let far = (d - 0.15).clamp(0.0, 2.0);
    let off = (mic.angle as f64 / 45.0).clamp(0.0, 1.5);
    let jitter = if model == 2 { 0.45 } else { 1.0 }; // the 1x12's "two speakers" are one speaker, two mics
    let mut v: Vec<Biquad> = if real { Vec::new() } else { voicing(fs, model).to_vec() };
    let mut add = |set: &dyn Fn(&mut Biquad)| {
        let mut b = Biquad::default();
        set(&mut b);
        v.push(b);
    };
    if steep {
        // 4x12 CLOSED: the cliff above 6 kHz measured on recordings of a real closed-back 4x12 (6 -> 7.5 kHz falls about
        // 25 dB there, 8 dB in the V30 cab's voicing; nothing below 6 kHz moves)
        add(&|b| b.peak(fs, 6195.0, 2.62, 6.0));
        add(&|b| b.peak(fs, 6780.0, 9.0, -11.9));
        add(&|b| b.peak(fs, 7626.0, 2.99, -14.8));
        // and its sealed back: a deep, tight thump and a darker upper midrange than the open cabs
        add(&|b| b.low_shelf(fs, 130.0, 4.0));
        add(&|b| b.peak(fs, 90.0, 1.6, 2.5));
        add(&|b| b.peak(fs, 2600.0, 1.2, -2.5));
    }
    // speaker-to-speaker variation in the low resonance and the midrange (a recording has its own)
    if !real {
        let mut spk = Rng(0xA11C_E000 ^ (model as u64 * 31 + speaker as u64 * 7 + 3));
        let (fr, gr) = (110.0 * (1.0 + 0.06 * jitter * spk.bi()), 1.0 * jitter * spk.bi());
        let (fm, gm) = (700.0 + 700.0 * spk.next(), 1.5 * jitter * spk.bi());
        add(&|b| b.peak(fs, fr, 2.0, gr));
        add(&|b| b.peak(fs, fm, 1.5, gm));
    }

    // the mic's own response, and what its place on the cone does: cap = bright, cone = dark
    let place = |p: f64| (2.5 - 10.0 * p, (16000.0 - 9000.0 * p).min(0.45 * fs));
    let mut scale = 1.0;
    match mic.kind {
        RIBBON => {
            // smooth top, fuller lows, and it sees the cone more evenly
            add(&|b| b.low_shelf(fs, 160.0, 2.0));
            add(&|b| b.high_shelf(fs, 3500.0, -4.5));
            add(&|b| b.high_shelf(fs, 2500.0, -6.0 * (pos - 0.5)));
            add(&|b| b.low_pass(fs, 8500.0, 0.6));
            scale = 0.55;
        }
        kind => {
            let (shelf, lp) = place(pos);
            add(&|b| b.high_shelf(fs, 2500.0, shelf));
            add(&|b| b.low_pass(fs, lp, 0.7));
            match kind {
                M421 => {
                    // fuller low mids and a wider, less peaky top than the 57
                    add(&|b| b.peak(fs, 180.0, 0.8, 2.0));
                    add(&|b| b.peak(fs, 550.0, 1.0, 1.0));
                    add(&|b| b.peak(fs, 3200.0, 1.2, -2.0));
                    add(&|b| b.peak(fs, 5000.0, 1.5, 1.0));
                    scale = 0.9;
                }
                M609 => {
                    // made to lie flat on the grille: forward mids, rounded top
                    add(&|b| b.low_shelf(fs, 140.0, -1.5));
                    add(&|b| b.peak(fs, 1800.0, 1.0, 1.5));
                    add(&|b| b.peak(fs, 3000.0, 1.4, 0.5));
                    add(&|b| b.high_shelf(fs, 4200.0, -3.5));
                    scale = 0.95;
                }
                CONDENSER => {
                    // flat and extended: no presence hump, deeper lows, more air
                    add(&|b| b.low_shelf(fs, 100.0, 1.5));
                    add(&|b| b.peak(fs, 2800.0, 1.0, -2.0));
                    add(&|b| b.high_shelf(fs, 7000.0, 3.0));
                }
                _ => debug_assert_eq!(kind, M57),
            }
        }
    }
    // proximity effect: it fades with distance, quickly at first
    add(&|b| b.low_shelf(fs, 180.0, if d <= 1.0 { 3.5 - 8.0 * d } else { -4.5 - 1.4 * (d - 1.0) }));
    // pulled back, the harshness smooths out; turned off axis, the beam misses the mic and the fizz goes
    add(&|b| b.high_shelf(fs, 3000.0, -3.0 * far));
    add(&|b| b.high_shelf(fs, 2800.0, -5.0 * off));
    add(&|b| b.peak(fs, 4500.0, 1.2, -2.0 * off));
    let scale = scale * (1.0 - 0.3 * far.min(1.0)) * (1.0 - 0.3 * off.min(1.0));
    for m in breakup_modes(fs, model, speaker, jitter).into_iter().filter(|_| !real) {
        let a = PI * (m.k * pos + m.ph);
        let f = (m.f * (1.0 + 0.025 * a.sin())).min(0.45 * fs);
        let g = scale * m.amp * (0.55 + 0.45 * a.cos());
        add(&|b| b.peak(fs, f, m.q, g));
    }
    v
}

/// What a mic hears of the neighbouring speakers beyond what it picks up when close: delay (s) and gain.
fn bleed(model: usize, cm: f64) -> (f64, f64) {
    let rel = |cm: f64| (cm + 3.0) / ((cm + 3.0).powi(2) + 900.0).sqrt();
    let k = match speakers(model) {
        4 => 0.7, // two of them, about 30 cm off
        2 => 0.5,
        _ => 0.0,
    };
    let r = cm + 3.0;
    (((r * r + 900.0).sqrt() - r) / 34300.0, k * (rel(cm) - rel(5.5)).max(0.0))
}

/// The minimum-phase impulse response with the magnitude of `filters`, `len` samples long.
fn min_phase_ir(fs: f64, filters: &[Biquad], len: usize) -> Vec<f64> {
    let n = ((fs * 0.25) as usize).next_power_of_two().max(8192);
    let fft = Fft::new(n);
    let (mut re, mut im) = (vec![0.0f64; n], vec![0.0f64; n]);
    // log magnitude (natural log), mirrored
    for k in 0..=n / 2 {
        let w = 2.0 * PI * k as f64 / n as f64;
        let z = [w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin()];
        let p: f64 = filters.iter().map(|b| b.power_at(z)).product();
        re[k] = 0.5 * p.max(1e-12).ln();
        if k > 0 && k < n / 2 {
            re[n - k] = re[k];
        }
    }
    // real cepstrum, folded onto positive quefrencies
    fft.run(&mut re, &mut im, true);
    for k in 0..n {
        re[k] /= n as f64;
        im[k] = 0.0;
    }
    for k in 1..n / 2 {
        re[k] *= 2.0;
    }
    for v in re.iter_mut().skip(n / 2 + 1) {
        *v = 0.0;
    }
    fft.run(&mut re, &mut im, false);
    for k in 0..n {
        let m = re[k].exp();
        (re[k], im[k]) = (m * im[k].cos(), m * im[k].sin());
    }
    fft.run(&mut re, &mut im, true);
    re.truncate(len);
    re.iter_mut().for_each(|v| *v /= n as f64);
    re
}

/// Cabinet reflections (dulled by the box) and a short diffuse tail, seeded per IR.
fn add_cabinet(fs: f64, model: usize, h: &[f64], seed: u64, bleed: (f64, f64)) -> Vec<f32> {
    let len = h.len();
    let mut out = h.to_vec();
    let mut refl = |delay_s: f64, gain: f64, lp_hz: f64| {
        let d = (fs * delay_s) as usize;
        let mut lp = Biquad::default();
        lp.low_pass(fs, lp_hz, 0.6);
        for i in 0..len.saturating_sub(d) {
            out[i + d] += gain * lp.process(h[i]);
        }
    };
    refl(0.00055, 0.18, 3500.0);
    refl(0.0013, -0.10, 2500.0);
    if model == 2 {
        refl(0.0024, 0.14, 1800.0); // open back: the wall behind the cab
    }
    if bleed.1 > 0.0 {
        refl(bleed.0, bleed.1, 3000.0); // the other speakers, heard well off axis
    }
    let peak = h.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let mut rng = Rng(seed);
    let mut lp = Biquad::default();
    lp.low_pass(fs, 3500.0, 0.6);
    let (t0, tau) = (fs * 0.0006, fs * 0.005);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64;
        let env = if t < t0 { t / t0 } else { (-(t - t0) / tau).exp() };
        *o += lp.process(0.03 * peak * env * rng.bi());
    }
    out.iter().map(|&v| v as f32).collect()
}

/// Mean power (100 Hz–6 kHz) of the old cab: voicing plus the mic EQ at the default position,
/// normalized to a unity peak.
fn reference_power(fs: f64, model: usize) -> f64 {
    let mut v = voicing(fs, model).to_vec();
    let (mut a, mut b) = (Biquad::default(), Biquad::default());
    a.high_shelf(fs, 2500.0, -0.5);
    b.low_pass(fs, 13300.0, 0.7);
    v.extend([a, b]);
    let (mut peak, mut sum, mut count): (f64, f64, f64) = (1e-9, 0.0, 0.0);
    let mut f = 100.0;
    while f < 6000.0 {
        let w = 2.0 * PI * f / fs;
        let p: f64 = v.iter().map(|q| q.power_at([w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin()])).product();
        peak = peak.max(p);
        (sum, count) = (sum + p, count + 1.0);
        f *= 1.06;
    }
    sum / count / peak
}

/// `h` delayed by a fraction of a sample (cubic interpolation).
fn delayed(h: &[f32], samples: f64) -> Vec<f32> {
    if samples < 1e-6 {
        return h.to_vec();
    }
    let (n, f) = (samples.floor() as isize, samples.fract() as f32);
    let at = |i: isize| if i >= 0 && (i as usize) < h.len() { h[i as usize] } else { 0.0 };
    (0..h.len() as isize)
        .map(|i| {
            let (a, b, c, d) = (at(i - n + 1), at(i - n), at(i - n - 1), at(i - n - 2));
            // Lagrange through the four samples round the point `f` after `b`
            -f * (1.0 - f) * (2.0 - f) / 6.0 * a + (1.0 + f) * (1.0 - f) * (2.0 - f) / 2.0 * b + (1.0 + f) * f * (2.0 - f) / 2.0 * c
                - (1.0 + f) * f * (1.0 - f) / 6.0 * d
        })
        .collect()
}

/// The left and right IRs of a built-in cab with its mics.
fn builtin_cab(fs: f64, s: &CabSetup) -> [Vec<f32>; 2] {
    // the closed 4x12 is the V30 cab with a real one's steep top
    let (model, steep) = if s.model as usize == CLOSED { (0, true) } else { ((s.model as usize).min(2), false) };
    let len = (fs * BUILTIN_SECONDS) as usize;
    let n_spk = speakers(model).max(2); // (the 1x12's right channel is a second spot on its one speaker)
    // the 4x12 V30 is a real cab, recorded
    let real = s.model == 0;
    let one = |speaker: usize, m: &Mic| {
        let h = min_phase_ir(fs, &mic_filters(fs, model, speaker, m, steep, real), len);
        if real {
            return convolve(&v30_ir(fs, speaker), &h, len).iter().map(|&v| v as f32).collect();
        }
        let seed = 0xD1A0 + m.kind as u64 * 0x10 + (model as u64 * 0x1000 + speaker as u64 * 0x100);
        add_cabinet(fs, model, &h, seed, bleed(model, m.cm as f64))
    };
    let mics = if s.two { 2 } else { 1 };
    let b = if s.two { s.blend.clamp(0.0, 1.0) } else { 0.0 };
    let near = s.mic[..mics].iter().map(|m| m.cm).fold(f32::MAX, f32::min);
    // each mic's two IRs at the same loudness, as an engineer sets the faders before blending
    let sets: Vec<[Vec<f32>; 2]> = s.mic[..mics]
        .iter()
        .zip(s.speaker)
        .map(|(m, spk)| {
            let mut p = [0, 1].map(|c| one((spk as usize + c) % n_spk, m));
            let g = (1.0 / band_stats(&p[0], fs).1).sqrt() as f32;
            p.iter_mut().for_each(|h| h.iter_mut().for_each(|v| *v *= g));
            p
        })
        .collect();
    let share = [1.0 - b, b];
    // the level is set with both mics in step, so flipping one or moving it is heard for what it does
    let mut sum = vec![0.0f32; len];
    for (p, g) in sets.iter().zip(share) {
        sum.iter_mut().zip(&p[0]).for_each(|(o, v)| *o += g * v);
    }
    // (the trim takes back what the breakup peaks add on real playing, measured on the presets)
    const TRIM: [f64; 3] = [0.87, 0.79, 0.785];
    let g = (TRIM[model] * (reference_power(fs, model) / band_stats(&sum, fs).1).sqrt()) as f32;
    std::array::from_fn(|c| {
        let mut out = vec![0.0f32; len];
        for (k, p) in sets.iter().enumerate() {
            let sign = if k == 1 && s.flip { -1.0 } else { 1.0 };
            let late = (s.mic[k].cm - near) as f64 / 34300.0 * fs;
            for (o, v) in out.iter_mut().zip(delayed(&p[c], late)) {
                *o += g * sign * share[k] * v;
            }
        }
        out
    })
}

/// The cab model with the steep top.
pub const CLOSED: usize = 4;

/// Builds the IR set for a cab (the user IR falls back to model 0 when there is none).
pub fn build_cab(fs: f64, setup: &CabSetup, user: Option<(&[f32], u32)>) -> PreparedIr {
    if let (3, Some((data, rate))) = (setup.model, user) {
        let mut ir = resample(data, rate, fs as u32);
        ir.truncate(MAX_LENGTH);
        normalize(&mut ir, fs);
        return PreparedIr::single(&ir);
    }
    let [l, r] = builtin_cab(fs, setup);
    PreparedIr::stereo(l, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(x: &[f32], h: &[f32]) -> Vec<f32> {
        (0..x.len()).map(|n| (0..h.len().min(n + 1)).map(|k| h[k] as f64 * x[n - k] as f64).sum::<f64>() as f32).collect()
    }

    #[test]
    fn partitioned_matches_direct_convolution() {
        let mut rng = Rng(7);
        let h: Vec<f32> = (0..700).map(|i| (rng.bi() * (-(i as f64) / 150.0).exp()) as f32).collect();
        let x: Vec<f32> = (0..3000).map(|_| rng.bi() as f32).collect();
        // no end fade on this IR: pad it so the fade only touches zeros
        let mut hp = h.clone();
        hp.resize(1100, 0.0);
        let mut c = Convolver::default();
        c.swap(PreparedIr::single(&hp));
        let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
        let mut off = 0;
        for chunk in [1usize, 63, 64, 65, 200, 7].iter().cycle() {
            if off >= x.len() {
                break;
            }
            let n = (*chunk).min(x.len() - off);
            c.process(&x[off..off + n], &mut l[off..off + n], &mut r[off..off + n]);
            off += n;
        }
        let want = direct(&x, &h);
        for i in 0..x.len() {
            assert!((l[i] - want[i]).abs() < 1e-4, "sample {i}: {} vs {}", l[i], want[i]);
            assert_eq!(l[i], r[i]);
        }
    }

    fn response(h: &[f32], f: f64) -> f64 {
        let w = 2.0 * PI * f / 48000.0;
        let (re, im) = h.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, &v)| (a + v as f64 * (w * i as f64).cos(), b + v as f64 * (w * i as f64).sin()));
        10.0 * (re * re + im * im).log10()
    }

    /// Average level in dB between two frequencies.
    fn band(h: &[f32], lo: f64, hi: f64) -> f64 {
        let n = 60;
        10.0 * ((0..n).map(|i| 10f64.powf(response(h, lo * (hi / lo).powf(i as f64 / n as f64)) / 10.0)).sum::<f64>() / n as f64).log10()
    }

    #[test]
    fn builtin_cabs_are_stereo_and_sane() {
        for model in [0u8, 1, 2, 4] {
            for pos in [0.0f32, 0.3, 1.0] {
                for kind in 0..5 {
                    let mut s = CabSetup { model, ..Default::default() };
                    s.mic[0].pos = pos;
                    s.mic[0].kind = kind;
                    let [l, r] = builtin_cab(48000.0, &s);
                    let pk = band_peak(&l, 48000.0);
                    assert!(pk > 0.3 && pk < 3.0, "model {model} pos {pos} mic {kind}: peak {pk}");
                    let diff: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
                    assert!(diff > 1e-3, "L and R should differ");
                    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
                }
            }
        }
    }

    #[test]
    fn mics_do_what_mics_do() {
        let solo = |f: &dyn Fn(&mut Mic)| {
            let mut s = CabSetup { model: 4, two: false, blend: 0.0, ..Default::default() };
            s.mic[0] = Mic { kind: M57, pos: 0.3, cm: 5.5, angle: 0.0 };
            f(&mut s.mic[0]);
            builtin_cab(48000.0, &s)[0].clone()
        };
        // top (2.5-6k) and bottom (80-160) against the middle
        let tilt = |h: &[f32]| (band(h, 2500.0, 6000.0) - band(h, 400.0, 1200.0), band(h, 80.0, 160.0) - band(h, 400.0, 1200.0));
        let cap = tilt(&solo(&|m| m.pos = 0.0));
        let seam = tilt(&solo(&|_| ()));
        let cone = tilt(&solo(&|m| m.pos = 1.0));
        let off = tilt(&solo(&|m| m.angle = 45.0));
        let close = tilt(&solo(&|m| m.cm = 1.0));
        let back = tilt(&solo(&|m| m.cm = 40.0));
        println!("cap {cap:.1?} seam {seam:.1?} cone {cone:.1?} | 45 deg {off:.1?} | 1 cm {close:.1?} 40 cm {back:.1?}");
        for k in 0..5u8 {
            println!("mic {k}: {:.1?}", tilt(&solo(&|m| m.kind = k)));
        }
        assert!(cap.0 > seam.0 + 1.5 && seam.0 > cone.0 + 3.0, "the cap is brightest, the cone darkest");
        assert!(off.0 < seam.0 - 3.0, "off axis tames the top");
        assert!(back.0 < seam.0 - 0.8, "pulled back is smoother");
        assert!(close.1 > back.1 + 3.0, "closer has more bass");
    }

    #[test]
    fn flipping_the_second_mic_thins_the_lows() {
        let mut s = CabSetup { model: 4, blend: 0.5, ..Default::default() };
        let a = band(&builtin_cab(48000.0, &s)[0], 80.0, 250.0);
        s.flip = true;
        let b = band(&builtin_cab(48000.0, &s)[0], 80.0, 250.0);
        println!("in phase {a:.1} dB, flipped {b:.1} dB");
        assert!(b < a - 6.0);
    }

    #[test]
    fn changing_a_mic_while_playing_does_not_click() {
        let setups = [0.0f32, 0.5, 1.0].map(|p| {
            let mut s = CabSetup { model: 4, ..Default::default() };
            s.mic[0].pos = p;
            s
        });
        let mut c = Convolver::default();
        c.swap(build_cab(48000.0, &setups[0], None));
        let x: Vec<f32> = (0..24000).map(|i| 0.3 * (2.0 * PI * 110.0 * i as f64 / 48000.0).sin() as f32).collect();
        let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
        for (k, (xc, (lc, rc))) in x.chunks(50).zip(l.chunks_mut(50).zip(r.chunks_mut(50))).enumerate() {
            if k % 60 == 59 && !c.fading() {
                c.swap(build_cab(48000.0, &setups[(k / 60) % 3], None));
            }
            c.process(xc, lc, rc);
        }
        // a click is a step: the second difference of a 110 Hz tone is tiny
        let step = l[4000..].windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0f32, f32::max);
        let peak = l[4000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!("largest second difference {step:.5}, peak {peak:.3}");
        assert!(step < 0.004 * peak, "click: {step} at peak {peak}");
    }

    #[test]
    fn resampler_keeps_a_sine() {
        let x: Vec<f32> = (0..4410).map(|i| (2.0 * PI * 1000.0 * i as f64 / 44100.0).sin() as f32).collect();
        let y = resample(&x, 44100, 48000);
        for i in 200..y.len() - 200 {
            let want = (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32;
            assert!((y[i] - want).abs() < 2e-3, "sample {i}");
        }
    }
}

