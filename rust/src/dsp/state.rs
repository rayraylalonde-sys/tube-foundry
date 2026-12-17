//! A plain snapshot of every control, taken once per audio block. Keeps the DSP independent
//! of the plugin framework (the offline renderer fills it from a preset instead).

use super::convolver::{CabSetup, Mic};
use crate::spec::{self, MAX_FX_PARAMS};
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
pub struct AmpState {
    pub gain: f32,
    pub bass: f32,
    pub middle: f32,
    pub treble: f32,
    pub presence: f32,
    pub depth: f32,
    pub master: f32,
    /// `spec::CHANNELS`: 3 the WREN, 5 and 6 the KESTREL K-800's HIGH and LOW inputs, 9 and 10 the MYNA's NORMAL and
    /// OVERDRIVE.
    pub channel: u8,
    /// BRIGHT: the WREN's, and the KESTREL's own.
    pub bright: bool,
    pub k800_bright: bool,
    /// The acoustic channel's DECAY switch (see `dsp::acoustic`).
    pub decay: bool,
    /// The K-800's and the MYNA's STANDBY switch: the head is muted while it is on.
    pub standby: bool,
    /// The MYNA's own knobs (`spec::MYNA_KNOBS`), its NORMAL channel's BRIGHT and CRUNCH switches and its OVERDRIVE
    /// channel's BRIGHT (the panel's one BRIGHT toggle acts on the selected channel).
    pub myna: [f32; 10],
    pub myna_bright: bool,
    pub myna_crunch: bool,
    pub myna_od_bright: bool,
}

impl AmpState {
    /// `spec::retire_lead_ii` on a live state (a host automating the old channel 4).
    pub fn retire_lead_ii(&mut self) {
        if self.channel as i32 != spec::HIGAIN {
            return;
        }
        use spec::myna as m;
        let a = [self.gain, self.bass, self.middle, self.treble, self.presence, self.depth, self.master];
        for (v, i) in a.into_iter().zip([m::OVERDRIVE_GAIN, m::BASS, m::MIDDLE, m::TREBLE, m::PRESENCE, m::DEPTH, m::OVERDRIVE_VOLUME]) {
            self.myna[i] = v;
        }
        self.myna[m::MASTER] = 0.75;
        self.myna_od_bright = self.bright;
        self.channel = spec::MYNA_OVERDRIVE as u8;
    }
}

#[derive(Clone, Copy, Default)]
pub struct CabState {
    pub enabled: bool,
    /// The cab model and its mics.
    pub setup: CabSetup,
    /// The first mic's position, and its distance in units of 30 cm past the grille.
    pub mic_pos: f32,
    pub distance: f32,
    pub low_cut: f32,
    pub high_cut: f32,
}

