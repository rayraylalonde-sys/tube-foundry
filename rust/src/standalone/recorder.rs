//! The eight-track recorder: transport, metronome and loop on the audio thread (`Deck`), takes, files and undo on a
//! worker thread (`worker`), and the controls between them and the dock at the bottom of the window (`Recorder`).
//!
//! The tracks play after the amp, so a backing track never goes through it. A take is what the amp puts out, plus the dry
//! guitar it was made from. While recording, the audio thread passes each frame with its place on the timeline through a
//! lock-free ring; the worker turns them into a take and swaps it onto the track.
//!
//! Every take keeps the amp and effect settings it was played with (`Sound`). A selected track's dry guitar goes through
//! the app's own amp while it plays, so its settings can be changed by ear; when it is let go, the worker plays the dry
//! guitar through the new settings from start to end and that becomes the track.
//!
//! What is played along to a track is heard a moment late and arrives a moment later still. Both delays (the interface's
//! and the amp's own) are taken off again, so a take lines up with what was heard while playing it.

use atomic_float::AtomicF32;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub const TRACKS: usize = 8;
/// Samples per waveform point.
pub const PEAK: usize = 512;
/// How far the amp's output is behind its input (the oversampling filters), in samples at any rate.
pub const AMP_DELAY: usize = 28;
/// Longest project, so a forgotten recording can't fill the memory.
const MAX_SECONDS: i64 = 30 * 60;
/// Undo keeps this many steps and at most about this many samples.
const UNDO_STEPS: usize = 24;
const UNDO_SAMPLES: usize = 100_000_000;
/// The time signatures: beats in a bar, and the note that gets the beat.
pub const SIGNATURES: [(u32, u32); 7] = [(4, 4), (3, 4), (2, 4), (5, 4), (6, 8), (7, 8), (12, 8)];

// ------------------------------------------------------------------ sounds

/// The amp and effects of a take: every setting by preset key, with the preset they came from and the user's own cab file.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Sound {
    pub state: HashMap<String, f32>,
    pub preset: String,
    pub ir_path: String,
}

impl Sound {
    /// Whether the two sound alike (a setting only one of them knows is at its default in the other).
    pub fn same(&self, o: &Sound) -> bool {
        let user_ir = self.state.get("cab.MODEL") == Some(&3.0);
        self.state.iter().all(|(k, v)| o.state.get(k).is_none_or(|w| (v - w).abs() < 1e-4)) && (!user_ir || self.ir_path == o.ir_path)
    }
    /// The amp, for the track's label.
    pub fn amp(&self) -> &'static str {
        match self.state.get("amp.CHANNEL").map_or(0, |c| *c as i32) {
            crate::spec::ACOUSTIC => "FLUX",
            c => crate::spec::CHANNELS.get(c as usize).copied().unwrap_or("-"),
        }
    }
}

/// The same with the pedals and effects that are on: "BLACKIRON HIGH + DELAY".
impl std::fmt::Display for Sound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.amp())?;
        for e in crate::spec::PRE.iter().chain(&crate::spec::POST) {
            if self.state.get(&format!("{}.ON", e.id)).is_some_and(|v| *v > 0.5) {
                write!(f, " + {}", e.name)?;
            }
        }
        Ok(())
    }
}

/// `dry` through the amp and effects from start to end, as long as it was: left and right. `None` when told to stop.
fn play_through(dry: &[f32], rate: u32, sound: &Sound, stop: &AtomicBool, progress: &AtomicU32) -> Option<Result<(Vec<f32>, Vec<f32>), String>> {
    use crate::dsp::{convolver, rig::Rig, state::RigState};
    const N: usize = 512;
    let mut state = sound.state.clone();
    crate::spec::update_state(&mut state);
    let st = RigState::from_map(&state);
    let mut rig = Rig::new(rate as f64, &st, N);
    let user = if st.cab.setup.model == 3 {
        match read_audio(Path::new(&sound.ir_path), rate) {
            Ok((mut d, _)) => {
                d.truncate(convolver::MAX_LENGTH * 8);
                Some(d)
            }
            Err(e) => return Some(Err(format!("its cab file {} can't be opened ({e})", file_name(Path::new(&sound.ir_path))))),
        }
    } else {
        None
    };
    rig.swap_cab(convolver::build_cab(rate as f64, &st.cab.setup, user.as_deref().map(|d| (d, rate))));
    // half a second of silence first lets the amp settle, as it has when someone starts to play
    let lead = rate as usize / 2;
    let (skip, n) = (lead + AMP_DELAY, dry.len());
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let (mut x, mut a, mut b) = ([0.0f32; N], [0.0f32; N], [0.0f32; N]);
    let mut at = 0;
    while at < skip + n {
        if stop.load(Relaxed) {
            return None;
        }
        let k = N.min(skip + n - at);
        for (i, v) in x[..k].iter_mut().enumerate() {
            *v = (at + i).checked_sub(lead).and_then(|i| dry.get(i)).copied().unwrap_or(0.0);
        }
        rig.process(&x[..k], &mut a[..k], &mut b[..k], &st, false);
        let from = skip.saturating_sub(at).min(k);
        l.extend_from_slice(&a[from..k]);
        r.extend_from_slice(&b[from..k]);
        at += k;
        progress.store(1 + (at as u64 * 99 / (skip + n) as u64) as u32, Relaxed);
    }
    for v in [&mut l, &mut r] {
        for i in 0..240.min(n / 2) {
            v[n - 1 - i] *= i as f32 / 240.0;
        }
    }
    Some(Ok((l, r)))
}

// ------------------------------------------------------------------ clips

/// What is on a track: audio from `start` on, at `rate`.
pub struct Clip {
    pub name: String,
    pub start: i64,
    pub rate: u32,
    pub l: Arc<Vec<f32>>,
    /// `None` when mono.
    pub r: Option<Arc<Vec<f32>>>,
    /// The guitar before the amp, for a take, and the amp's settings (unknown for takes from before rebuild.7).
    pub dry: Option<Arc<Vec<f32>>>,
    pub sound: Option<Arc<Sound>>,
    /// The settings have been changed since `l` and `r` were made with them.
    pub stale: bool,
    /// `l` and `r` couldn't be made again from `dry` and `sound`: the settings aren't known, or changed along the way.
    one_off: bool,
    /// Highest level in every `PEAK` samples, for the waveform.
    pub peaks: Vec<f32>,
    /// Where it is on disk, and how much of that file is silence in front of it.
    pub file: Mutex<Option<PathBuf>>,
    lead: AtomicI64,
    /// It has been cut, looped or pasted into. Its file is its own, written again with every change; what it was made from
    /// (`origin`) is never written to.
    edited: bool,
    origin: Option<PathBuf>,
}

impl Clip {
    pub fn new(name: String, start: i64, rate: u32, l: Vec<f32>, r: Option<Vec<f32>>, dry: Option<Vec<f32>>) -> Clip {
        let hi = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let peaks = match &r {
            Some(r) => l.chunks(PEAK).zip(r.chunks(PEAK)).map(|(a, b)| hi(a).max(hi(b))).collect(),
            None => l.chunks(PEAK).map(hi).collect(),
        };
        let one_off = dry.is_some();
        let (l, r, dry) = (Arc::new(l), r.map(Arc::new), dry.map(Arc::new));
        Clip { name, start, rate, l, r, dry, sound: None, stale: false, one_off, peaks, file: Mutex::new(None), lead: AtomicI64::new(0), edited: false, origin: None }
    }

    fn with_sound(mut self, sound: Option<Arc<Sound>>, one_off: bool) -> Clip {
        self.one_off = self.dry.is_some() && (one_off || sound.is_none());
        self.sound = sound;
        self
    }

    /// The same again, sharing the audio.
    fn copy(&self) -> Clip {
        Clip {
            name: self.name.clone(),
            start: self.start,
            rate: self.rate,
            l: self.l.clone(),
            r: self.r.clone(),
            dry: self.dry.clone(),
            sound: self.sound.clone(),
            stale: self.stale,
            one_off: self.one_off,
            peaks: self.peaks.clone(),
            file: Mutex::new(self.file.lock().unwrap().clone()),
            lead: AtomicI64::new(self.lead.load(Relaxed)),
            edited: self.edited,
            origin: self.origin.clone(),
        }
    }

    /// The same take with other settings, sounding as it did until it has been played through them.
    fn retuned(&self, sound: Sound) -> Clip {
        Clip { sound: Some(Arc::new(sound)), stale: true, ..self.copy() }
    }

    /// Pasted on an empty track: with a file of its own, under a name like a take's.
    fn as_new(mut self) -> Clip {
        self.edited = true;
        self
    }

    /// The same somewhere else on the timeline.
    fn moved(&self, start: i64) -> Clip {
        Clip { start, ..self.copy() }
    }

    /// This clip with other audio in it: with the same amp, and a file of its own.
    fn made_into(&self, start: i64, l: Vec<f32>, r: Option<Vec<f32>>, dry: Option<Vec<f32>>) -> Clip {
        let mut n = Clip::new(self.name.clone(), start, self.rate, l, r, dry).with_sound(self.sound.clone(), self.one_off);
        n.stale = self.stale;
        n.edited = true;
        let file = self.file.lock().unwrap().clone();
        if self.edited {
            n.origin = self.origin.clone();
            n.lead.store(start, Relaxed);
            *n.file.lock().unwrap() = file;
        } else {
            n.origin = file;
        }
        n
    }

    /// Every channel of the clip through `f`, which gets one as a function of the place on the timeline.
    fn remade(&self, start: i64, len: i64, f: impl Fn(&dyn Fn(i64) -> f32, &mut [f32])) -> Clip {
        let go = |v: &Arc<Vec<f32>>| {
            let mut out = vec![0.0f32; len.max(0) as usize];
            f(&|p: i64| usize::try_from(p - self.start).ok().and_then(|i| v.get(i)).copied().unwrap_or(0.0), &mut out);
            out
        };
        self.made_into(start, go(&self.l), self.r.as_ref().map(go), self.dry.as_ref().map(go))
    }

    /// Only what is from `a` to `b`, with the cuts faded so they don't click. `None` when that is nothing.
    fn trimmed(&self, a: i64, b: i64) -> Option<Clip> {
        let (x, y) = (a.max(self.start), b.min(self.end()));
        if y <= x {
            return None;
        }
        Some(self.remade(x, y - x, |at, out| {
            out.iter_mut().enumerate().for_each(|(i, o)| *o = at(x + i as i64));
            fade(out, if x > self.start { FADE_IN } else { 0 }, if y < self.end() { FADE_OUT } else { 0 });
        }))
    }

    /// Silence from `a` to `b`; the rest stays where it is.
    fn without(&self, a: i64, b: i64) -> Option<Clip> {
        if a <= self.start {
            return self.trimmed(b, i64::MAX);
        }
        if b >= self.end() {
            return self.trimmed(i64::MIN, a);
        }
        let n = b - a;
        let (fo, fi) = ((FADE_OUT as i64).min(n / 2), (FADE_IN as i64).min(n / 2));
        Some(self.remade(self.start, self.l.len() as i64, |at, out| {
            for (i, o) in out.iter_mut().enumerate() {
                let p = self.start + i as i64;
                *o = at(p) * if p < a || p >= b { 1.0 } else if p < a + fo { 1.0 - (p - a + 1) as f32 / fo as f32 } else if p >= b - fi { (p - b + fi) as f32 / fi as f32 } else { 0.0 };
            }
        }))
    }

    /// What is from `a` to `b` heard `times` times in a row, over whatever came after it. At every seam the sound goes on
    /// for a moment from where it was, so it comes round without a click.
    fn looped(&self, a: i64, b: i64, times: i64) -> Clip {
        let (n, e) = (b - a, b + (b - a) * (times - 1));
        let end = self.end().max(e);
        let start = self.start;
        self.remade(start, end - start, |at, out| {
            let k = FADE_IN as i64;
            for (i, o) in out.iter_mut().enumerate() {
                let p = start + i as i64;
                let (here, since) = if p < b { (at(p), k) } else if p < e { (at(a + (p - b) % n), (p - b) % n) } else { (at(p), p - e) };
                let w = ((since + 1) as f32 / (k + 1) as f32).min(1.0);
                *o = if w < 1.0 { here * w + at(b + since) * (1.0 - w) } else { here };
            }
            if e >= self.end() {
                fade(out, 0, FADE_OUT);
            }
        })
    }

    /// With something else laid over it from `at` on.
    fn pasted(&self, at: i64, l: &[f32], r: Option<&[f32]>, dry: Option<&[f32]>) -> Clip {
        let (start, end) = (self.start.min(at), self.end().max(at + l.len() as i64));
        let lay = |old: &[f32], new: &[f32]| lay_over(Some((old, (self.start - start) as usize)), new, (at - start) as usize, (end - start) as usize);
        let right = |c: &Clip| c.r.clone().unwrap_or(c.l.clone());
        let two = (self.r.is_some() || r.is_some()).then(|| lay(&right(self), r.unwrap_or(l)));
        self.made_into(start, lay(&self.l, l), two, self.dry.as_ref().map(|d| lay(d, dry.unwrap_or(&[]))))
    }

    pub fn end(&self) -> i64 {
        self.start + self.l.len() as i64
    }

    fn samples(&self) -> usize {
        self.l.len() + self.r.as_ref().map_or(0, |v| v.len()) + self.dry.as_ref().map_or(0, |v| v.len())
    }

    #[inline]
    fn at(&self, pos: i64) -> (f32, f32) {
        let i = pos - self.start;
        if i < 0 || i >= self.l.len() as i64 {
            return (0.0, 0.0);
        }
        let a = self.l[i as usize];
        (a, self.r.as_ref().map_or(a, |r| r[i as usize]))
    }

    /// Highest level between two places on the timeline.
    pub fn level(&self, from: i64, to: i64) -> f32 {
        let (a, b) = ((from - self.start).max(0) as usize, (to - self.start).clamp(0, self.l.len() as i64) as usize);
        if b <= a {
            return 0.0;
        }
        if b - a < PEAK * 2 {
            let hi = |v: &[f32]| v[a..b].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            return hi(&self.l).max(self.r.as_ref().map_or(0.0, |r| hi(&r[..])));
        }
        self.peaks[a / PEAK..b.div_ceil(PEAK).min(self.peaks.len())].iter().fold(0.0, |m, x| m.max(*x))
    }
}

/// One pass of recording.
#[derive(Default)]
struct Pass {
    start: i64,
    l: Vec<f32>,
    r: Vec<f32>,
    dry: Vec<f32>,
}

/// What comes up at the start and goes down at the end of a cut, in samples.
fn fade(v: &mut [f32], up: u32, down: u32) {
    let n = v.len();
    for i in 0..(up as usize).min(n / 2) {
        v[i] *= i as f32 / up as f32;
    }
    for i in 0..(down as usize).min(n / 2) {
        v[n - 1 - i] *= i as f32 / down as f32;
    }
}

/// `len` samples with `old` in them (from its offset on) and `new` over that from `at` on, crossfaded at both ends.
fn lay_over(old: Option<(&[f32], usize)>, new: &[f32], at: usize, len: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; len];
    if let Some((o, off)) = old {
        v[off..off + o.len()].copy_from_slice(o);
    }
    let (fi, fo) = (48.min(new.len() / 2), 240.min(new.len() / 2));
    for (i, x) in new.iter().enumerate() {
        let left = new.len() - 1 - i;
        let w = ((i + 1) as f32 / (fi + 1) as f32).min(1.0) * ((left + 1) as f32 / (fo + 1) as f32).min(1.0);
        v[at + i] = v[at + i] * (1.0 - w) + x * w;
    }
    v
}

/// What was copied: the raw guitar of a take, never its amp; or, from a file that was loaded, its sound.
pub struct Copied {
    name: String,
    rate: u32,
    l: Vec<f32>,
    r: Option<Vec<f32>>,
    dry: Option<Vec<f32>>,
}

/// What can be done to a track's clip, with places on the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edit {
    Trim(i64, i64),
    Delete(i64, i64),
    /// The part, and how many times it is heard.
    Loop(i64, i64, i64),
    Move(i64),
}