impl CabState {
    /// `sel` is the cab model, MIC 1's type, MIC 2's (0 = off, else type + 1) and their speakers; `k` the knobs
    /// (`spec::CAB_KNOBS`).
    pub fn new(enabled: bool, sel: [u8; 5], flip: bool, k: impl Fn(usize) -> f32) -> Self {
        use spec::cab as c;
        let mic = |kind: u8, pos: usize, dist: usize, angle: usize| Mic { kind, pos: k(pos), cm: spec::mic_cm(k(dist)), angle: spec::mic_deg(k(angle)) };
        let setup = CabSetup {
            model: sel[0],
            speaker: [sel[3], sel[4]],
            mic: [mic(sel[1], c::POS, c::DISTANCE, c::ANGLE), mic(sel[2].saturating_sub(1), c::POS2, c::DISTANCE2, c::ANGLE2)],
            two: sel[2] > 0,
            blend: k(c::BLEND),
            flip,
        };
        CabState {
            enabled,
            setup: setup.settled(),
            mic_pos: k(c::POS),
            distance: (spec::mic_cm(k(c::DISTANCE)) - 1.0) / 30.0,
            low_cut: k(c::LOW_CUT),
            high_cut: k(c::HIGH_CUT),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct FxState {
    pub on: bool,
    pub p: [f32; MAX_FX_PARAMS],
}

/// The graphic EQ: band sliders, then LEVEL (see `spec::EQ_KNOBS`).
#[derive(Clone, Copy, Default)]
pub struct EqState {
    pub on: bool,
    pub p: [f32; spec::EQ_BANDS + 1],
}

#[derive(Clone, Copy, Default)]
pub struct RigState {
    pub input: f32,
    /// The level the amp is driven at (`spec::GUITAR`).
    pub guitar: f32,
    pub gate: f32,
    pub output: f32,
    pub amp: AmpState,
    pub cab: CabState,
    pub eq: EqState,
    pub pre: [FxState; 4],
    pub post: [FxState; 5],
    pub tuner_mute: bool,
}

impl RigState {
    /// Builds a state from a preset-style key map; anything missing uses its default
    /// (effects default to off), like `RigModel.Load` in the C# version.
    pub fn from_map(d: &HashMap<String, f32>) -> Self {
        let get = |k: &str, def: f32| d.get(k).copied().unwrap_or(def);
        let mut s = RigState {
            input: get("global.INPUT", spec::GLOBALS[0].default),
            // (settings from before 1.1 drove the amp with INPUT)
            guitar: get("global.GUITAR", get("global.INPUT", spec::GUITAR.default)),
            gate: get("global.GATE", spec::GLOBALS[1].default),
            output: get("global.OUTPUT", spec::GLOBALS[2].default),
            ..Default::default()
        };
        let a: Vec<f32> = spec::AMP_KNOBS.iter().map(|p| get(&format!("amp.{}", p.name), p.default)).collect();
        s.amp = AmpState {
            gain: a[0],
            bass: a[1],
            middle: a[2],
            treble: a[3],
            presence: a[4],
            depth: a[5],
            master: a[6],
            channel: get("amp.CHANNEL", spec::K800_HIGH as f32) as u8,
            bright: get("amp.BRIGHT", 0.0) > 0.5,
            k800_bright: get("amp.K800 BRIGHT", 0.0) > 0.5,
            decay: get("amp.DECAY", 0.0) > 0.5,
            standby: get("amp.STANDBY", 0.0) > 0.5,
            myna: std::array::from_fn(|i| get(&format!("myna.{}", spec::MYNA_KNOBS[i].name), spec::MYNA_KNOBS[i].default)),
            myna_bright: get("myna.BRIGHT", 0.0) > 0.5,
            myna_crunch: get("myna.CRUNCH", 0.0) > 0.5,
            myna_od_bright: get("myna.OD BRIGHT", 0.0) > 0.5,
        };
        s.amp.retire_lead_ii();
        let c: Vec<f32> = spec::CAB_KNOBS.iter().map(|p| get(&format!("cab.{}", p.name), p.default)).collect();
        let int = |k: &str, d: f32| get(k, d) as u8;
        let mics = [int("cab.MODEL", 0.0), int("cab.MIC 1", spec::MIC1_DEFAULT as f32), int("cab.MIC 2", spec::MIC2_DEFAULT as f32), int("cab.SPEAKER", 1.0), int("cab.SPEAKER 2", 0.0)];
        s.cab = CabState::new(get("cab.ON", 1.0) > 0.5, mics, get("cab.PHASE", 0.0) > 0.5, |i| c[i]);
        s.eq.on = get("eq.ON", 0.0) > 0.5;
        for (i, ps) in spec::EQ_KNOBS.iter().enumerate() {
            s.eq.p[i] = get(&format!("eq.{}", ps.name), ps.default);
        }
        for (fx, sp) in s.pre.iter_mut().zip(spec::PRE.iter()).chain(s.post.iter_mut().zip(spec::POST.iter())) {
            fx.on = get(&format!("{}.ON", sp.id), 0.0) > 0.5;
            for (i, ps) in sp.params.iter().enumerate() {
                fx.p[i] = get(&format!("{}.{}", sp.id, ps.name), ps.default);
            }
        }
        s
    }
}