/// `pass` recorded over what was on the track, like tape: the rest of the old clip stays. Short crossfades at both ends
/// keep the joins from clicking.
fn overdub(old: Option<&Clip>, pass: &Pass, name: String, rate: u32) -> Clip {
    let n = pass.l.len() as i64;
    let (start, end) = match old {
        Some(c) => (c.start.min(pass.start), c.end().max(pass.start + n)),
        None => (pass.start, pass.start + n),
    };
    let len = (end - start) as usize;
    let at = (pass.start - start) as usize;
    let lay = |old: Option<(&[f32], usize)>, new: &[f32]| lay_over(old, new, at, len);
    let off = old.map_or(0, |c| (c.start - start) as usize);
    let l = lay(old.map(|c| (&c.l[..], off)), &pass.l);
    let r = lay(old.map(|c| (&c.r.as_ref().unwrap_or(&c.l)[..], off)), &pass.r);
    let dry = lay(old.and_then(|c| c.dry.as_ref().map(|d| (&d[..], off))), &pass.dry);
    Clip::new(name, start, rate, l, Some(r), Some(dry))
}

// ------------------------------------------------------------------ shared controls

/// A track's controls, set by the dock.
pub struct Track {
    pub armed: AtomicBool,
    pub mute: AtomicBool,
    pub solo: AtomicBool,
    /// Both channels of a stereo clip on both sides.
    pub mono: AtomicBool,
    /// Fader 0..1 (`level_gain`) and pan 0..1.
    pub level: AtomicF32,
    pub pan: AtomicF32,
    /// The interface's input it records: 0 or 1, or `DEFAULT_INPUT` for the one chosen in the settings.
    pub input: AtomicU32,
    /// How far it has been played through its new settings, in percent; 0 when it isn't being.
    pub rendering: AtomicU32,
    /// What the track is playing, for its meter.
    pub peak: AtomicF32,
    /// The clip, and a count that goes up whenever it changes.
    clip: Mutex<Option<Arc<Clip>>>,
    version: AtomicU32,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            armed: AtomicBool::new(false),
            mute: AtomicBool::new(false),
            solo: AtomicBool::new(false),
            mono: AtomicBool::new(false),
            level: AtomicF32::new(LEVEL_UNITY),
            pan: AtomicF32::new(0.5),
            input: AtomicU32::new(DEFAULT_INPUT),
            rendering: AtomicU32::new(0),
            peak: AtomicF32::new(0.0),
            clip: Mutex::new(None),
            version: AtomicU32::new(1),
        }
    }
}

pub const DEFAULT_INPUT: u32 = u32::MAX;
/// No track.
const NONE: usize = usize::MAX;

/// What RENDER makes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Format {
    Wav,
    Mp3,
}

/// A mix to make: the format, and the part of the song (the whole of it when `None`).
type Order = (Format, Option<(i64, i64)>);

/// The fader's 0 dB.
pub const LEVEL_UNITY: f32 = 0.75;

/// -inf .. +6 dB, with 0 dB at three quarters.
pub fn level_gain(v: f32) -> f32 {
    if v <= 0.0 { 0.0 } else { 10f32.powf(level_db(v) / 20.0) }
}
pub fn level_db(v: f32) -> f32 {
    if v >= LEVEL_UNITY { (v - LEVEL_UNITY) / (1.0 - LEVEL_UNITY) * 6.0 } else { -48.0 * ((LEVEL_UNITY - v) / LEVEL_UNITY).powf(1.4) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Stopped,
    CountIn,
    Playing,
    Recording,
}

/// Frames on their way from the audio thread to the worker: dry, left, right, and the place on the timeline.
struct Ring {
    buf: Vec<[AtomicU32; 4]>,
    w: AtomicUsize,
    r: AtomicUsize,
}

impl Ring {
    fn new(n: usize) -> Ring {
        Ring { buf: (0..n).map(|_| Default::default()).collect(), w: AtomicUsize::new(0), r: AtomicUsize::new(0) }
    }
    fn push(&self, f: [f32; 3], at: u32) -> bool {
        let w = self.w.load(Relaxed);
        if w - self.r.load(Acquire) >= self.buf.len() {
            return false;
        }
        let s = &self.buf[w % self.buf.len()];
        for (a, v) in s.iter().zip(f) {
            a.store(v.to_bits(), Relaxed);
        }
        s[3].store(at, Relaxed);
        self.w.store(w + 1, Release);
        true
    }
    fn pop(&self) -> Option<([f32; 3], u32)> {
        let r = self.r.load(Relaxed);
        if r == self.w.load(Acquire) {
            return None;
        }
        let s = &self.buf[r % self.buf.len()];
        let v = |i: usize| f32::from_bits(s[i].load(Relaxed));
        let out = ([v(0), v(1), v(2)], s[3].load(Relaxed));
        self.r.store(r + 1, Release);
        Some(out)
    }
}

/// The app's recorder, for `finish_all`.
static CURRENT: std::sync::OnceLock<Arc<Recorder>> = std::sync::OnceLock::new();

/// Saves whatever is still being recorded; called when the window has closed.
pub fn finish_all() {
    if let Some(r) = CURRENT.get() {
        r.quit();
    }
}

enum Job {
    Load(usize, PathBuf),
    Clear(usize),
    Undo,
    Save,
    /// New settings for a take.
    Sound(usize, Box<Sound>),
    Mix(Order),
    Edit(usize, Edit),
    Copy(usize, Option<(i64, i64)>),
    /// Where to, and the amp for an empty track.
    Paste(usize, i64, Box<Sound>),
    Quit,
}

pub struct Recorder {
    pub tracks: [Track; TRACKS],
    // what the dock asks for
    want_play: AtomicBool,
    want_rec: AtomicBool,
    /// Where to move the playhead to, `i64::MIN` when nowhere.
    seek: AtomicI64,
    pub loop_on: AtomicBool,
    pub loop_a: AtomicI64,
    pub loop_b: AtomicI64,
    /// Whether the box, the playhead and the tracks go to the nearest beat.
    pub snap: AtomicBool,
    copied: Mutex<Option<Arc<Copied>>>,
    pub bpm: AtomicF32,
    /// Index into `SIGNATURES`.
    pub signature: AtomicU32,
    pub metronome: AtomicBool,
    pub metro_level: AtomicF32,
    pub count_in: AtomicBool,
    /// The tempo also sets the delay pedal and the auto wah.
    pub sync_fx: AtomicBool,
    // what the audio thread reports
    pos: AtomicI64,
    state: AtomicU32,
    /// Beats left of the count-in.
    pub count: AtomicU32,
    pub rate: AtomicU32,
    /// The interface's round trip in samples, and the player's own correction to it.
    pub latency: AtomicU32,
    pub offset: AtomicI64,
    ring: Ring,
    /// The take being recorded: its track, and its loop (a == b: none).
    take_track: AtomicUsize,
    take_a: AtomicI64,
    take_b: AtomicI64,
    /// Takes finished by the audio thread, and by the worker.
    done: AtomicU32,
    filed: AtomicU32,
    /// Frames that didn't fit the ring.
    lost: AtomicU32,
    /// The waveform of the take so far: its start and levels.
    pub live: Mutex<(i64, Vec<f32>)>,
    /// Something the dock shows has changed.
    pub changes: AtomicU64,
    message: Mutex<Option<String>>,
    jobs: Mutex<Option<Sender<Job>>>,
    /// The worker has put everything away.
    closed: AtomicBool,
    pub undo_left: AtomicUsize,
    pub loading: AtomicU32,
    /// The app's settings as they are, kept up to date while a track is selected or recording, and whether they were
    /// changed during the take.
    current: Mutex<Sound>,
    moved: AtomicBool,
    /// The track whose settings are in the app, and what they were when it was selected.
    selected: AtomicUsize,
    before: Mutex<Option<Sound>>,
    /// The input for tracks that haven't been given one, and the interface's number of the first of the two.
    pub default_input: AtomicU32,
    pub first_input: AtomicU32,
    /// A mix is being made.
    pub mixing: AtomicBool,
    dir: PathBuf,
    project: PathBuf,
}

impl Recorder {
    /// Takes are saved in `dir`; the tracks and settings are kept in `project`.
    pub fn start(dir: PathBuf, project: PathBuf) -> Arc<Recorder> {
        let (tx, rx) = std::sync::mpsc::channel();
        let rec = Arc::new(Recorder {
            tracks: Default::default(),
            want_play: AtomicBool::new(false),
            want_rec: AtomicBool::new(false),
            seek: AtomicI64::new(i64::MIN),
            loop_on: AtomicBool::new(false),
            loop_a: AtomicI64::new(0),
            loop_b: AtomicI64::new(0),
            snap: AtomicBool::new(false),
            copied: Default::default(),
            bpm: AtomicF32::new(120.0),
            signature: AtomicU32::new(0),
            metronome: AtomicBool::new(false),
            metro_level: AtomicF32::new(0.6),
            count_in: AtomicBool::new(true),
            sync_fx: AtomicBool::new(false),
            pos: AtomicI64::new(0),
            state: AtomicU32::new(0),
            count: AtomicU32::new(0),
            rate: AtomicU32::new(48000),
            latency: AtomicU32::new(0),
            offset: AtomicI64::new(0),
            ring: Ring::new(1 << 20),
            take_track: AtomicUsize::new(0),
            take_a: AtomicI64::new(0),
            take_b: AtomicI64::new(0),
            done: AtomicU32::new(0),
            filed: AtomicU32::new(0),
            lost: AtomicU32::new(0),
            live: Mutex::new((0, Vec::new())),
            changes: AtomicU64::new(0),
            message: Mutex::new(None),
            jobs: Mutex::new(Some(tx)),
            closed: AtomicBool::new(false),
            undo_left: AtomicUsize::new(0),
            loading: AtomicU32::new(0),
            current: Default::default(),
            moved: AtomicBool::new(false),
            selected: AtomicUsize::new(NONE),
            before: Default::default(),
            default_input: AtomicU32::new(1),
            first_input: AtomicU32::new(0),
            mixing: AtomicBool::new(false),
            dir,
            project,
        });
        rec.tracks[0].armed.store(true, Relaxed);
        rec.read_settings();
        if CURRENT.set(rec.clone()).is_ok() {
            // however the program ends (closing the window can end in Xlib calling `exit`), a take in progress is kept
            extern "C" {
                fn atexit(f: extern "C" fn()) -> i32;
                fn _exit(code: i32) -> !;
            }
            extern "C" fn at_exit() {
                finish_all();
                // all is saved: leave now, as the libraries' own clean-up would pull the graphics driver out from under the
                // window's thread and crash on the way out
                #[cfg(target_os = "linux")]
                unsafe {
                    _exit(0)
                }
            }
            unsafe { atexit(at_exit) };
        }
        let r = rec.clone();
        let _ = std::thread::Builder::new().name("foundry recorder".into()).spawn(move || worker(&r, rx));
        rec
    }

    // ---- the dock's side

    pub fn state(&self) -> State {
        match self.state.load(Relaxed) {
            1 => State::CountIn,
            2 => State::Playing,
            3 => State::Recording,
            _ => State::Stopped,
        }
    }
    /// The playhead, or where it is about to go.
    pub fn pos(&self) -> i64 {
        let s = self.seek.load(Relaxed);
        if s != i64::MIN { s } else { self.pos.load(Relaxed) }
    }
    pub fn clip(&self, t: usize) -> Option<Arc<Clip>> {
        self.tracks[t].clip.lock().unwrap().clone()
    }
    pub fn armed(&self) -> Option<usize> {
        self.tracks.iter().position(|t| t.armed.load(Relaxed))
    }
    /// The track being recorded on.
    pub fn taking(&self) -> Option<usize> {
        (self.state() == State::Recording).then(|| self.take_track.load(Relaxed))
    }
    pub fn touched(&self) {
        self.changes.fetch_add(1, Relaxed);
    }
    pub fn take_message(&self) -> Option<String> {
        self.message.lock().unwrap().take()
    }
    fn say(&self, s: impl Into<String>) {
        *self.message.lock().unwrap() = Some(s.into());
        self.touched();
    }

    pub fn play(&self) {
        self.want_play.store(true, Relaxed);
    }
    pub fn stop(&self) {
        self.want_rec.store(false, Relaxed);
        self.want_play.store(false, Relaxed);
    }
    /// Starts recording on the armed track, from the playhead.
    pub fn record(&self) {
        if self.state() == State::Stopped && (self.count_in.load(Relaxed) || self.metronome.load(Relaxed)) {
            // the count leads into a beat
            let b = self.beat();
            self.seek((self.pos() as f64 / b).round() as i64 as f64 * b);
        }
        self.want_rec.store(true, Relaxed);
        self.want_play.store(true, Relaxed);
    }
    pub fn stop_recording(&self) {
        self.want_rec.store(false, Relaxed);
    }
    pub fn wants_recording(&self) -> bool {
        self.want_rec.load(Relaxed)
    }
    pub fn seek(&self, to: f64) {
        self.seek.store(to.round().max(0.0) as i64, Relaxed);
        self.touched();
    }
    /// Samples per beat, and per bar.
    pub fn beat(&self) -> f64 {
        let (_, unit) = self.signature_now();
        self.rate.load(Relaxed) as f64 * 60.0 / self.bpm.load(Relaxed).max(1.0) as f64 * 4.0 / unit as f64
    }
    pub fn bar(&self) -> f64 {
        self.beat() * self.signature_now().0 as f64
    }
    pub fn signature_now(&self) -> (u32, u32) {
        SIGNATURES[self.signature.load(Relaxed) as usize % SIGNATURES.len()]
    }
    /// Changes the tempo. The box stays on its bars while nothing is recorded, and on its part of the music once there is.
    pub fn set_bpm(&self, bpm: f32) {
        let old = self.bpm.swap(bpm.clamp(30.0, 300.0), Relaxed);
        let k = old as f64 / self.bpm.load(Relaxed) as f64;
        if self.state() != State::Recording && self.end() == 0 {
            for v in [&self.loop_a, &self.loop_b] {
                v.store((v.load(Relaxed) as f64 * k).round() as i64, Relaxed);
            }
        }
        self.touched();
    }
    /// The end of the last thing on any track.
    pub fn end(&self) -> i64 {
        (0..TRACKS).filter_map(|t| self.clip(t)).map(|c| c.end()).max().unwrap_or(0)
    }

    // ---- the box on the ruler, and what can be done with it

    /// The box: what LOOP goes round, MIX saves and the tracks' menu works on.
    pub fn marked(&self) -> Option<(i64, i64)> {
        let (a, b) = (self.loop_a.load(Relaxed), self.loop_b.load(Relaxed));
        (b > a).then_some((a, b))
    }
    pub fn mark(&self, a: f64, b: f64) {
        self.loop_a.store(a.round().max(0.0) as i64, Relaxed);
        self.loop_b.store(b.round().max(0.0) as i64, Relaxed);
        self.touched();
    }
    pub fn unmark(&self) {
        self.loop_on.store(false, Relaxed);
        self.mark(0.0, 0.0);
    }
    /// What places on the timeline are rounded to; 0 when they aren't.
    pub fn grid(&self) -> f64 {
        if self.snap.load(Relaxed) { self.beat() } else { 0.0 }
    }
    pub fn edit(&self, t: usize, e: Edit) {
        self.job(Job::Edit(t, e));
    }
    /// Copies what is in the box, or all there is on the track without one.
    pub fn copy(&self, t: usize) {
        self.job(Job::Copy(t, self.marked()));
    }
    /// Puts what was copied on a track from the playhead on; on an empty one, guitar gets the amp `sound`.
    pub fn paste(&self, t: usize, sound: Sound) {
        self.job(Job::Paste(t, self.pos(), Box::new(sound)));
    }
    pub fn has_copy(&self) -> bool {
        self.copied.lock().unwrap().is_some()
    }

    // ---- a track's settings

    /// The app's settings as they are now.
    pub fn set_current(&self, s: Sound) {
        let mut c = self.current.lock().unwrap();
        if self.state() == State::Recording && !c.same(&s) {
            self.moved.store(true, Relaxed);
        }
        *c = s;
    }
    pub fn selected(&self) -> Option<usize> {
        let t = self.selected.load(Relaxed);
        (t < TRACKS).then_some(t)
    }
    /// Track `t`'s guitar goes through the app's amp from now on, which has just been given `sound`.
    pub fn select(&self, t: usize, sound: Sound) {
        *self.before.lock().unwrap() = self.clip(t).and_then(|c| c.sound.as_deref().cloned());
        *self.current.lock().unwrap() = sound;
        self.selected.store(t, Relaxed);
        self.touched();
    }
    /// Lets go of the selected track; with `keep` it takes the app's settings along. Returns whether they had changed.
    pub fn deselect(&self, keep: bool) -> bool {
        let t = self.selected.swap(NONE, Relaxed);
        self.touched();
        let before = self.before.lock().unwrap().take();
        let now = self.current.lock().unwrap().clone();
        if t >= TRACKS || !keep || self.clip(t).is_none_or(|c| c.dry.is_none()) || before.is_some_and(|b| b.same(&now)) {
            return false;
        }
        self.job(Job::Sound(t, Box::new(now)));
        true
    }
    /// The input track `t` records: 0 or 1.
    pub fn input_of(&self, t: usize) -> u32 {
        match self.tracks[t].input.load(Relaxed) {
            DEFAULT_INPUT => self.default_input.load(Relaxed),
            i => i.min(1),
        }
    }
    /// The input the amp listens to: the armed track's.
    pub fn live_input(&self) -> u32 {
        self.armed().map_or(self.default_input.load(Relaxed), |t| self.input_of(t))
    }
    pub fn mix(&self, f: Format) {
        self.mixing.store(true, Relaxed);
        self.touched();
        self.job(Job::Mix((f, self.marked())));
    }
    /// A track's gain to the left and right, with the fader, pan, mute and solo.
    fn gains(&self, t: usize, solo: bool) -> [f32; 2] {
        let c = &self.tracks[t];
        if c.mute.load(Relaxed) || (solo && !c.solo.load(Relaxed)) {
            return [0.0; 2];
        }
        let (g, p) = (level_gain(c.level.load(Relaxed)), c.pan.load(Relaxed));
        [g * (2.0 * (1.0 - p)).min(1.0), g * (2.0 * p).min(1.0)]
    }
    fn any_solo(&self) -> bool {
        self.tracks.iter().any(|t| t.solo.load(Relaxed))
    }

    fn job(&self, j: Job) {
        if let Some(tx) = &*self.jobs.lock().unwrap() {
            let _ = tx.send(j);
        }
    }
    pub fn load(&self, t: usize, path: PathBuf) {
        self.loading.fetch_add(1, Relaxed);
        self.job(Job::Load(t, path));
    }
    pub fn clear(&self, t: usize) {
        self.job(Job::Clear(t));
    }
    pub fn undo(&self) {
        self.job(Job::Undo);
    }
    /// Keeps the settings for next time.
    pub fn save(&self) {
        self.job(Job::Save);
    }
    /// Finishes whatever is being filed; for when the app closes.
    pub fn quit(&self) {
        self.stop();
        self.deselect(true);
        let tx = self.jobs.lock().unwrap().take();
        if let Some(tx) = tx {
            let _ = tx.send(Job::Quit);
        }
        // (asked twice, from two threads, when the window closes: whoever returns first ends the program, so both wait)
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while !self.closed.load(Acquire) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn set_clip(&self, t: usize, c: Option<Arc<Clip>>) {
        *self.tracks[t].clip.lock().unwrap() = c;
        self.tracks[t].version.fetch_add(1, Release);
        self.touched();
    }

    // ---- the project file

    fn read_settings(&self) {
        let Some(p) = std::fs::read_to_string(&self.project).ok().and_then(|t| serde_json::from_str::<Project>(&t).ok()) else { return };
        self.bpm.store(p.bpm.clamp(30.0, 300.0), Relaxed);
        self.signature.store(p.signature, Relaxed);
        self.metronome.store(p.metronome, Relaxed);
        self.metro_level.store(p.metro_level, Relaxed);
        self.count_in.store(p.count_in, Relaxed);
        self.sync_fx.store(p.sync_fx, Relaxed);
        self.loop_on.store(p.loop_on, Relaxed);
        self.loop_a.store(p.loop_a, Relaxed);
        self.loop_b.store(p.loop_b, Relaxed);
        self.snap.store(p.snap, Relaxed);
        self.rate.store(p.rate.max(8000), Relaxed);
        for (t, s) in self.tracks.iter().zip(&p.tracks) {
            t.armed.store(s.armed, Relaxed);
            t.mute.store(s.mute, Relaxed);
            t.solo.store(s.solo, Relaxed);
            t.mono.store(s.mono, Relaxed);
            t.level.store(s.level.clamp(0.0, 1.0), Relaxed);
            t.pan.store(s.pan.clamp(0.0, 1.0), Relaxed);
            t.input.store(s.input.unwrap_or(DEFAULT_INPUT), Relaxed);
        }
    }

    fn write_project(&self) {
        let tracks = (0..TRACKS)
            .map(|i| {
                let t = &self.tracks[i];
                let c = self.clip(i);
                TrackFile {
                    file: c.as_ref().and_then(|c| c.file.lock().unwrap().clone()),
                    start: c.as_ref().map_or(0, |c| c.start - c.lead.load(Relaxed)),
                    lead: c.as_ref().map(|c| c.lead.load(Relaxed)),
                    name: c.as_ref().map(|c| c.name.clone()),
                    edited: c.as_ref().is_some_and(|c| c.edited),
                    origin: c.as_ref().and_then(|c| c.origin.clone()),
                    armed: t.armed.load(Relaxed),
                    mute: t.mute.load(Relaxed),
                    solo: t.solo.load(Relaxed),
                    mono: t.mono.load(Relaxed),
                    level: t.level.load(Relaxed),
                    pan: t.pan.load(Relaxed),
                    input: Some(t.input.load(Relaxed)).filter(|i| *i != DEFAULT_INPUT),
                    sound: c.as_ref().and_then(|c| c.sound.as_deref().cloned()),
                    stale: c.as_ref().is_some_and(|c| c.stale),
                    one_off: c.as_ref().is_some_and(|c| c.one_off),
                }
            })
            .collect();
        let p = Project {
            rate: self.rate.load(Relaxed),
            bpm: self.bpm.load(Relaxed),
            signature: self.signature.load(Relaxed),
            metronome: self.metronome.load(Relaxed),
            metro_level: self.metro_level.load(Relaxed),
            count_in: self.count_in.load(Relaxed),
            sync_fx: self.sync_fx.load(Relaxed),
            loop_on: self.loop_on.load(Relaxed),
            loop_a: self.loop_a.load(Relaxed),
            loop_b: self.loop_b.load(Relaxed),
            snap: self.snap.load(Relaxed),
            tracks,
        };
        if let Some(d) = self.project.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // by way of a second file, so a crash can't leave half a project
        let tmp = self.project.with_extension("tmp");
        if serde_json::to_string_pretty(&p).is_ok_and(|t| std::fs::write(&tmp, t).is_ok()) {
            let _ = std::fs::rename(&tmp, &self.project);
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Project {
    rate: u32,
    bpm: f32,
    signature: u32,
    metronome: bool,
    metro_level: f32,
    count_in: bool,
    sync_fx: bool,
    loop_on: bool,
    loop_a: i64,
    loop_b: i64,
    snap: bool,
    tracks: Vec<TrackFile>,
}
impl Default for Project {
    fn default() -> Self {
        Project { rate: 48000, bpm: 120.0, signature: 0, metronome: false, metro_level: 0.6, count_in: true, sync_fx: false, loop_on: false, loop_a: 0, loop_b: 0, snap: false, tracks: Vec::new() }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct TrackFile {
    file: Option<PathBuf>,
    /// Where the file begins on the timeline, and how much silence there is in it before the clip does.
    start: i64,
    lead: Option<i64>,
    name: Option<String>,
    edited: bool,
    origin: Option<PathBuf>,
    armed: bool,
    mute: bool,
    solo: bool,
    mono: bool,
    level: f32,
    pan: f32,
    input: Option<u32>,
    sound: Option<Sound>,
    stale: bool,
    one_off: bool,
}
impl Default for TrackFile {
    fn default() -> Self {
        TrackFile { file: None, start: 0, lead: None, name: None, edited: false, origin: None, armed: false, mute: false, solo: false, mono: false, level: LEVEL_UNITY, pan: 0.5, input: None, sound: None, stale: false, one_off: false }
    }
}

// ------------------------------------------------------------------ the audio thread's side

/// Declick lengths, in samples: what fades in at a jump, and what rings on from before it.
const FADE_IN: u32 = 72;
const FADE_OUT: u32 = 240;
/// How long the amp's input takes to go from the guitar to a track and back.
const FEED: u32 = 96;

/// Plays the tracks and the click, and hands over what is recorded. One per running audio stream.
pub struct Deck {
    rec: Arc<Recorder>,
    clips: [Option<Arc<Clip>>; TRACKS],
    seen: [u32; TRACKS],
    gain: [[f32; 2]; TRACKS],
    smooth: f32,
    pos: i64,
    playing: bool,
    /// Samples of the count-in gone by and its length, while counting.
    counting: Option<(i64, i64)>,
    recording: bool,
    /// Where the next recorded frame goes, frames still to skip before the first, and still to come after the last.
    at: i64,
    skip: i64,
    tail: i64,
    take: usize,
    /// The loop a take was started in (a == b: none).
    lp: (i64, i64),
    fade_in: u32,
    /// Where it was before a jump or stop, what is left of that ringing out, and the length of it.
    ghost: (i64, u32, u32),
    ghost_skip: usize,
    /// The click's phase, its step, and what is left of it.
    click: (f32, f32, f32),
    click_decay: f32,
    dry: [f32; AMP_DELAY],
    dry_at: usize,
    /// `before` has run for the block `process` is about to get.
    begun: bool,
    /// The selected track playing through the amp, how far the amp's input has gone over to it from the guitar, and how far
    /// the amp's output has gone over to the track's level and pan.
    through: Option<usize>,
    feed: f32,
    strip: f32,
    /// Where the amp's input was before a loop came round, and what is left of the fade from there.
    feed_ghost: (i64, u32),
}

impl Deck {
    pub fn new(rec: Arc<Recorder>, fs: f64) -> Deck {
        let old = rec.rate.swap(fs as u32, Relaxed);
        if old != fs as u32 {
            for v in [&rec.pos, &rec.loop_a, &rec.loop_b] {
                v.store((v.load(Relaxed) as f64 * fs / old as f64).round() as i64, Relaxed);
            }
        }
        rec.stop();
        rec.state.store(0, Relaxed);
        Deck {
            clips: Default::default(),
            seen: [0; TRACKS],
            gain: [[0.0; 2]; TRACKS],
            smooth: 1.0 - (-1.0 / (fs as f32 * 0.005)).exp(),
            pos: rec.pos.load(Relaxed),
            playing: false,
            counting: None,
            recording: false,
            at: 0,
            skip: 0,
            tail: 0,
            take: 0,
            lp: (0, 0),
            fade_in: 0,
            ghost: (0, 0, 1),
            ghost_skip: usize::MAX,
            click: (0.0, 0.0, 0.0),
            click_decay: (-1.0 / (fs as f32 * 0.018)).exp(),
            dry: [0.0; AMP_DELAY],
            dry_at: 0,
            begun: false,
            through: None,
            feed: 0.0,
            strip: 0.0,
            feed_ghost: (0, 0),
            rec,
        }
    }

    fn jump(&mut self, to: i64) {
        self.ghost = (self.pos, FADE_IN, FADE_IN);
        self.ghost_skip = if self.recording { self.take } else { usize::MAX };
        self.fade_in = FADE_IN;
        self.pos = to;
    }

    fn finish_take(&mut self) {
        // what was played up to now is still on its way in
        self.recording = false;
        self.tail = self.rec_delay();
        if self.tail == 0 {
            self.rec.done.fetch_add(1, Release);
        }
    }

    fn rec_delay(&self) -> i64 {
        (self.rec.latency.load(Relaxed) as i64 + AMP_DELAY as i64 + self.rec.offset.load(Relaxed)).max(0)
    }

    /// Takes up the dock's orders at the start of a block.
    fn begin(&mut self) {
        let rec = self.rec.clone();
        for t in 0..TRACKS {
            let v = rec.tracks[t].version.load(Acquire);
            if v != self.seen[t] {
                // (the worker keeps every clip until nobody else has it, so nothing is freed here)
                if let Ok(c) = rec.tracks[t].clip.try_lock() {
                    self.clips[t] = c.clone();
                    self.seen[t] = v;
                }
            }
        }
        let beat = rec.beat();
        let beats = rec.signature_now().0 as i64;

        // ---- what the dock asked for
        let (want_play, want_rec) = (rec.want_play.load(Relaxed), rec.want_rec.load(Relaxed));
        let filing = self.tail > 0 || rec.done.load(Relaxed) != rec.filed.load(Relaxed);
        if !self.recording && self.counting.is_none() {
            let s = rec.seek.swap(i64::MIN, Relaxed);
            if s != i64::MIN {
                if self.playing { self.jump(s) } else { self.pos = s }
            }
        }
        if want_play && !self.playing && self.counting.is_none() && !(want_rec && filing) {
            if want_rec && rec.count_in.load(Relaxed) {
                self.counting = Some((0, (beat * beats as f64).round() as i64));
            } else {
                self.playing = true;
                self.fade_in = FADE_IN;
            }
        }
        if !want_play && (self.playing || self.counting.is_some()) {
            if self.playing {
                self.ghost = (self.pos, FADE_OUT, FADE_OUT);
                self.ghost_skip = if self.recording { self.take } else { usize::MAX };
            }
            if self.recording {
                self.finish_take();
            }
            (self.playing, self.counting) = (false, None);
        }
        if self.recording && !want_rec {
            self.finish_take();
        }
    }

    fn the_loop(&self) -> (i64, i64) {
        let lp = (self.rec.loop_a.load(Relaxed), self.rec.loop_b.load(Relaxed));
        if !self.rec.loop_on.load(Relaxed) || lp.1 - lp.0 < self.rec.rate.load(Relaxed) as i64 / 20 { (0, 0) } else { lp }
    }

    /// Whether the amp is playing a track rather than the guitar.
    pub fn reamping(&self) -> bool {
        self.through.is_some()
    }

    /// Before the amp: while the selected track plays, `input` becomes its dry guitar in place of the live one. It is taken
    /// as much ahead as the amp is behind, so the track stays in time with the others.
    pub fn before(&mut self, input: &mut [f32]) {
        self.begin();
        self.begun = true;
        let t = self.rec.selected.load(Relaxed);
        let has = t < TRACKS && self.clips[t].as_ref().is_some_and(|c| c.dry.is_some());
        let on = has && self.playing && !self.recording && !self.rec.want_rec.load(Relaxed);
        self.through = on.then_some(t);
        if !on && self.feed == 0.0 {
            return;
        }
        // (never the last one to hold the clip: the worker keeps it while anyone else does)
        let Some(clip) = self.clips.get(t).cloned().flatten().filter(|c| c.dry.is_some()) else {
            self.feed = 0.0;
            return;
        };
        let Some(dry) = &clip.dry else { return };
        let at = |p: i64| usize::try_from(p - clip.start).ok().and_then(|i| dry.get(i)).copied().unwrap_or(0.0);
        let lp = self.the_loop();
        let mut p = self.pos;
        for x in input {
            self.feed = (self.feed + if on { 1.0 } else { -1.0 } / FEED as f32).clamp(0.0, 1.0);
            let mut q = p + AMP_DELAY as i64;
            if lp.1 > lp.0 && p < lp.1 && q >= lp.1 {
                if q == lp.1 {
                    self.feed_ghost = (q, FADE_IN);
                }
                q -= lp.1 - lp.0;
            }
            let mut v = at(q);
            if self.feed_ghost.1 > 0 {
                let w = self.feed_ghost.1 as f32 / FADE_IN as f32;
                v = v * (1.0 - w) + at(self.feed_ghost.0) * w;
                self.feed_ghost = (self.feed_ghost.0 + 1, self.feed_ghost.1 - 1);
            }
            *x = *x * (1.0 - self.feed) + v * self.feed;
            p += 1;
            if lp.1 > lp.0 && p == lp.1 {
                p = lp.0;
            }
        }
    }

    /// `dry` is the guitar, `l` and `r` the amp's output on entry and the mix with the tracks and the click on return.
    pub fn process(&mut self, dry: &[f32], l: &mut [f32], r: &mut [f32]) {
        if !std::mem::take(&mut self.begun) {
            self.begin();
        }
        let rec = self.rec.clone();
        let fs = rec.rate.load(Relaxed) as f64;
        let beat = rec.beat();
        let beats = rec.signature_now().0 as i64;
        let max = MAX_SECONDS * fs as i64;
        let want_rec = rec.want_rec.load(Relaxed);
        let filing = self.tail > 0 || rec.done.load(Relaxed) != rec.filed.load(Relaxed);
        let metro = rec.metronome.load(Relaxed);
        let metro_gain = 0.5 * rec.metro_level.load(Relaxed).powi(2);
        let solo = rec.any_solo();
        let target: [[f32; 2]; TRACKS] = std::array::from_fn(|t| rec.gains(t, solo));
        let mono: [bool; TRACKS] = std::array::from_fn(|t| rec.tracks[t].mono.load(Relaxed));
        let lp = self.the_loop();
        let strip = rec.selected.load(Relaxed).min(TRACKS - 1);
        let mut peak = [0.0f32; TRACKS];

        for i in 0..l.len() {
            // the count-in: its own bar of clicks, then the tape rolls
            if let Some((c, n)) = self.counting {
                if c >= n {
                    self.counting = None;
                    self.playing = true;
                    self.fade_in = FADE_IN;
                } else {
                    self.tick(c, beat, beats, fs);
                    self.counting = Some((c + 1, n));
                }
            }
            if self.playing && want_rec && !self.recording && !filing && self.tail == 0 {
                if let Some(t) = rec.armed() {
                    self.recording = true;
                    self.take = t;
                    (self.at, self.skip, self.lp) = (self.pos, self.rec_delay(), lp);
                    rec.take_track.store(t, Relaxed);
                    rec.take_a.store(lp.0, Relaxed);
                    rec.take_b.store(lp.1, Relaxed);
                }
            }
            // a take keeps the loop it was started in
            let looped = if self.recording { self.lp } else { lp };

            // ---- record: the dry guitar is held back to line up with the amp's output
            let d = std::mem::replace(&mut self.dry[self.dry_at], dry[i]);
            self.dry_at = (self.dry_at + 1) % AMP_DELAY;
            if self.recording || self.tail > 0 {
                if self.skip > 0 {
                    self.skip -= 1;
                } else {
                    if !rec.ring.push([d, l[i], r[i]], self.at as u32) {
                        rec.lost.fetch_add(1, Relaxed);
                    }
                    self.at += 1;
                    if self.lp.1 > self.lp.0 && self.at == self.lp.1 {
                        self.at = self.lp.0;
                    }
                }
                if !self.recording {
                    self.tail -= 1;
                    if self.tail == 0 {
                        rec.done.fetch_add(1, Release);
                    }
                }
            }

            // ---- the amp playing the selected track: at the track's level and place
            let to = if self.through.is_some() { 1.0 } else { 0.0 };
            if to != self.strip {
                self.strip += (to - self.strip) * self.smooth * 0.3;
                if (to - self.strip).abs() < 1e-4 {
                    self.strip = to;
                }
            }
            if self.strip > 0.0 {
                let (x, y) = Self::mix((l[i], r[i]), mono[strip], self.gain[strip]);
                l[i] += self.strip * (x - l[i]);
                r[i] += self.strip * (y - r[i]);
                peak[strip] = peak[strip].max(x.abs().max(y.abs()) * self.strip);
            }

            // ---- play
            let (mut a, mut b) = (0.0f32, 0.0f32);
            // what was playing before a jump or a stop rings out
            if self.ghost.1 > 0 {
                self.ghost.1 -= 1;
                let w = self.ghost.1 as f32 / self.ghost.2 as f32;
                for t in (0..TRACKS).filter(|&t| t != self.ghost_skip && self.through != Some(t)) {
                    if let Some(c) = &self.clips[t] {
                        let (x, y) = Self::mix(c.at(self.ghost.0), mono[t], self.gain[t]);
                        (a, b) = (a + w * x, b + w * y);
                    }
                }
                self.ghost.0 += 1;
            }
            if self.playing {
                if metro {
                    self.tick(self.pos, beat, beats, fs);
                }
                if self.fade_in > 0 {
                    self.fade_in -= 1;
                }
                let w = 1.0 - self.fade_in as f32 / FADE_IN as f32;
                for t in 0..TRACKS {
                    if (self.recording && t == self.take) || self.through == Some(t) {
                        continue;
                    }
                    if let Some(c) = &self.clips[t] {
                        let (x, y) = Self::mix(c.at(self.pos), mono[t], self.gain[t]);
                        (a, b) = (a + w * x, b + w * y);
                        peak[t] = peak[t].max(x.abs().max(y.abs()));
                    }
                }
                self.pos += 1;
                if looped.1 > looped.0 && self.pos == looped.1 {
                    self.jump(looped.0);
                }
                if self.pos >= max {
                    rec.stop();
                }
            }
            for (g, t) in self.gain.iter_mut().zip(&target) {
                g[0] += self.smooth * (t[0] - g[0]);
                g[1] += self.smooth * (t[1] - g[1]);
            }
            if self.click.2 > 1e-4 {
                let c = self.click.0.sin() * self.click.2 * metro_gain;
                self.click.0 += self.click.1;
                self.click.2 *= self.click_decay;
                (a, b) = (a + c, b + c);
            }
            if a != 0.0 || b != 0.0 {
                l[i] = soft(l[i] + a);
                r[i] = soft(r[i] + b);
            }
        }

        for (t, p) in peak.into_iter().enumerate() {
            let m = &rec.tracks[t].peak;
            m.store(p.max(m.load(Relaxed) * 0.9), Relaxed);
        }
        rec.pos.store(self.pos, Relaxed);
        rec.count.store(self.counting.map_or(0, |(c, n)| ((n - c) as f64 / beat).ceil() as u32), Relaxed);
        rec.state.store(if self.recording { 3 } else if self.playing { 2 } else if self.counting.is_some() { 1 } else { 0 }, Relaxed);
    }

    /// Starts a click if a beat falls on this sample.
    fn tick(&mut self, at: i64, beat: f64, beats: i64, fs: f64) {
        let k = (at as f64 / beat).floor();
        // the first whole sample at or after the beat
        let k = if (k + 1.0) * beat - at as f64 <= 0.0 { k + 1.0 } else { k };
        if (k * beat).ceil() as i64 == at {
            let hz = if (k as i64).rem_euclid(beats) == 0 { 1760.0 } else { 1175.0 };
            self.click = (0.0, (std::f64::consts::TAU * hz / fs) as f32, 1.0);
        }
    }

    #[inline]
    fn mix((x, y): (f32, f32), mono: bool, g: [f32; 2]) -> (f32, f32) {
        if mono {
            let m = 0.5 * (x + y);
            (m * g[0], m * g[1])
        } else {
            (x * g[0], y * g[1])
        }
    }
}

impl Drop for Deck {
    /// The audio stopped, perhaps in the middle of a take: what there is of it is kept.
    fn drop(&mut self) {
        if self.recording || self.tail > 0 {
            self.rec.done.fetch_add(1, Release);
        }
        self.rec.stop();
        self.rec.state.store(0, Relaxed);
    }
}

/// Transparent below 0.8, then rounds off towards 1 (as the amp's own output stage does).
#[inline]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()) }
}

// ------------------------------------------------------------------ the worker's side

struct Worker<'a> {
    rec: &'a Recorder,
    /// What tracks held before each change.
    undo: Vec<(usize, Option<Arc<Clip>>)>,
    /// Clips the audio thread may still hold.
    old: Vec<Arc<Clip>>,
    /// The take coming in, and whether a whole pass round the loop has been kept.
    pass: Pass,
    whole: bool,
    kept: Option<usize>,
    /// Takes being played through new settings, each with what stops it; finished work comes back through `out`.
    renders: [Option<Arc<AtomicBool>>; TRACKS],
    out: (Sender<Finished>, Receiver<Finished>),
    /// A mix asked for, waiting for those; one being made.
    mix: Option<Order>,
    mixing: bool,
    /// Which sound is in each take's file, so that undoing new settings can put the old one back.
    on_disk: HashMap<PathBuf, Weak<Vec<f32>>>,
    progress: [Arc<AtomicU32>; TRACKS],
    /// The tracks whose render is something being pasted.
    pasting: [bool; TRACKS],
}

enum Finished {
    /// A track, the clip it was made for, and its sound.
    Render(usize, Arc<Clip>, Result<(Vec<f32>, Vec<f32>), String>),
    /// The file, how far the mix had to be turned down, in dB, and its length in seconds; and whether it is of the box only.
    Mix(Result<(PathBuf, f32, f64), String>, bool),
    /// A track, what was on it, where the guitar goes, the guitar, its amp, and how it sounds.
    Paste(usize, Option<Arc<Clip>>, i64, Arc<Vec<f32>>, Arc<Sound>, Result<(Vec<f32>, Vec<f32>), String>),
}

fn worker(rec: &Recorder, rx: Receiver<Job>) {
    let mut w = Worker {
        rec,
        undo: Vec::new(),
        old: Vec::new(),
        pass: Pass::default(),
        whole: false,
        kept: None,
        renders: Default::default(),
        out: std::sync::mpsc::channel(),
        mix: None,
        mixing: false,
        on_disk: HashMap::new(),
        progress: Default::default(),
        pasting: [false; TRACKS],
    };
    w.restore();
    loop {
        let job = rx.recv_timeout(Duration::from_millis(20));
        w.collect();
        match job {
            Ok(Job::Load(t, p)) => {
                w.load(t, &p);
                rec.loading.fetch_sub(1, Relaxed);
                rec.touched();
            }
            Ok(Job::Clear(t)) => {
                if rec.taking() != Some(t) {
                    w.put(t, None);
                    rec.write_project();
                }
            }
            Ok(Job::Undo) => w.take_back(),
            Ok(Job::Save) => rec.write_project(),
            Ok(Job::Sound(t, s)) => w.retune(t, *s),
            Ok(Job::Mix(f)) => w.mix = Some(f),
            Ok(Job::Edit(t, e)) => w.edit(t, e),
            Ok(Job::Copy(t, part)) => w.copy(t, part),
            Ok(Job::Paste(t, at, s)) => w.paste(t, at, *s),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Job::Quit) | Err(_) => {
                // the last frames of a take that was stopped by closing
                for _ in 0..25 {
                    if rec.state() != State::Recording && rec.done.load(Relaxed) == rec.filed.load(Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                    w.collect();
                }
                // (and what was still on its way in when it stopped)
                std::thread::sleep(Duration::from_millis(60));
                w.collect();
                if !w.pass.l.is_empty() {
                    w.finish(rec.done.load(Relaxed));
                }
                // a mix in progress is finished; takes still being played through new settings start again next time
                for _ in 0..1500 {
                    if !w.mixing && !w.pasting.contains(&true) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                    w.finished();
                }
                rec.write_project();
                rec.closed.store(true, Release);
                return;
            }
        }
        w.finished();
        w.conform();
        w.start_mix();
        w.old.retain(|c| Arc::strong_count(c) > 1);
    }
}

impl Worker<'_> {
    /// Brings the tracks to the rate the audio now runs at.
    fn conform(&mut self) {
        let rate = self.rec.rate.load(Relaxed);
        for t in 0..TRACKS {
            let Some(c) = self.rec.clip(t).filter(|c| c.rate != rate) else { continue };
            let fit = |v: &Arc<Vec<f32>>| resample(v, c.rate, rate);
            let k = rate as f64 / c.rate as f64;
            let mut n = Clip::new(c.name.clone(), (c.start as f64 * k).round() as i64, rate, fit(&c.l), c.r.as_ref().map(fit), c.dry.as_ref().map(fit)).with_sound(c.sound.clone(), c.one_off);
            n.stale = c.stale;
            (n.edited, n.origin) = (c.edited, c.origin.clone());
            n.lead.store((c.lead.load(Relaxed) as f64 * k).round() as i64, Relaxed);
            // (the file has the same take, if at another rate)
            if let Some(p) = &*c.file.lock().unwrap() {
                self.on_disk.insert(p.clone(), Arc::downgrade(&n.l));
                if let Some(d) = &n.dry {
                    self.on_disk.insert(dry_path(p), Arc::downgrade(d));
                }
            }
            *n.file.lock().unwrap() = c.file.lock().unwrap().clone();
            self.swap(t, Some(Arc::new(n)));
        }
        // (undo steps at the old rate are gone with it)
        if self.undo.iter().any(|(_, c)| c.as_ref().is_some_and(|c| c.rate != rate)) {
            self.old.extend(self.undo.drain(..).filter_map(|(_, c)| c));
            self.rec.undo_left.store(0, Relaxed);
        }
    }

    fn put(&mut self, t: usize, c: Option<Arc<Clip>>) {
        let was = self.rec.clip(t);
        if was.is_none() && c.is_none() {
            return;
        }
        self.remember(t, was);
        self.swap(t, c);
    }

    fn swap(&mut self, t: usize, c: Option<Arc<Clip>>) {
        if let Some(o) = self.rec.clip(t) {
            self.old.push(o);
        }
        let stale = c.as_ref().filter(|c| c.stale).cloned();
        self.rec.set_clip(t, c);
        // what was on its way for the old clip is of no use to this one
        if let Some(stop) = self.renders[t].take() {
            stop.store(true, Relaxed);
        }
        self.pasting[t] = false;
        self.rec.tracks[t].rendering.store(0, Relaxed);
        if let Some(c) = stale {
            self.render(t, c);
        }
    }

    /// New settings for the take on a track.
    fn retune(&mut self, t: usize, s: Sound) {
        let Some(c) = self.rec.clip(t).filter(|c| c.dry.is_some()) else { return };
        self.put(t, Some(Arc::new(c.retuned(s))));
        self.rec.write_project();
    }

    /// A change to the clip on a track.
    fn edit(&mut self, t: usize, e: Edit) {
        if self.busy(t) {
            return;
        }
        let Some(c) = self.rec.clip(t) else { return };
        let outside = |a: i64, b: i64| b <= c.start || a >= c.end();
        let new = match e {
            Edit::Move(to) => {
                if to == c.start {
                    return;
                }
                Some(c.moved(to.max(0)))
            }
            Edit::Trim(a, b) | Edit::Delete(a, b) | Edit::Loop(a, b, _) if outside(a, b) => return self.rec.say(format!("There is nothing of track {} inside the box", t + 1)),
            Edit::Trim(a, b) => c.trimmed(a, b),
            Edit::Delete(a, b) => c.without(a, b),
            Edit::Loop(a, b, n) if b + (b - a) * (n - 1) > MAX_SECONDS * c.rate as i64 => return self.rec.say("That would make the track longer than half an hour"),
            Edit::Loop(a, b, n) => Some(c.looped(a, b, n)),
        };
        let done = match e {
            Edit::Move(_) => None,
            Edit::Trim(..) => Some(format!("Track {} trimmed to the box", t + 1)),
            Edit::Delete(..) => Some(format!("Deleted from track {}: UNDO brings it back", t + 1)),
            Edit::Loop(a, b, n) => Some(format!("Track {}: {} times in a row, {} in all", t + 1, n, clock((b - a) as f64 * n as f64 / c.rate as f64))),
        };
        self.change(t, new, done);
    }

    /// A changed clip goes on its track and to disk.
    fn change(&mut self, t: usize, c: Option<Clip>, done: Option<String>) {
        let c = c.map(Arc::new);
        self.put(t, c.clone());
        let saved = c.map_or(Ok(()), |c| self.file(&c, t));
        self.rec.write_project();
        match (saved, done) {
            (Err(e), _) => self.rec.say(format!("Track {} is changed, but couldn't be saved: {e}", t + 1)),
            (_, Some(s)) => self.rec.say(s),
            _ => {}
        }
    }

    /// Whether a track can't be changed just now.
    fn busy(&self, t: usize) -> bool {
        let why = if self.rec.taking() == Some(t) {
            "recording: stop first"
        } else if self.renders[t].is_some() {
            "still being saved with its new sound: try again in a moment"
        } else {
            return false;
        };
        self.rec.say(format!("Track {} is {why}", t + 1));
        true
    }

    fn copy(&mut self, t: usize, part: Option<(i64, i64)>) {
        let Some(c) = self.rec.clip(t) else { return };
        let (a, b) = part.unwrap_or((c.start, c.end()));
        if b <= c.start || a >= c.end() {
            return self.rec.say(format!("There is nothing of track {} inside the box", t + 1));
        }
        let take = |v: &Arc<Vec<f32>>| (a..b).map(|p| usize::try_from(p - c.start).ok().and_then(|i| v.get(i)).copied().unwrap_or(0.0)).collect::<Vec<f32>>();
        let dry = c.dry.as_ref().map(take);
        let (l, r) = if dry.is_some() { (Vec::new(), None) } else { (take(&c.l), c.r.as_ref().map(take)) };
        let what = if dry.is_some() { format!("of raw guitar from track {}", t + 1) } else { format!("of {}", c.name) };
        *self.rec.copied.lock().unwrap() = Some(Arc::new(Copied { name: c.name.clone(), rate: c.rate, l, r, dry }));
        self.rec.say(format!("Copied {} {what}", clock((b - a) as f64 / c.rate as f64)));
    }

    fn paste(&mut self, t: usize, at: i64, sound: Sound) {
        if self.busy(t) {
            return;
        }
        let Some(p) = self.rec.copied.lock().unwrap().clone() else { return };
        let rate = self.rec.rate.load(Relaxed);
        let fit = |v: &Vec<f32>| if p.rate == rate { v.clone() } else { resample(v, p.rate, rate) };
        let base = self.rec.clip(t);
        if at + p.dry.as_ref().unwrap_or(&p.l).len() as i64 > MAX_SECONDS * rate as i64 {
            return self.rec.say("That would make the track longer than half an hour");
        }
        let Some(dry) = &p.dry else {
            // a loaded file's sound, as it is
            let (l, r) = (fit(&p.l), p.r.as_ref().map(fit));
            let c = match base {
                Some(c) if c.dry.is_some() => return self.rec.say(format!("{} has no raw guitar in it, so it can't go on a guitar track: paste it on an empty one", p.name)),
                Some(c) => c.pasted(at, &l, r.as_deref(), None),
                None => Clip::new(p.name.clone(), at, rate, l, r, None).as_new(),
            };
            return self.change(t, Some(c), Some(format!("Pasted on track {}", t + 1)));
        };
        if base.as_ref().is_some_and(|c| c.dry.is_none()) {
            return self.rec.say(format!("Track {} is a file you loaded, without an amp: paste the guitar on an empty track or a guitar track", t + 1));
        }
        // guitar: through the track's amp, or on an empty track (or one whose settings aren't known) the one in the app
        let sound = base.as_ref().and_then(|c| c.sound.clone()).unwrap_or_else(|| Arc::new(sound));
        let dry = Arc::new(fit(dry));
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(1));
        self.renders[t] = Some(stop.clone());
        self.pasting[t] = true;
        self.progress[t] = progress.clone();
        self.rec.tracks[t].rendering.store(1, Relaxed);
        self.rec.touched();
        let tx = self.out.0.clone();
        let _ = std::thread::Builder::new().name("foundry paste".into()).spawn(move || {
            if let Some(r) = play_through(&dry, rate, &sound, &stop, &progress) {
                let _ = tx.send(Finished::Paste(t, base, at, dry, sound, r));
            }
        });
    }

    fn pasted(&mut self, t: usize, base: Option<Arc<Clip>>, at: i64, dry: Arc<Vec<f32>>, sound: Arc<Sound>, r: Result<(Vec<f32>, Vec<f32>), String>) {
        let (l, r) = match r {
            Ok(v) => v,
            Err(e) => {
                self.renders[t] = None;
                self.pasting[t] = false;
                self.rec.tracks[t].rendering.store(0, Relaxed);
                return self.rec.say(format!("Nothing was pasted on track {}: {e}", t + 1));
            }
        };
        let said = format!("Pasted on track {} through {}", t + 1, sound.amp());
        let c = match &base {
            Some(c) => c.pasted(at, &l, Some(&r), Some(&dry)),
            None => Clip::new(format!("Take on track {}", t + 1), at, self.rec.rate.load(Relaxed), l, Some(r), Some(dry.to_vec())).with_sound(Some(sound), false).as_new(),
        };
        self.change(t, Some(c), Some(said));
    }

    /// Plays a take through its settings, on a thread of its own.
    fn render(&mut self, t: usize, c: Arc<Clip>) {
        let (Some(dry), Some(sound)) = (c.dry.clone(), c.sound.clone()) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.renders[t] = Some(stop.clone());
        self.rec.tracks[t].rendering.store(1, Relaxed);
        let tx = self.out.0.clone();
        let progress = Arc::new(AtomicU32::new(1));
        // (the worker passes this on to the track, so a render that was stopped can't touch it)
        self.progress[t] = progress.clone();
        let _ = std::thread::Builder::new().name("foundry render".into()).spawn(move || {
            if let Some(r) = play_through(&dry, c.rate, &sound, &stop, &progress) {
                let _ = tx.send(Finished::Render(t, c, r));
            }
        });
    }

    fn finished(&mut self) {
        for t in 0..TRACKS {
            if self.renders[t].is_some() {
                let p = self.progress[t].load(Relaxed);
                if self.rec.tracks[t].rendering.swap(p, Relaxed) != p {
                    self.rec.touched();
                }
            }
        }
        while let Ok(f) = self.out.1.try_recv() {
            match f {
                Finished::Render(t, c, r) => {
                    // (another take or other settings since: this one isn't wanted any more)
                    if self.rec.clip(t).is_some_and(|now| Arc::ptr_eq(&now, &c)) {
                        self.rendered(t, &c, r);
                    }
                }
                Finished::Paste(t, base, at, dry, sound, r) => {
                    let now = self.rec.clip(t);
                    let same = match (&now, &base) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (a, b) => a.is_none() && b.is_none(),
                    };
                    if same && self.pasting[t] {
                        self.pasted(t, base, at, dry, sound, r);
                    }
                }
                Finished::Mix(r, part) => {
                    self.mixing = false;
                    self.rec.mixing.store(false, Relaxed);
                    self.rec.say(match r {
                        Ok((p, db, s)) => {
                            let what = if part { "the box" } else { "the whole song" };
                            let down = if db < -0.05 { format!(", turned down {:.1} dB so it doesn't clip", -db) } else { String::new() };
                            format!("Mix of {what} saved in the Mixes folder: {} ({}{down})", file_name(&p), clock(s))
                        }
                        Err(e) => format!("No mix: {e}"),
                    });
                }
            }
        }
    }

    fn rendered(&mut self, t: usize, c: &Arc<Clip>, r: Result<(Vec<f32>, Vec<f32>), String>) {
        let (l, r) = match r {
            Ok(v) => v,
            Err(e) => {
                // it stays as it sounds now
                self.renders[t] = None;
                self.rec.tracks[t].rendering.store(0, Relaxed);
                return self.rec.say(format!("Track {} keeps its old sound: {e}", t + 1));
            }
        };
        let mut n = Clip::new(c.name.clone(), c.start, c.rate, l, Some(r), None);
        (n.dry, n.sound) = (c.dry.clone(), c.sound.clone());
        // A sound that can't be made again keeps its file, and this one gets its own; otherwise it takes the file over.
        if !c.one_off || c.edited {
            *n.file.lock().unwrap() = c.file.lock().unwrap().clone();
            n.lead.store(c.lead.load(Relaxed), Relaxed);
            (n.edited, n.origin) = (c.edited, c.origin.clone());
        }
        let n = Arc::new(n);
        self.swap(t, Some(n.clone()));
        match self.file(&n, t) {
            Ok(()) => self.rec.say(format!("Track {} is saved with its new sound", t + 1)),
            Err(e) => self.rec.say(format!("Track {} has its new sound, but it couldn't be saved: {e}", t + 1)),
        }
        self.rec.write_project();
    }

    /// Starts the mix that was asked for, once every track sounds as it should.
    fn start_mix(&mut self) {
        if self.mixing || self.mix.is_none() || self.renders.iter().any(|r| r.is_some()) {
            return;
        }
        let Some(f) = self.mix.take() else { return };
        let solo = self.rec.any_solo();
        let parts: Vec<Part> = (0..TRACKS)
            .filter_map(|t| Some((self.rec.clip(t)?, self.rec.gains(t, solo), self.rec.tracks[t].mono.load(Relaxed))))
            .filter(|p| p.1 != [0.0; 2])
            .collect();
        let (dir, rate, tx) = (self.rec.dir.join("Mixes"), self.rec.rate.load(Relaxed), self.out.0.clone());
        self.mixing = true;
        let _ = std::thread::Builder::new().name("foundry mix".into()).spawn(move || {
            let _ = tx.send(Finished::Mix(mix_down(&parts, rate, &dir, f), f.1.is_some()));
        });
    }

    fn remember(&mut self, t: usize, c: Option<Arc<Clip>>) {
        self.undo.push((t, c));
        let size = |u: &[(usize, Option<Arc<Clip>>)]| u.iter().filter_map(|(_, c)| c.as_ref()).map(|c| c.samples()).sum::<usize>();
        while self.undo.len() > 1 && (self.undo.len() > UNDO_STEPS || size(&self.undo) > UNDO_SAMPLES) {
            let (_, c) = self.undo.remove(0);
            self.old.extend(c);
        }
        self.rec.undo_left.store(self.undo.len(), Relaxed);
    }

    fn take_back(&mut self) {
        if self.rec.state() == State::Recording {
            return;
        }
        if let Some(t) = self.pasting.iter().position(|p| *p) {
            // (it isn't there yet: that is what there is to take back)
            if let Some(stop) = self.renders[t].take() {
                stop.store(true, Relaxed);
            }
            self.pasting[t] = false;
            self.rec.tracks[t].rendering.store(0, Relaxed);
            return self.rec.say("Paste cancelled");
        }
        let Some((t, c)) = self.undo.pop() else { return };
        self.rec.undo_left.store(self.undo.len(), Relaxed);
        self.swap(t, c.clone());
        let saved = c.map_or(Ok(()), |c| self.file(&c, t));
        self.rec.write_project();
        if let Err(e) = saved {
            return self.rec.say(format!("Track {} is back to how it was, but couldn't be saved: {e}", t + 1));
        }
        self.rec.say(format!("Track {} is back to how it was", t + 1));
    }

    /// Moves recorded frames into the take; files a pass whenever the loop comes round, and the take when it is done.
    fn collect(&mut self) {
        let done = self.rec.done.load(Acquire);
        let mut got = false;
        while let Some((f, at)) = self.rec.ring.pop() {
            got = true;
            let at = at as i64;
            if !self.pass.l.is_empty() && at != self.pass.start + self.pass.l.len() as i64 {
                self.end_pass(false);
            }
            if self.pass.l.is_empty() {
                self.pass.start = at;
                *self.rec.live.lock().unwrap() = (at, Vec::new());
            }
            self.pass.dry.push(f[0]);
            self.pass.l.push(f[1]);
            self.pass.r.push(f[2]);
        }
        if got {
            let mut live = self.rec.live.lock().unwrap();
            let n = self.pass.l.len();
            let from = live.1.len().saturating_sub(1) * PEAK;
            live.1.truncate(from / PEAK);
            for k in (from..n).step_by(PEAK) {
                let m = (k..(k + PEAK).min(n)).fold(0.0f32, |m, i| m.max(self.pass.l[i].abs()).max(self.pass.r[i].abs()));
                live.1.push(m);
            }
            drop(live);
            self.rec.touched();
        }
        if done != self.rec.filed.load(Relaxed) && self.rec.ring.r.load(Relaxed) == self.rec.ring.w.load(Acquire) {
            self.finish(done);
        }
    }

    /// The pass just recorded goes onto its track.
    fn end_pass(&mut self, last: bool) {
        let pass = std::mem::take(&mut self.pass);
        self.rec.live.lock().unwrap().1.clear();
        let (a, b) = (self.rec.take_a.load(Relaxed), self.rec.take_b.load(Relaxed));
        let rate = self.rec.rate.load(Relaxed);
        let looped = b > a;
        let full = looped && pass.start == a && pass.l.len() as i64 == b - a;
        // stopping part way into the next time round keeps the last whole one
        if pass.l.len() < 64 || (last && looped && self.whole && !full) {
            return;
        }
        self.whole |= full;
        let t = self.rec.take_track.load(Relaxed);
        let old = self.rec.clip(t);
        let sound = self.rec.current.lock().unwrap().clone();
        let moved = self.rec.moved.swap(false, Relaxed);
        // part of the old take is still there, with the sound it had
        let mixed = old.as_ref().is_some_and(|c| c.one_off || c.dry.is_none() || c.sound.as_ref().is_none_or(|s| !s.same(&sound)));
        let sound = (!sound.state.is_empty()).then(|| Arc::new(sound));
        let c = overdub(old.as_deref(), &pass, format!("Take on track {}", t + 1), rate).with_sound(sound, moved || mixed);
        self.put(t, Some(Arc::new(c)));
        self.kept = Some(t);
    }

    fn finish(&mut self, done: u32) {
        self.end_pass(true);
        self.whole = false;
        // the next take can start; its frames wait in the ring while this one goes to disk
        self.rec.filed.store(done, Release);
        let lost = self.rec.lost.swap(0, Relaxed);
        if let Some(t) = self.kept.take() {
            if let Some(c) = self.rec.clip(t) {
                match self.file(&c, t) {
                    Err(e) => self.rec.say(format!("The take is on track {} but couldn't be saved: {e}", t + 1)),
                    Ok(()) if lost > 0 => self.rec.say(format!("The computer fell behind: {lost} samples of the take are missing")),
                    Ok(()) => self.rec.say(format!("Take saved on track {}", t + 1)),
                }
            }
            self.rec.write_project();
        }
        self.rec.touched();
    }

    /// Saves a clip (unless it has been): the amp's sound and the dry guitar, both from the start of the timeline so they
    /// line up in any other program. Nothing recorded is ever deleted from disk: a changed clip gets a file of its own, which
    /// later changes to it (and undoing them) go on using.
    fn file(&mut self, c: &Clip, t: usize) -> Result<(), String> {
        let has = c.file.lock().unwrap().clone();
        let (path, fresh) = match has {
            Some(p) => (p, false),
            None => (self.new_file(c, t)?, true),
        };
        if fresh {
            c.lead.store(c.start, Relaxed);
        } else if c.dry.is_none() && !c.edited {
            // a file that was loaded is never written to, only the recorder's own
            return Ok(());
        }
        let lead = c.lead.load(Relaxed);
        let there = |disk: &HashMap<PathBuf, Weak<Vec<f32>>>, p: &Path, v: &Arc<Vec<f32>>| !fresh && disk.get(p).is_none_or(|l| l.ptr_eq(&Arc::downgrade(v)));
        if let Some(d) = &c.dry {
            let p = dry_path(&path);
            if (fresh || c.edited) && !there(&self.on_disk, &p, d) {
                std::fs::create_dir_all(p.parent().unwrap_or(&self.rec.dir)).map_err(|e| e.to_string())?;
                write_wav(&p, c.rate, lead, d, None)?;
                self.on_disk.insert(p, Arc::downgrade(d));
            }
        }
        if !there(&self.on_disk, &path, &c.l) {
            write_wav(&path, c.rate, lead, &c.l, c.r.as_ref().map(|r| &r[..]))?;
            self.on_disk.insert(path.clone(), Arc::downgrade(&c.l));
        }
        *c.file.lock().unwrap() = Some(path);
        Ok(())
    }

    /// A name for a clip that has no file: the time for a take, the original's for something made from one.
    fn new_file(&self, c: &Clip, t: usize) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.rec.dir).map_err(|e| e.to_string())?;
        let (base, again) = match c.origin.as_ref().filter(|_| c.edited).and_then(|o| o.file_stem()) {
            Some(s) if c.dry.is_some() => (format!("{} edited", s.to_string_lossy()), true),
            Some(s) => (format!("{} track {} edited", s.to_string_lossy(), t + 1), true),
            None => (format!("{} track {}", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"), t + 1), false),
        };
        let name = |n: usize| self.rec.dir.join(if n < 2 { format!("{base}.wav") } else { format!("{base} ({n}).wav") });
        // one made from the same original since the app started was undone: its file is free again
        let free = |p: &PathBuf| !p.exists() || (again && self.on_disk.contains_key(p) && !(0..TRACKS).any(|t| self.rec.clip(t).is_some_and(|c| c.file.lock().unwrap().as_ref() == Some(p))));
        Ok((1..).map(name).find(free).unwrap_or_else(|| name(1)))
    }

    fn load(&mut self, t: usize, path: &Path) {
        let rate = self.rec.rate.load(Relaxed);
        match read_audio(path, rate) {
            Ok((l, r)) => {
                if self.rec.taking() == Some(t) {
                    self.rec.say("That track is recording: stop first, then load the file");
                    return;
                }
                let c = Clip::new(file_name(path), 0, rate, l, r, None);
                *c.file.lock().unwrap() = Some(path.to_path_buf());
                self.put(t, Some(Arc::new(c)));
                self.rec.write_project();
            }
            Err(e) => self.rec.say(format!("Couldn't open {}: {e}", file_name(path))),
        }
    }

    /// The tracks as they were left.
    fn restore(&mut self) {
        let Some(p) = std::fs::read_to_string(&self.rec.project).ok().and_then(|t| serde_json::from_str::<Project>(&t).ok()) else { return };
        // (the audio may have started at another rate by now)
        let rate = self.rec.rate.load(Relaxed);
        let now = |v: i64| (v as f64 * rate as f64 / p.rate.max(8000) as f64).round() as i64;
        for (t, s) in p.tracks.iter().enumerate().take(TRACKS) {
            let Some(path) = &s.file else { continue };
            match read_audio(path, rate) {
                Ok((mut l, mut r)) => {
                    let mut dry = read_audio(&find_dry(path), rate).ok().map(|(mut d, _)| {
                        d.resize(l.len(), 0.0);
                        d
                    });
                    let name = s.name.clone().unwrap_or_else(|| if dry.is_some() { format!("Take on track {}", t + 1) } else { file_name(path) });
                    // the silence in front isn't part of the clip (older projects don't say how much there is)
                    let lead = match s.lead {
                        Some(n) => now(n).max(0) as usize,
                        None if dry.is_some() => (0..l.len()).find(|&i| l[i] != 0.0 || r.as_ref().is_some_and(|r| r[i] != 0.0) || dry.as_ref().is_some_and(|d| d[i] != 0.0)).unwrap_or(0),
                        None => 0,
                    }
                    .min(l.len());
                    for v in [Some(&mut l), r.as_mut(), dry.as_mut()].into_iter().flatten() {
                        v.drain(..lead);
                    }
                    let mut sound = s.sound.clone();
                    if let Some(s) = &mut sound {
                        crate::presets::upgrade(&mut s.state);
                    }
                    let mut c = Clip::new(name, now(s.start) + lead as i64, rate, l, r, dry).with_sound(sound.map(Arc::new), s.one_off);
                    c.lead.store(lead as i64, Relaxed);
                    (c.edited, c.origin) = (s.edited, s.origin.clone());
                    c.stale = s.stale && c.dry.is_some() && c.sound.is_some();
                    self.on_disk.insert(path.clone(), Arc::downgrade(&c.l));
                    if let Some(d) = &c.dry {
                        self.on_disk.insert(dry_path(path), Arc::downgrade(d));
                    }
                    *c.file.lock().unwrap() = Some(path.clone());
                    self.swap(t, Some(Arc::new(c)));
                }
                Err(e) => self.rec.say(format!("Track {}: couldn't open {} ({e})", t + 1, file_name(path))),
            }
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Where a take's dry guitar is: the same name in a folder of its own, so the takes folder has one file for each take.
fn dry_path(p: &Path) -> PathBuf {
    p.with_file_name("Dry guitar").join(file_name(p))
}

/// The same, or beside the take as "x dry guitar.wav", where the first version put it.
fn find_dry(p: &Path) -> PathBuf {
    let new = dry_path(p);
    if new.exists() {
        return new;
    }
    p.with_file_name(format!("{} dry guitar.wav", p.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()))
}

// ------------------------------------------------------------------ files

/// 24-bit, with silence in front up to `start`.
fn write_wav(path: &Path, rate: u32, start: i64, l: &[f32], r: Option<&[f32]>) -> Result<(), String> {
    let spec = hound::WavSpec { channels: if r.is_some() { 2 } else { 1 }, sample_rate: rate, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    // written under another name first, so a full disk can't leave something that looks like a take
    let tmp = path.with_extension("part");
    let go = || -> Result<(), hound::Error> {
        let mut w = hound::WavWriter::create(&tmp, spec)?;
        for _ in 0..start.max(0) * spec.channels as i64 {
            w.write_sample(0i32)?;
        }
        let q = |v: f32| (v.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        for i in 0..l.len() {
            w.write_sample(q(l[i]))?;
            if let Some(r) = r {
                w.write_sample(q(r[i]))?;
            }
        }
        w.finalize()
    };
    go().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// A track in a mix: its clip, its gain on each side, and whether it is played in mono.
type Part = (Arc<Clip>, [f32; 2], bool);

/// Minutes and seconds.
pub fn clock(s: f64) -> String {
    let t = (s * 10.0).round() as i64;
    format!("{}:{:02}.{}", t / 600, t / 10 % 60, t % 10)
}

/// Everything that is heard in one stereo file: from the start of the timeline to the end of the last track, or the part asked
/// for. Turned down as a whole if it would clip. Returns the file, by how much, in dB, and its length in seconds.
fn mix_down(parts: &[Part], rate: u32, dir: &Path, (f, part): Order) -> Result<(PathBuf, f32, f64), String> {
    let last = parts.iter().map(|(c, ..)| c.end()).max().unwrap_or(0);
    if last <= 0 {
        return Err("there is nothing to hear on the tracks (empty, muted, or another one is on solo)".into());
    }
    let (from, to) = part.unwrap_or((0, last));
    if !parts.iter().any(|(c, ..)| c.start < to && c.end() > from) {
        return Err("there is nothing to hear inside the box".into());
    }
    let n = (to - from) as usize;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for (c, g, mono) in parts {
        for i in c.start.max(from)..c.end().min(to) {
            let (x, y) = Deck::mix(c.at(i), *mono, *g);
            let k = (i - from) as usize;
            l[k] += x;
            r[k] += y;
        }
    }
    for v in [&mut l, &mut r] {
        fade(v, if from > 0 { FADE_IN } else { 0 }, if to < last { FADE_OUT } else { 0 });
    }
    let top = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    // (an MP3 comes out a little higher than what went in)
    let most = if f == Format::Mp3 { 0.89 } else { 0.98 };
    let k = if top > most { most / top } else { 1.0 };
    if k < 1.0 {
        l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= k);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("Mix %Y-%m-%d %H.%M").to_string();
    let ext = if f == Format::Mp3 { "mp3" } else { "wav" };
    let (mut path, mut i) = (dir.join(format!("{stamp}.{ext}")), 2);
    while path.exists() {
        path = dir.join(format!("{stamp} ({i}).{ext}"));
        i += 1;
    }
    match f {
        Format::Wav => write_wav(&path, rate, 0, &l, Some(&r))?,
        Format::Mp3 => write_mp3(&path, rate, &l, &r)?,
    }
    Ok((path, 20.0 * k.log10(), n as f64 / rate as f64))
}

/// 320 kbit/s stereo, through LAME.
fn write_mp3(path: &Path, rate: u32, l: &[f32], r: &[f32]) -> Result<(), String> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushGap, Quality};
    // MP3 goes up to 48 kHz
    let to = match rate {
        88200 | 176400 => 44100,
        r if r > 48000 => 48000,
        r => r,
    };
    let fit = |v: &[f32]| if to == rate { v.to_vec() } else { resample(v, rate, to) };
    let (l, r) = (fit(l), fit(r));
    let bad = |e: &dyn std::fmt::Debug| format!("the MP3 encoder said {e:?}");
    let mut b = Builder::new().ok_or("the MP3 encoder didn't start")?;
    b.set_num_channels(2).map_err(|e| bad(&e))?;
    b.set_sample_rate(to).map_err(|e| bad(&e))?;
    b.set_brate(Bitrate::Kbps320).map_err(|e| bad(&e))?;
    b.set_quality(Quality::NearBest).map_err(|e| bad(&e))?;
    b.set_to_write_vbr_tag(true).map_err(|e| bad(&e))?;
    let mut enc = b.build().map_err(|e| bad(&e))?;
    let mut out: Vec<u8> = Vec::new();
    for (a, b) in l.chunks(48000).zip(r.chunks(48000)) {
        out.reserve(mp3lame_encoder::max_required_buffer_size(a.len()));
        enc.encode_to_vec(DualPcm { left: a, right: b }, &mut out).map_err(|e| bad(&e))?;
    }
    out.reserve(mp3lame_encoder::max_required_buffer_size(0).max(7200));
    enc.flush_to_vec::<FlushGap>(&mut out).map_err(|e| bad(&e))?;
    // the first frame says how much silence the encoder put at either end, so players can leave it out
    let mut tag = [std::mem::MaybeUninit::<u8>::uninit(); 2880];
    if enc.lame_tag_size() <= tag.len().min(out.len()) {
        if let Some(n) = enc.lame_tag_encode(&mut tag) {
            for (o, t) in out.iter_mut().zip(&tag[..n.get()]) {
                *o = unsafe { t.assume_init() };
            }
        }
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Reads a WAV, MP3 or FLAC file at `rate`: left, and right if it has one.
pub fn read_audio(path: &Path, rate: u32) -> Result<(Vec<f32>, Option<Vec<f32>>), String> {
    use symphonia::core::{audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint};
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&e.to_lowercase());
    }
    // gapless: without the encoder's silence at either end of an MP3, so it starts on time
    let fmt = FormatOptions { enable_gapless: true, ..Default::default() };
    let bad = |e: Error| match e {
        Error::Unsupported(_) => "not an audio file this can play".to_string(),
        e => e.to_string(),
    };
    let mut reader = symphonia::default::get_probe().format(&hint, MediaSourceStream::new(Box::new(f), Default::default()), &fmt, &MetadataOptions::default()).map_err(bad)?.format;
    let track = reader.default_track().ok_or("there is no audio in it")?;
    let id = track.id;
    let mut dec = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(bad)?;
    let (mut l, mut r, mut from, mut stereo) = (Vec::new(), Vec::new(), 0u32, false);
    loop {
        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(_)) => break, // the end
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(bad(e)),
        };
        if packet.track_id() != id {
            continue;
        }
        match dec.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                let ch = spec.channels.count().max(1);
                if from == 0 {
                    (from, stereo) = (spec.rate, ch > 1);
                }
                let mut s = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                s.copy_interleaved_ref(buf);
                for fr in s.samples().chunks_exact(ch) {
                    l.push(fr[0]);
                    if stereo {
                        r.push(fr[1.min(ch - 1)]);
                    }
                }
                if l.len() as i64 > MAX_SECONDS * from as i64 {
                    return Err("it is longer than 30 minutes".into());
                }
            }
            Err(Error::DecodeError(_)) => {} // a damaged frame: carry on with the next
            Err(e) => return Err(bad(e)),
        }
    }
    if l.is_empty() {
        return Err("there is no audio in it".into());
    }
    let fit = |v: Vec<f32>| if from == rate { v } else { resample(&v, from, rate) };
    let r = stereo.then(|| fit(r));
    Ok((fit(l), r))
}

/// Windowed-sinc resampling from a table of every phase the two rates meet at, so a whole song takes a moment.
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    let gcd = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let g = gcd(from, to);
    let (up, down) = ((to / g) as usize, (from / g) as usize);
    let cut = (to as f64 / from as f64).min(1.0) * 0.96;
    let half = (32.0 / cut).ceil() as isize;
    let taps = (2 * half) as usize;
    let table: Vec<f32> = (0..up)
        .flat_map(|p| {
            let f = p as f64 / up as f64;
            let h: Vec<f64> = (0..taps)
                .map(|k| {
                    let d = k as f64 - half as f64 + 1.0 - f;
                    let u = std::f64::consts::PI * d;
                    let w = (d / half as f64).clamp(-1.0, 1.0) * std::f64::consts::PI;
                    (if d.abs() < 1e-9 { cut } else { (cut * u).sin() / u }) * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
                })
                .collect();
            let sum: f64 = h.iter().sum();
            h.into_iter().map(move |v| (v / sum) as f32)
        })
        .collect();
    let n = (x.len() as u64 * up as u64).div_ceil(down as u64) as usize;
    (0..n)
        .map(|i| {
            let t = i as u64 * down as u64;
            let (base, p) = ((t / up as u64) as isize, (t % up as u64) as usize);
            let h = &table[p * taps..(p + 1) * taps];
            let a = base - half + 1;
            if a >= 0 && a as usize + taps <= x.len() {
                x[a as usize..a as usize + taps].iter().zip(h).map(|(x, h)| x * h).sum()
            } else {
                h.iter().enumerate().filter_map(|(k, h)| x.get(usize::try_from(a + k as isize).ok()?).map(|x| x * h)).sum()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: u32 = 48000;

    struct Rig {
        rec: Arc<Recorder>,
        deck: Deck,
        dir: PathBuf,
        /// The interface: what goes out comes back in this many samples later (as a guitarist playing exactly along).
        wire: std::collections::VecDeque<f32>,
        amp: std::collections::VecDeque<f32>,
    }

    impl Rig {
        fn new(name: &str, round_trip: u32) -> Rig {
            let dir = std::env::temp_dir().join(format!("jwala-rec-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let rec = Recorder::start(dir.join("takes"), dir.join("project.json"));
            rec.count_in.store(false, Relaxed);
            rec.latency.store(round_trip, Relaxed);
            let deck = Deck::new(rec.clone(), FS as f64);
            Rig { rec, deck, dir, wire: vec![0.0; round_trip as usize].into(), amp: vec![0.0; AMP_DELAY].into() }
        }
        /// Runs `n` samples; `play(i)` is the guitar when `along` is false, otherwise the guitar is what was heard.
        fn run(&mut self, n: usize, along: bool, play: impl Fn(usize) -> f32) -> Vec<f32> {
            let mut out = Vec::new();
            let mut i = 0;
            while i < n {
                let b = 128.min(n - i);
                let dry: Vec<f32> = (0..b).map(|k| if along { self.wire.pop_front().unwrap() } else { play(i + k) }).collect();
                // the amp: a delay, as its oversampling has
                let mut heard = dry.clone();
                self.deck.before(&mut heard);
                let mut l: Vec<f32> = heard.iter().map(|x| { self.amp.push_back(*x); self.amp.pop_front().unwrap() }).collect();
                let live = l.clone();
                let mut r = l.clone();
                self.deck.process(&dry, &mut l, &mut r);
                if along {
                    self.wire.extend(l.iter().zip(&live).map(|(x, y)| x - y));
                }
                out.extend(l);
                i += b;
            }
            out
        }
        fn settle(&mut self) {
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(10));
                self.run(128, false, |_| 0.0);
                if self.rec.done.load(Relaxed) == self.rec.filed.load(Relaxed) && self.rec.state() == State::Stopped && self.rec.loading.load(Relaxed) == 0 {
                    std::thread::sleep(Duration::from_millis(60));
                    return;
                }
            }
            panic!("never settled");
        }
        fn put(&self, t: usize, l: Vec<f32>) {
            self.rec.set_clip(t, Some(Arc::new(Clip::new("x".into(), 0, FS, l, None, None))));
        }
    }
    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn ticks(n: usize, every: usize) -> Vec<f32> {
        (0..n).map(|i| if i % every == 0 { 0.5 } else { 0.0 }).collect()
    }
    fn spikes(v: &[f32]) -> Vec<usize> {
        v.iter().enumerate().filter(|(_, x)| x.abs() > 0.2).map(|(i, _)| i).collect()
    }

    #[test]
    fn a_take_lines_up_with_what_was_heard() {
        let mut g = Rig::new("align", 700);
        g.put(0, ticks(48000, 4800));
        g.rec.tracks[0].armed.store(false, Relaxed);
        g.rec.tracks[1].armed.store(true, Relaxed);
        g.rec.record();
        g.run(30000, true, |_| 0.0);
        g.rec.stop();
        g.run(3000, true, |_| 0.0);
        g.settle();
        let c = g.rec.clip(1).expect("a take");
        let want: Vec<usize> = (1..=6).map(|k| k * 4800).collect();
        assert_eq!(spikes(&c.l), want, "the amp's sound");
        assert_eq!(spikes(c.dry.as_ref().unwrap()), want, "the dry guitar");
        assert!((c.l.len() as i64 - 30000).abs() <= 128, "{}", c.l.len());
        // and on disk, from the start of the timeline
        let path = c.file.lock().unwrap().clone().unwrap();
        for p in [path.clone(), dry_path(&path)] {
            let (l, _) = read_audio(&p, FS).unwrap();
            assert_eq!(spikes(&l), want, "{p:?}");
        }
    }

    #[test]
    fn looping_keeps_the_last_whole_pass_and_undo_goes_back() {
        let mut g = Rig::new("loop", 0);
        g.rec.loop_a.store(9600, Relaxed);
        g.rec.loop_b.store(19200, Relaxed);
        g.rec.loop_on.store(true, Relaxed);
        g.rec.seek(9600.0);
        g.rec.record();
        // a different level each time round, stopped part way into the fourth
        g.run(9600 * 3 + 4000, false, |i| 0.1 * (1 + i / 9600) as f32);
        g.rec.stop();
        g.settle();
        let mid = |g: &Rig| g.rec.clip(0).map(|c| (c.start, c.l.len(), (c.l[4800] * 100.0).round() / 100.0));
        assert_eq!(mid(&g), Some((9600, 9600, 0.3)), "the third time round");
        for want in [Some((9600, 9600, 0.2)), Some((9600, 9600, 0.1)), None] {
            assert!(g.rec.undo_left.load(Relaxed) > 0);
            g.rec.undo();
            g.settle();
            assert_eq!(mid(&g), want);
        }
    }

    #[test]
    fn recording_over_part_of_a_track_keeps_the_rest() {
        let mut g = Rig::new("punch", 0);
        g.put(0, vec![0.4; 40000]);
        g.rec.play();
        g.run(12800, false, |_| 0.1);
        g.rec.record();
        g.run(12800, false, |_| 0.1);
        g.rec.stop_recording();
        g.run(6400, false, |_| 0.1);
        g.rec.stop();
        g.settle();
        let c = g.rec.clip(0).unwrap();
        assert_eq!(c.l.len(), 40000);
        assert!((c.l[6000] - 0.4).abs() < 1e-3 && (c.l[19000] - 0.1).abs() < 1e-3 && (c.l[30000] - 0.4).abs() < 1e-3);
        let step = c.l.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.01, "a click at the join: {step}");
    }

    #[test]
    fn the_armed_track_is_silent_while_recording_and_nothing_leaks_into_the_take() {
        let mut g = Rig::new("leak", 0);
        g.put(0, vec![0.3; 30000]);
        g.put(1, vec![0.2; 30000]);
        g.rec.metronome.store(true, Relaxed);
        g.rec.record();
        let out = g.run(20000, false, |_| 0.0);
        g.rec.stop();
        g.settle();
        assert!((out[10000] - 0.2).abs() < 0.01, "only track 2 is heard: {}", out[10000]);
        let c = g.rec.clip(0).unwrap();
        assert!(c.l[1000..19000].iter().all(|x| x.abs() < 1e-6), "the tracks or the click got into the take");
    }

    #[test]
    fn the_click_is_on_the_beat() {
        let mut g = Rig::new("click", 0);
        g.rec.metronome.store(true, Relaxed);
        g.rec.metro_level.store(1.0, Relaxed);
        g.rec.set_bpm(133.0);
        g.rec.play();
        let out = g.run(48000 * 4, false, |_| 0.0);
        let mut starts = Vec::new();
        let mut quiet = 1000;
        for (i, x) in out.iter().enumerate() {
            if x.abs() > 0.02 {
                if quiet > 400 { starts.push(i) }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        let beat = 48000.0 * 60.0 / 133.0;
        assert_eq!(starts.len(), 9);
        for (k, s) in starts.iter().enumerate() {
            assert!((*s as f64 - k as f64 * beat).abs() < 4.0, "beat {k} at {s}, not {}", k as f64 * beat);
        }
    }

    #[test]
    fn the_count_in_is_a_bar_long_and_not_recorded() {
        let mut g = Rig::new("count", 0);
        g.rec.count_in.store(true, Relaxed);
        g.rec.record();
        // 120 bpm, 4/4: two seconds of count
        g.run(95000, false, |_| 0.5);
        assert_eq!(g.rec.state(), State::CountIn);
        g.run(10000, false, |_| 0.1);
        assert_eq!(g.rec.state(), State::Recording);
        g.rec.stop();
        g.settle();
        let c = g.rec.clip(0).unwrap();
        assert!((c.l.len() as i64 - 9000).abs() < 256 && c.start == 0, "{} from {}", c.l.len(), c.start);
        assert!(c.l[500..8000].iter().all(|x| (x - 0.1).abs() < 1e-3));
    }

    #[test]
    fn a_loop_comes_round_on_the_sample_without_a_click() {
        let mut g = Rig::new("seam", 0);
        let tone: Vec<f32> = (0..48000).map(|i| 0.4 * (std::f32::consts::TAU * 110.3 * i as f32 / 48000.0).sin()).collect();
        g.put(0, tone.clone());
        g.rec.loop_a.store(5000, Relaxed);
        g.rec.loop_b.store(17321, Relaxed);
        g.rec.loop_on.store(true, Relaxed);
        g.rec.play();
        let out = g.run(48000, false, |_| 0.0);
        let len = 17321 - 5000;
        for i in [20000usize, 33000, 45000] {
            assert!((out[i] - tone[5000 + (i - 5000) % len]).abs() < 1e-3);
        }
        let step = out[600..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.03, "click at the seam: {step}");
    }

    #[test]
    fn mute_solo_mono_level_and_pan() {
        let mut g = Rig::new("mix", 0);
        g.rec.set_clip(0, Some(Arc::new(Clip::new("s".into(), 0, FS, vec![0.4; 480000], Some(vec![0.0; 480000]), None))));
        g.put(1, vec![0.1; 480000]);
        g.rec.play();
        let heard = |g: &mut Rig| {
            g.run(6000, false, |_| 0.0);
            let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
            g.deck.process(&[0.0; 128], &mut l, &mut r);
            ((l[127] * 1000.0).round() / 1000.0, (r[127] * 1000.0).round() / 1000.0)
        };
        assert_eq!(heard(&mut g), (0.5, 0.1));
        g.rec.tracks[0].mono.store(true, Relaxed);
        assert_eq!(heard(&mut g), (0.3, 0.3));
        g.rec.tracks[0].pan.store(1.0, Relaxed);
        assert_eq!(heard(&mut g), (0.1, 0.3));
        g.rec.tracks[0].solo.store(true, Relaxed);
        assert_eq!(heard(&mut g), (0.0, 0.2));
        g.rec.tracks[0].mute.store(true, Relaxed);
        assert_eq!(heard(&mut g), (0.0, 0.0));
        assert!((level_gain(LEVEL_UNITY) - 1.0).abs() < 1e-6 && (level_gain(1.0) - 2.0).abs() < 0.01 && level_gain(0.0) == 0.0);
    }

    #[test]
    fn everything_is_there_next_time() {
        let mut g = Rig::new("again", 0);
        g.rec.set_bpm(97.0);
        g.rec.tracks[2].pan.store(0.2, Relaxed);
        g.rec.record();
        g.run(20000, false, |i| if i == 5000 { 0.5 } else { 0.0 });
        g.rec.stop();
        g.settle();
        g.rec.quit();
        let again = Recorder::start(g.dir.join("takes"), g.dir.join("project.json"));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(again.bpm.load(Relaxed), 97.0);
        assert_eq!(again.tracks[2].pan.load(Relaxed), 0.2);
        let c = again.clip(0).expect("the take");
        // (no round trip here, but the amp's own delay is still taken off)
        assert_eq!(spikes(&c.l), vec![5000]);
        assert_eq!(spikes(c.dry.as_ref().expect("its dry guitar")), vec![5000]);
        again.quit();
    }

    fn sound(preset: &str) -> Sound {
        Sound { state: crate::presets::factory(preset).unwrap(), preset: preset.into(), ir_path: String::new() }
    }
    fn wait(rec: &Recorder, what: &str, f: impl Fn() -> bool) {
        for _ in 0..3000 {
            if f() {
                std::thread::sleep(Duration::from_millis(50));
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what} never happened ({:?})", rec.take_message());
    }
    fn take(g: &mut Rig, n: usize, play: impl Fn(usize) -> f32) {
        g.rec.record();
        g.run(n, false, play);
        g.rec.stop();
        g.settle();
    }
    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }
    fn note(i: usize) -> f32 {
        let k = i % 12000;
        0.25 * (-(k as f32) / 6000.0).exp() * (std::f32::consts::TAU * 196.0 * k as f32 / 48000.0).sin()
    }

    #[test]
    fn a_take_played_through_its_settings_sounds_as_it_did_live() {
        // the amp running as it does in the app, against the same take made again afterwards
        use crate::dsp::{convolver::build_cab, rig::Rig as Amp, state::RigState};
        for preset in ["Blackiron Crunch", "Molten Clean", "Acoustic 1"] {
            let mut s = sound(preset);
            // (the reverb's slow movement is somewhere else every time)
            s.state.insert("reverb.MOD".into(), 0.0);
            let st = RigState::from_map(&s.state);
            let mut amp = Amp::new(FS as f64, &st, 128);
            amp.swap_cab(build_cab(FS as f64, &st.cab.setup, None));
            let dry: Vec<f32> = (0..96000).map(note).collect();
            let (mut live, mut b) = (Vec::new(), [0.0f32; 128]);
            for x in std::iter::repeat_n(&[0.0f32; 128][..], 400).chain(dry.chunks(128)).chain([&[0.0f32; 128][..]]) {
                let mut a = [0.0f32; 128];
                amp.process(x, &mut a[..x.len()], &mut b[..x.len()], &st, false);
                live.extend(&a[..x.len()]);
            }
            let live = &live[400 * 128 + AMP_DELAY..];
            let (l, _) = play_through(&dry, FS, &s, &AtomicBool::new(false), &AtomicU32::new(0)).unwrap().unwrap();
            assert_eq!(l.len(), dry.len());
            let diff: Vec<f32> = l[..95000].iter().zip(live).map(|(a, b)| a - b).collect();
            let db = 20.0 * (rms(&diff) / rms(&live[..95000])).log10();
            println!("{preset}: differs by {db:.1} dB, level {:.3}", rms(&l));
            assert!(db < -35.0, "{preset}: {db} dB");
        }
    }

    #[test]
    fn a_selected_track_goes_through_the_amp_in_time_and_in_place() {
        let mut g = Rig::new("through", 0);
        let mut c = Clip::new("x".into(), 0, FS, vec![0.0; 48000], None, Some(ticks(48000, 4800)));
        c.l = Arc::new(vec![0.07; 48000]);
        g.rec.set_clip(0, Some(Arc::new(c)));
        g.rec.select(0, sound("Init"));
        // standing still, the guitar is heard
        let out = g.run(1280, false, |_| 0.1);
        assert!((out[1200] - 0.1).abs() < 1e-3);
        // playing, the track's guitar is, and neither the live one nor what the track sounded like before
        g.rec.play();
        let out = g.run(25600, false, |_| 0.1);
        let late: Vec<usize> = spikes(&out[600..]).iter().map(|i| i + 600).collect();
        assert_eq!(late, vec![4800, 9600, 14400, 19200, 24000]);
        assert!(out[5000..9000].iter().all(|x| x.abs() < 1e-3), "{}", out[6000]);
        // with the track's level and pan
        g.rec.tracks[0].level.store(0.0, Relaxed);
        let out = g.run(12800, false, |_| 0.1);
        assert!(out[4000..].iter().all(|x| x.abs() < 1e-3));
        g.rec.tracks[0].level.store(LEVEL_UNITY, Relaxed);
        g.rec.stop();
        g.run(6400, false, |_| 0.1);
        // round a loop
        g.rec.loop_a.store(4000, Relaxed);
        g.rec.loop_b.store(12000, Relaxed);
        g.rec.loop_on.store(true, Relaxed);
        g.rec.seek(4000.0);
        g.run(128, false, |_| 0.0);
        g.rec.play();
        let out = g.run(24000, false, |_| 0.0);
        assert_eq!(spikes(&out), vec![800, 5600, 8800, 13600, 16800, 21600]);
        g.rec.stop();
        // while recording on another track, the guitar has the amp again and the track plays as it was
        g.run(6400, false, |_| 0.0);
        g.rec.loop_on.store(false, Relaxed);
        g.rec.seek(0.0);
        g.rec.tracks[0].armed.store(false, Relaxed);
        g.rec.tracks[1].armed.store(true, Relaxed);
        g.rec.record();
        let out = g.run(12800, false, |_| 0.1);
        assert!((out[7000] - 0.17).abs() < 1e-3, "{}", out[7000]);
        g.rec.stop();
        g.settle();
        assert!((g.rec.clip(1).unwrap().l[7000] - 0.1).abs() < 1e-3);
    }

    #[test]
    fn new_settings_are_kept_with_the_track_and_undo_brings_the_old_ones_back() {
        let mut g = Rig::new("retune", 0);
        g.rec.set_current(sound("Blackiron Clean"));
        take(&mut g, 48000, note);
        let first = g.rec.clip(0).unwrap();
        assert_eq!(first.sound.as_ref().unwrap().preset, "Blackiron Clean");
        let path = first.file.lock().unwrap().clone().unwrap();
        // selected and let go unchanged: nothing happens
        g.rec.select(0, sound("Blackiron Clean"));
        assert!(!g.rec.deselect(true));
        // with another amp
        g.rec.select(0, sound("Blackiron Clean"));
        g.rec.set_current(sound("Molten Lead"));
        assert!(g.rec.deselect(true));
        wait(&g.rec, "the new sound", || g.rec.clip(0).is_some_and(|c| !c.stale && c.sound.as_ref().unwrap().preset == "Molten Lead"));
        let second = g.rec.clip(0).unwrap();
        assert_eq!((second.l.len(), second.start), (first.l.len(), first.start));
        assert!(Arc::ptr_eq(second.dry.as_ref().unwrap(), first.dry.as_ref().unwrap()));
        let on_disk = |c: &Clip| {
            let (l, _) = read_audio(&path, FS).unwrap();
            l.iter().zip(&c.l[..]).all(|(a, b)| (a - b.clamp(-1.0, 1.0)).abs() < 1e-5)
        };
        assert!(on_disk(&second) && !on_disk(&first), "the same file has the new sound");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count(), 1);
        g.rec.undo();
        wait(&g.rec, "undo", || g.rec.clip(0).unwrap().sound.as_ref().unwrap().preset == "Blackiron Clean");
        assert!(on_disk(&g.rec.clip(0).unwrap()) && on_disk(&first));
    }

    #[test]
    fn a_take_whose_settings_arent_known_keeps_its_file() {
        let mut g = Rig::new("oneoff", 0);
        take(&mut g, 48000, note);
        let first = g.rec.clip(0).unwrap();
        assert!(first.sound.is_none());
        let old = first.file.lock().unwrap().clone().unwrap();
        let before = std::fs::read(&old).unwrap();
        g.rec.select(0, sound("Molten Clean"));
        assert!(g.rec.deselect(true));
        wait(&g.rec, "the new sound", || g.rec.clip(0).is_some_and(|c| !c.stale && c.sound.is_some()));
        let new = g.rec.clip(0).unwrap().file.lock().unwrap().clone().unwrap();
        assert_ne!(old, new);
        assert_eq!(std::fs::read(&old).unwrap(), before);
        assert!(dry_path(&new).exists());
    }

    #[test]
    fn closing_with_a_track_selected_keeps_the_changes() {
        let mut g = Rig::new("quit", 0);
        g.rec.set_current(sound("Blackiron Clean"));
        take(&mut g, 48000 * 4, note);
        g.rec.tracks[0].input.store(0, Relaxed);
        assert_eq!((g.rec.live_input(), g.rec.input_of(1)), (0, 1));
        g.rec.select(0, sound("Blackiron Clean"));
        g.rec.set_current(sound("Molten Crunch"));
        g.rec.quit();
        let again = Recorder::start(g.dir.join("takes"), g.dir.join("project.json"));
        wait(&again, "the new sound", || again.clip(0).is_some_and(|c| !c.stale && c.sound.as_ref().is_some_and(|s| s.preset == "Molten Crunch")));
        assert_eq!((again.live_input(), again.input_of(1)), (0, 1));
        again.quit();
    }

    #[test]
    fn a_mix_has_what_is_heard() {
        let g = Rig::new("mixdown", 0);
        let tone = |hz: f32, a: f32| -> Vec<f32> { (0..96000).map(|i| a * (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin()).collect() };
        g.put(0, tone(220.0, 0.2));
        g.put(1, tone(440.0, 0.1));
        g.put(2, tone(880.0, 0.3));
        g.rec.tracks[0].pan.store(0.0, Relaxed);
        g.rec.tracks[2].mute.store(true, Relaxed);
        let made = |f: Format, n: usize| {
            g.rec.mix(f);
            wait(&g.rec, "the mix", || !g.rec.mixing.load(Relaxed));
            let mut v: Vec<PathBuf> = std::fs::read_dir(g.dir.join("takes/Mixes")).unwrap().map(|e| e.unwrap().path()).collect();
            v.sort_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap());
            assert_eq!(v.len(), n);
            let p = v.pop().unwrap();
            println!("{p:?}: {} bytes, {:?}", std::fs::metadata(&p).unwrap().len(), g.rec.take_message());
            let (l, r) = read_audio(&p, FS).unwrap();
            (l, r.unwrap())
        };
        let (a, b) = (tone(220.0, 0.2), tone(440.0, 0.1));
        let (l, r) = made(Format::Wav, 1);
        assert_eq!(l.len(), 96000);
        for i in (0..96000).step_by(37) {
            assert!((l[i] - a[i] - b[i]).abs() < 1e-5 && (r[i] - b[i]).abs() < 1e-5);
        }
        let (l, r) = made(Format::Mp3, 2);
        println!("mp3: {} samples", l.len());
        let best = (0..2400.min(l.len() - 90000)).min_by_key(|&o| ((2000..9000).map(|i| (l[i + o] - a[i] - b[i]).powi(2)).sum::<f32>() * 1e6) as i64).unwrap();
        let e: f32 = rms(&(2000..90000).map(|i| l[i + best] - a[i] - b[i]).collect::<Vec<_>>()).max(rms(&(2000..90000).map(|i| r[i + best] - b[i]).collect::<Vec<_>>()));
        assert_eq!((l.len(), best), (96000, 0), "an MP3 starts and ends on time");
        println!("mp3: {best} samples late, error {:.1} dB", 20.0 * (e / 0.15).log10());
        assert!(e < 0.003);
        // too loud: turned down, not clipped
        g.put(1, tone(440.0, 0.95));
        g.rec.tracks[2].mute.store(false, Relaxed);
        let (l, r) = made(Format::Wav, 3);
        let top = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((top - 0.98).abs() < 0.01, "{top}");
        // nothing to hear
        (0..3).for_each(|t| g.rec.tracks[t].mute.store(true, Relaxed));
        g.rec.mix(Format::Wav);
        wait(&g.rec, "the answer", || !g.rec.mixing.load(Relaxed));
        assert!(g.rec.take_message().unwrap().starts_with("No mix"));
    }

    /// Waits for the worker to have done everything asked of it, and returns what it said.
    fn done(rec: &Recorder) -> String {
        for _ in 0..3000 {
            std::thread::sleep(Duration::from_millis(50));
            if rec.tracks.iter().all(|t| t.rendering.load(Relaxed) == 0) {
                std::thread::sleep(Duration::from_millis(50));
                return rec.take_message().unwrap_or_default();
            }
        }
        panic!("never done");
    }
    fn files(g: &Rig) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(g.dir.join("takes")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).map(|p| file_name(&p)).collect();
        v.sort();
        v
    }
    /// A clip whose values say where they come from.
    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.1 + i as f32 / 400000.0).collect()
    }
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn trim_delete_and_loop_take_what_is_in_the_box() {
        let g = Rig::new("edits", 0);
        let whole = ramp(96000);
        let is = |c: &Clip, from: i64, to: i64, src: i64| (from..to).step_by(97).all(|p| near(c.at(p).0, whole[(p - from + src) as usize]));
        let start = || {
            g.put(0, whole.clone());
            g.put(1, whole.clone());
        };
        start();
        g.rec.edit(0, Edit::Trim(20000, 50000));
        println!("{}", done(&g.rec));
        let c = g.rec.clip(0).unwrap();
        assert_eq!((c.start, c.end()), (20000, 50000));
        assert!(is(&c, 20100, 49700, 20100) && c.at(20000).0 == 0.0 && c.at(49999).0 == 0.0);
        assert!(is(&g.rec.clip(1).unwrap(), 0, 96000, 0), "the other track is as it was");
        g.rec.undo();
        done(&g.rec);
        assert!(is(&g.rec.clip(0).unwrap(), 0, 96000, 0));
        // out of the middle: a gap, the rest in its place
        g.rec.edit(0, Edit::Delete(20000, 50000));
        done(&g.rec);
        let c = g.rec.clip(0).unwrap();
        assert_eq!((c.start, c.end()), (0, 96000));
        assert!(is(&c, 0, 20000, 0) && is(&c, 50000, 96000, 50000) && (20300..49900).all(|p| c.at(p).0 == 0.0));
        let jump = c.l.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.005, "no click: {jump}");
        // off the ends
        g.rec.edit(0, Edit::Delete(-100, 10000));
        g.rec.edit(0, Edit::Delete(90000, 500000));
        done(&g.rec);
        let c = g.rec.clip(0).unwrap();
        assert_eq!((c.start, c.end()), (10000, 90000));
        g.rec.edit(0, Edit::Delete(0, 100000));
        done(&g.rec);
        assert!(g.rec.clip(0).is_none());
        g.rec.edit(1, Edit::Trim(100000, 120000));
        assert!(done(&g.rec).contains("nothing of track 2"));
        // three times in a row, over what came after, and what is left after that stays
        g.rec.edit(1, Edit::Loop(10000, 30000, 3));
        println!("{}", done(&g.rec));
        let c = g.rec.clip(1).unwrap();
        assert_eq!((c.start, c.end()), (0, 96000));
        assert!(is(&c, 0, 30000, 0) && is(&c, 30100, 50000, 10100) && is(&c, 50100, 70000, 10100) && is(&c, 70100, 96000, 70100));
        // past the end of the track
        g.rec.edit(1, Edit::Loop(10000, 30000, 8));
        done(&g.rec);
        let c = g.rec.clip(1).unwrap();
        assert_eq!(c.end(), 170000);
        assert!(is(&c, 150100, 169700, 10100));
        // a held note has no dent or click at the seams
        let tone: Vec<f32> = (0..96000).map(|i| 0.3 * (std::f32::consts::TAU * i as f32 / 200.0).sin()).collect();
        g.put(2, tone.clone());
        g.rec.edit(2, Edit::Loop(20000, 40050, 4));
        done(&g.rec);
        let c = g.rec.clip(2).unwrap();
        let jump = c.l[..90000].windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.02, "{jump}");
    }

    #[test]
    fn edits_leave_the_recording_on_disk_alone_and_are_there_next_time() {
        let mut g = Rig::new("editfiles", 0);
        g.rec.set_current(sound("Blackiron Clean"));
        g.rec.seek(24000.0);
        g.run(128, false, |_| 0.0);
        take(&mut g, 96000, note);
        let first = g.rec.clip(0).unwrap();
        assert!((23000..25000).contains(&first.start), "{}", first.start);
        let path = first.file.lock().unwrap().clone().unwrap();
        let (wet, dry) = (std::fs::read(&path).unwrap(), std::fs::read(dry_path(&path)).unwrap());
        let s = first.start;
        g.rec.edit(0, Edit::Trim(s + 12000, s + 60000));
        done(&g.rec);
        let n = files(&g);
        println!("{n:?}");
        assert!(n.len() == 2 && n.iter().any(|f| f.ends_with("track 1 edited.wav")));
        // more edits, undone and done differently, stay in that one file
        g.rec.edit(0, Edit::Delete(s + 20000, s + 30000));
        done(&g.rec);
        g.rec.undo();
        g.rec.undo();
        done(&g.rec);
        assert!(Arc::ptr_eq(&g.rec.clip(0).unwrap(), &first));
        g.rec.edit(0, Edit::Trim(s + 24000, s + 72000));
        g.rec.edit(0, Edit::Move(6000));
        done(&g.rec);
        assert_eq!(files(&g), n);
        assert!(std::fs::read(&path).unwrap() == wet && std::fs::read(dry_path(&path)).unwrap() == dry, "the recording is as it was");
        let c = g.rec.clip(0).unwrap();
        assert_eq!((c.start, c.l.len()), (6000, 48000));
        assert!((1000..47000).step_by(51).all(|i| near(c.dry.as_ref().unwrap()[i], first.dry.as_ref().unwrap()[24000 + i])));
        // with another amp it still lines up, in the same file
        g.rec.select(0, sound("Blackiron Clean"));
        g.rec.set_current(sound("Molten Clean"));
        assert!(g.rec.deselect(true));
        wait(&g.rec, "the new sound", || g.rec.clip(0).is_some_and(|c| !c.stale && c.sound.as_ref().unwrap().preset == "Molten Clean"));
        done(&g.rec);
        assert_eq!(files(&g), n);
        let c = g.rec.clip(0).unwrap();
        g.rec.quit();
        let again = Recorder::start(g.dir.join("takes"), g.dir.join("project.json"));
        wait(&again, "the track", || again.clip(0).is_some());
        let d = again.clip(0).unwrap();
        assert_eq!((d.start, d.l.len(), d.edited), (c.start, c.l.len(), true));
        assert!((0..48000).step_by(13).all(|i| near(c.l[i].clamp(-1.0, 1.0), d.l[i]) && near(c.dry.as_ref().unwrap()[i], d.dry.as_ref().unwrap()[i])));
        // and goes on from there: to the very beginning, and no further
        again.edit(0, Edit::Move(-500));
        done(&again);
        assert_eq!(again.clip(0).unwrap().start, 0);
        again.quit();
        assert!(std::fs::read(&path).unwrap() == wet);
    }

    #[test]
    fn a_slid_take_is_where_it_was_left_next_time() {
        // (its file isn't written again for that)
        let mut g = Rig::new("slide", 0);
        g.rec.set_current(sound("Blackiron Clean"));
        g.rec.seek(30000.0);
        g.run(128, false, |_| 0.0);
        take(&mut g, 48000, note);
        let c = g.rec.clip(0).unwrap();
        g.rec.edit(0, Edit::Move(1000));
        done(&g.rec);
        assert_eq!(files(&g).len(), 1);
        g.rec.quit();
        let again = Recorder::start(g.dir.join("takes"), g.dir.join("project.json"));
        wait(&again, "the track", || again.clip(0).is_some());
        let d = again.clip(0).unwrap();
        assert_eq!((d.start, d.l.len()), (1000, c.l.len()));
        assert!((0..40000).step_by(13).all(|i| near(c.l[i], d.l[i])));
        again.quit();
        // a project from before this was kept: the silence in front of the take isn't part of it
        let text = std::fs::read_to_string(g.dir.join("project.json")).unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let t = v["tracks"][0].as_object_mut().unwrap();
        ["lead", "name", "edited", "origin"].iter().for_each(|k| { t.remove(*k); });
        t.insert("start".into(), 0.into());
        std::fs::write(g.dir.join("project.json"), v.to_string()).unwrap();
        let again = Recorder::start(g.dir.join("takes"), g.dir.join("project.json"));
        wait(&again, "the track", || again.clip(0).is_some());
        let d = again.clip(0).unwrap();
        assert!((c.start..c.start + 40).contains(&d.start), "{} {}", c.start, d.start);
        let k = (d.start - c.start) as usize;
        assert!((0..40000).step_by(13).all(|i| near(c.l[i + k], d.l[i])));
        again.quit();
    }

    #[test]
    fn copies_are_raw_and_take_the_amp_of_where_they_go() {
        let mut g = Rig::new("paste", 0);
        g.rec.set_current(sound("Blackiron Clean"));
        take(&mut g, 96000, note);
        let first = g.rec.clip(0).unwrap();
        g.rec.mark(12000.0, 36000.0);
        g.rec.copy(0);
        let said = done(&g.rec);
        assert_eq!(said, "Copied 0:00.5 of raw guitar from track 1");
        // on an empty track: the amp in the app
        g.rec.seek(48000.0);
        g.run(128, false, |_| 0.0);
        g.rec.paste(1, sound("Molten Lead"));
        let said = done(&g.rec);
        println!("{said}");
        let c = g.rec.clip(1).unwrap();
        assert_eq!((c.start, c.l.len()), (48000, 24000));
        assert_eq!(c.sound.as_ref().unwrap().preset, "Molten Lead");
        assert!((0..24000).all(|i| near(c.dry.as_ref().unwrap()[i], first.dry.as_ref().unwrap()[12000 - first.start as usize + i])));
        let want = play_through(c.dry.as_ref().unwrap(), FS, &sound("Molten Lead"), &AtomicBool::new(false), &AtomicU32::new(0)).unwrap().unwrap().0;
        assert!((0..24000).step_by(7).all(|i| near(want[i], c.l[i])));
        // on a guitar track: that track's amp, over what was there
        g.rec.paste(0, sound("Molten Lead"));
        done(&g.rec);
        let c = g.rec.clip(0).unwrap();
        assert_eq!(c.sound.as_ref().unwrap().preset, "Blackiron Clean");
        let want = play_through(&first.dry.as_ref().unwrap()[12000 - first.start as usize..][..24000], FS, &sound("Blackiron Clean"), &AtomicBool::new(false), &AtomicU32::new(0)).unwrap().unwrap().0;
        assert!((100..23700).step_by(7).all(|i| near(want[i], c.at(48000 + i as i64).0)));
        assert!((0..47900).chain(72100..95000).step_by(11).all(|p| near(c.at(p).0, first.at(p).0)), "the rest is as it was");
        g.rec.undo();
        done(&g.rec);
        assert!(Arc::ptr_eq(&g.rec.clip(0).unwrap(), &first));
        // the whole track without a box
        g.rec.unmark();
        g.rec.copy(0);
        assert!(done(&g.rec).starts_with("Copied 0:02.0"));
        // a loaded file: not onto guitar, but onto another file or an empty track
        g.put(2, ramp(48000));
        g.rec.paste(2, sound("Molten Lead"));
        assert!(done(&g.rec).contains("without an amp"));
        g.rec.copy(2);
        done(&g.rec);
        g.rec.paste(0, sound("Molten Lead"));
        assert!(done(&g.rec).contains("no raw guitar"));
        g.rec.paste(3, sound("Molten Lead"));
        done(&g.rec);
        let c = g.rec.clip(3).unwrap();
        assert!(c.dry.is_none() && c.start == 48000 && near(c.at(60000).0, ramp(48000)[12000]));
        g.rec.paste(2, sound("Molten Lead"));
        done(&g.rec);
        let c = g.rec.clip(2).unwrap();
        assert_eq!((c.start, c.end()), (0, 96000));
        assert!(near(c.at(60000).0, ramp(48000)[12000]) && near(c.at(20000).0, ramp(48000)[20000]));
        // one that is taken back before it is done never comes
        g.rec.copy(0);
        g.rec.clear(1);
        g.rec.paste(1, sound("Molten Lead"));
        g.rec.undo();
        assert_eq!(done(&g.rec), "Paste cancelled");
        assert!(g.rec.clip(1).is_none());
    }

    #[test]
    fn a_mix_of_the_box_has_only_that() {
        let g = Rig::new("boxmix", 0);
        g.put(0, ramp(96000));
        let made = |f: Format| {
            let dir = g.dir.join("takes/Mixes");
            let _ = std::fs::remove_dir_all(&dir);
            g.rec.mix(f);
            wait(&g.rec, "the mix", || !g.rec.mixing.load(Relaxed));
            let p = std::fs::read_dir(&dir).ok().and_then(|mut d| d.next()).map(|e| e.unwrap().path());
            (p.map(|p| read_audio(&p, FS).unwrap().0), g.rec.take_message().unwrap())
        };
        let (l, said) = made(Format::Wav);
        assert!(l.unwrap().len() == 96000 && said.starts_with("Mix of the whole song"));
        g.rec.mark(30000.0, 70000.0);
        let (l, said) = made(Format::Wav);
        let l = l.unwrap();
        println!("{said}");
        assert!(l.len() == 40000 && said.starts_with("Mix of the box") && said.contains("0:00.8"));
        assert!((100..39700).step_by(99).all(|i| near(l[i], ramp(96000)[30000 + i])) && l[0] == 0.0 && l[39999] == 0.0);
        assert_eq!(made(Format::Mp3).0.unwrap().len(), 40000);
        g.rec.mark(100000.0, 120000.0);
        assert!(made(Format::Wav).1.contains("inside the box"));
        // changing the tempo doesn't move it off the music
        g.rec.set_bpm(90.0);
        assert_eq!(g.rec.marked(), Some((100000, 120000)));
        g.rec.unmark();
        assert_eq!(g.rec.marked(), None);
    }

    #[test]
    fn resampling_keeps_time_and_level() {
        for (from, to) in [(44100u32, 48000u32), (48000, 44100), (96000, 48000), (22050, 48000)] {
            let x: Vec<f32> = (0..from as usize * 2).map(|i| (std::f32::consts::TAU * 997.0 * i as f32 / from as f32).sin()).collect();
            let y = resample(&x, from, to);
            assert!((y.len() as i64 - to as i64 * 2).abs() <= 1);
            for i in (to as usize / 4..to as usize).step_by(777) {
                let want = (std::f64::consts::TAU * 997.0 * i as f64 / to as f64).sin() as f32;
                assert!((y[i] - want).abs() < 2e-3, "{from} to {to} at {i}: {} not {want}", y[i]);
            }
        }
    }

    #[test]
    fn reads_the_files_in_the_folder() {
        // JWALA_AUDIO: a folder of one recording in different formats
        let Ok(dir) = std::env::var("JWALA_AUDIO") else { return };
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let t = std::time::Instant::now();
            match read_audio(&e.path(), FS) {
                Ok((l, r)) => {
                    let hi = l.iter().position(|x| x.abs() > 0.2);
                    println!("{:?}: {} samples, stereo {}, first sound {:?}, peak {:.3}, {:.2} s", e.file_name(), l.len(), r.is_some(), hi, l.iter().fold(0.0f32, |m, x| m.max(x.abs())), t.elapsed().as_secs_f32())
                }
                Err(e2) => println!("{:?}: {e2}", e.file_name()),
            }
        }
    }
}
