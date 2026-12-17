//! Static description of every control: ids, names, defaults and value formatting.
//! Shared by the plugin parameters, the presets and the UI.

/// Value formatter for a normalised 0..1 knob.
pub type Fmt = fn(f32) -> String;

pub struct ParamSpec {
    pub name: &'static str,
    pub default: f32,
    pub fmt: Fmt,
}

const fn p(name: &'static str, default: f32, fmt: Fmt) -> ParamSpec {
    ParamSpec { name, default, fmt }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Runs at the base rate before the amp (compressor).
    Mono,
    /// Runs inside the amp's 4x oversampled region (drives, fuzz).
    Oversampled,
    /// Stereo, after the cab.
    Stereo,
}

pub struct EffectSpec {
    pub id: &'static str,
    pub name: &'static str,
    /// Category caption under the pedal on the pedalboard pages.
    pub caption: &'static str,
    /// Double-width enclosure in the UI.
    pub wide: bool,
    pub has_tap: bool,
    pub slot: Slot,
    pub params: &'static [ParamSpec],
}

// ------------------------------------------------------------------ formatting helpers

pub fn log(v: f64, lo: f64, hi: f64) -> f64 {
    lo * (hi / lo).powf(v)
}
pub fn fmt_ms(ms: f64) -> String {
    if ms >= 1000.0 { format!("{:.2} s", ms / 1000.0) } else { format!("{:.0} ms", ms) }
}
pub fn fmt_hz(hz: f64) -> String {
    if hz >= 1000.0 { format!("{:.1} kHz", hz / 1000.0) } else { format!("{:.0} Hz", hz) }
}
pub fn ten(v: f32) -> String {
    format!("{:.1}", v * 10.0)
}
pub fn pct(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

pub fn delay_time_ms(v: f32) -> f64 {
    log(v as f64, 30.0, 1800.0)
}
pub fn doubler_delay_ms(v: f32) -> f64 {
    log(v as f64, 6.0, 45.0)
}
pub fn reverb_decay_s(v: f32) -> f64 {
    log(v as f64, 0.4, 25.0)
}

// ------------------------------------------------------------------ global / amp / cab

pub const GLOBALS: [ParamSpec; 3] = [
    p("INPUT", 0.5, |v| if v < 0.001 { "OFF".into() } else { ten(v) }),
    p("GATE", 0.25, |v| if v < 0.01 { "OFF".into() } else { format!("{:.0} dB", -80.0 + 50.0 * v) }),
    p("OUTPUT", 0.6, |v| format!("{:.1} dB", -40.0 + 46.0 * v)),
];

/// How strong the guitar is when it gets to the amp, which decides how hard it drives it. Not on the panel: it stays where it
/// was set, and INPUT turns the sound up and down around it without changing the amp's crunch (`loudness`).
pub const GUITAR: ParamSpec = p("GUITAR", 0.5, |v| format!("{:+.1} dB", guitar_db(v)));

pub fn guitar_db(guitar: f32) -> f32 {
    -12.0 + 24.0 * guitar
}

/// What INPUT does to the sound coming out: nothing where it equals `guitar`, up to 6 dB more above it, and down to silence
/// below it.
pub fn loudness(input: f32, guitar: f32) -> f64 {
    if input >= guitar {
        let up = (input - guitar) / (1.0 - guitar).max(1e-3);
        return 10f64.powf(6.0 * up as f64 / 20.0);
    }
    let t = (input / guitar).clamp(0.0, 1.0) as f64;
    10f64.powf(-40.0 * (1.0 - t) / 20.0) * (t * 20.0).min(1.0)
}

pub const AMP_KNOBS: [ParamSpec; 7] = [
    p("GAIN", 0.6, ten),
    p("BASS", 0.5, ten),
    p("MIDDLE", 0.6, ten),
    p("TREBLE", 0.6, ten),
    p("PRESENCE", 0.5, ten),
    p("DEPTH", 0.4, ten),
    p("MASTER", 0.5, ten),
];

/// The same knobs on the ACOUSTIC channel (see `dsp::acoustic`).
pub const ACOUSTIC_KNOB_NAMES: [&str; 7] = ["BODY", "BASS", "MID", "TREBLE", "AIR", "RESO", "LEVEL"];
pub const CHANNELS: [&str; 14] = ["-", "-", "-", "ACOUSTIC", "-", "BLACKIRON HIGH", "BLACKIRON LOW", "-", "-", "MOLTEN NORMAL", "MOLTEN OVERDRIVE", "-", "-", "-"];
/// The highest channel number.
pub const LAST_CHANNEL: i32 = CHANNELS.len() as i32 - 1;
/// Index of the ACOUSTIC channel.
pub const ACOUSTIC: i32 = 3;
/// Index of the LEAD II channel (the circuit-level high-gain preamp, see `dsp::amp_hg`). It comes
/// after ACOUSTIC so saved presets keep their channel numbers.
pub const HIGAIN: i32 = 4;

/// LEAD II is retired into the MYNA, whose OVERDRIVE channel is the same circuit: a state on channel 4 (an old preset,
/// a saved session, a host's automation) becomes MYNA OVERDRIVE with the ONYX knobs it used. GAIN, BASS, MIDDLE, TREBLE,
/// PRESENCE and DEPTH carry straight over; LEAD II's MASTER becomes OVERDRIVE VOLUME (the same taper, with the MYNA's
/// MASTER at 7.5, where it is 0 dB); BRIGHT becomes OVERDRIVE BRIGHT. The sound is unchanged.
pub fn retire_lead_ii(st: &mut std::collections::HashMap<String, f32>) {
    if st.get("amp.CHANNEL").map(|c| c.round() as i32) != Some(HIGAIN) {
        return;
    }
    let amp = |st: &std::collections::HashMap<String, f32>, i: usize| st.get(&format!("amp.{}", AMP_KNOBS[i].name)).copied().unwrap_or(AMP_KNOBS[i].default);
    let moves = [(0, myna::OVERDRIVE_GAIN), (1, myna::BASS), (2, myna::MIDDLE), (3, myna::TREBLE), (4, myna::PRESENCE), (5, myna::DEPTH), (6, myna::OVERDRIVE_VOLUME)];
    for (a, m) in moves {
        let v = amp(st, a);
        st.insert(format!("myna.{}", MYNA_KNOBS[m].name), v);
    }
    st.insert(format!("myna.{}", MYNA_KNOBS[myna::MASTER].name), 0.75);
    let bright = st.get("amp.BRIGHT").copied().unwrap_or(0.0);
    st.insert("myna.OD BRIGHT".into(), bright);
    st.insert("amp.CHANNEL".into(), MYNA_OVERDRIVE as f32);
}

/// The channel that stands in for `channel`. Only the WREN's, the K-800's and the MYNA's are played; the numbers of the
/// heads this build doesn't have (the Onyx, the ORIOLE-100 and the NIGHTJAR) go to the nearest MYNA channel, so a preset
/// saved on one of them still opens.
pub fn live_channel(channel: i32) -> i32 {
    match channel {
        ACOUSTIC | K800_HIGH | K800_LOW | MYNA_NORMAL | MYNA_OVERDRIVE => channel,
        0 | 1 | 7 | 11 | 12 => MYNA_NORMAL,
        _ => MYNA_OVERDRIVE,
    }
}

/// Brings a saved state up to date: LEAD II's knobs to the MYNA's, and removed channels to the one standing in.
pub fn update_state(st: &mut std::collections::HashMap<String, f32>) {
    retire_lead_ii(st);
    if let Some(c) = st.get_mut("amp.CHANNEL") {
        *c = live_channel(c.round() as i32) as f32;
    }
}

/// The KESTREL K-800 head (see `dsp::amp_k800`), a second amp on the amp page. Its HIGH and LOW
/// input jacks are its channels; they come after the Onyx head's so saved presets keep theirs.
pub const K800_HIGH: i32 = 5;
pub const K800_LOW: i32 = 6;

/// Whether `channel` is one of the KESTREL K-800's.
pub fn is_k800(channel: i32) -> bool {
    (K800_HIGH..=K800_LOW).contains(&channel)
}

/// The MYNA head (see `dsp::amp_myna`): its NORMAL and OVERDRIVE channels, after the ORIOLE's.
pub const MYNA_NORMAL: i32 = 9;
pub const MYNA_OVERDRIVE: i32 = 10;

/// Whether `channel` is one of the MYNA's.
pub fn is_myna(channel: i32) -> bool {
    (MYNA_NORMAL..=MYNA_OVERDRIVE).contains(&channel)
}

/// The amp page's heads, in the order the HEAD dropdown lists them.
pub const HEAD_MYNA: usize = 0;
pub const HEAD_K800: usize = 1;
/// The WREN acoustic head: the ACOUSTIC channel.
pub const HEAD_WREN: usize = 2;

/// The head that plays `channel`.
pub fn head_of(channel: i32) -> usize {
    match live_channel(channel) {
        ACOUSTIC => HEAD_WREN,
        c if is_k800(c) => HEAD_K800,
        _ => HEAD_MYNA,
    }
}

/// The K-800's faceplate knobs, left to right, as `AMP_KNOBS` indices with their labels. It has no
/// DEPTH; its PREAMP is the GAIN knob.
pub const K800_KNOBS: [(usize, &str); 6] = [(4, "PRESENCE"), (1, "BASS"), (2, "MIDDLE"), (3, "TREBLE"), (6, "MASTER"), (0, "PREAMP")];

/// The MYNA's own knobs (preset keys "myna.<NAME>"): each channel's GAIN and VOLUME, the shared tone stack, the power
/// amp's PRESENCE and DEPTH, and a MASTER for both channels. Separate from `AMP_KNOBS` for the same reason as the
/// ORIOLE's: the real head keeps both channels' settings at once. Its BRIGHT and CRUNCH switches are "myna.BRIGHT" and
/// "myna.CRUNCH"; its STANDBY is "amp.STANDBY".
pub const MYNA_KNOBS: [ParamSpec; 10] = [
    p("NORMAL GAIN", 0.35, ten),
    p("NORMAL VOLUME", 0.55, ten),
    p("OVERDRIVE GAIN", 0.6, ten),
    p("OVERDRIVE VOLUME", 0.5, ten),
    p("BASS", 0.5, ten),
    p("MIDDLE", 0.55, ten),
    p("TREBLE", 0.6, ten),
    p("PRESENCE", 0.5, ten),
    p("DEPTH", 0.4, ten),
    p("MASTER", 0.75, ten),
];
/// `MYNA_KNOBS` indices.
pub mod myna {
    pub const NORMAL_GAIN: usize = 0;
    pub const NORMAL_VOLUME: usize = 1;
    pub const OVERDRIVE_GAIN: usize = 2;
    pub const OVERDRIVE_VOLUME: usize = 3;
    pub const BASS: usize = 4;
    pub const MIDDLE: usize = 5;
    pub const TREBLE: usize = 6;
    pub const PRESENCE: usize = 7;
    pub const DEPTH: usize = 8;
    pub const MASTER: usize = 9;
}

/// Indices into `CAB_KNOBS`.
pub mod cab {
    pub const POS: usize = 0;
    pub const DISTANCE: usize = 1;
    pub const LOW_CUT: usize = 2;
    pub const HIGH_CUT: usize = 3;
    pub const ANGLE: usize = 4;
    pub const POS2: usize = 5;
    pub const DISTANCE2: usize = 6;
    pub const ANGLE2: usize = 7;
    pub const BLEND: usize = 8;
    pub const COUNT: usize = 9;
}

/// A mic's distance from the grille: 1 to 64 cm, finest close up.
pub fn mic_cm(v: f32) -> f32 {
    1.0 + 30.0 * v + 33.0 * v.powi(4)
}

/// A mic's angle off the speaker's axis.
pub fn mic_deg(v: f32) -> f32 {
    60.0 * v
}

fn fmt_pos(v: f32) -> String {
    (if v < 0.12 { "DUST CAP" } else if v < 0.42 { "CAP SEAM" } else if v < 0.75 { "CONE" } else { "CONE EDGE" }).into()
}

fn fmt_angle(v: f32) -> String {
    if v < 0.01 { "ON AXIS".into() } else { format!("{:.0}°", mic_deg(v)) }
}

/// The mic types: what the buttons say, and the mic each is modelled on.
pub const MICS: [(&str, &str); 5] = [
    ("57", "SM57: bite and attack"),
    ("421", "MD 421: fuller, more mids"),
    ("609", "e609: flat on the grille, rounder"),
    ("121", "R-121 ribbon: weight, smooth top"),
    ("414", "C414 condenser: flat, open"),
];
/// MIC 1 (on the left) is a ribbon by default. MIC 2 (on the right) is 0 for off, else the type + 1: a 57.
pub const MIC1_DEFAULT: i32 = 3;
pub const MIC2_DEFAULT: i32 = 1;

pub const CAB_KNOBS: [ParamSpec; cab::COUNT] = [
    p("MIC POS", 0.5, fmt_pos),
    p("DISTANCE", 0.15, |v| format!("{:.0} cm", mic_cm(v))),
    p("LOW CUT", 0.15, |v| fmt_hz(20.0 * 15f64.powf(v as f64))),
    p("HIGH CUT", 0.8, |v| if v > 0.98 { "OFF".into() } else { fmt_hz(3000.0 * (20000.0f64 / 3000.0).powf(v as f64)) }),
    p("ANGLE", 0.0, fmt_angle),
    p("MIC 2 POS", 0.3, fmt_pos),
    p("MIC 2 DISTANCE", 0.15, |v| format!("{:.0} cm", mic_cm(v))),
    p("MIC 2 ANGLE", 0.0, fmt_angle),
    p("BLEND", 0.7, |v| format!("{:.0} / {:.0}", 100.0 * (1.0 - v), 100.0 * v)),
];

/// In the order they were added: saved settings hold the index.
pub const CAB_MODELS: [&str; 6] = ["4x12 V30", "2x12 ALNICO", "1x12 OPEN", "USER IR", "4x12 OPEN", "2x12 V30"];

// ------------------------------------------------------------------ graphic EQ (after the cab)

/// Number of EQ bands; `EQ_KNOBS` has one more slider, LEVEL.
pub const EQ_BANDS: usize = 9;
/// Centre frequencies, one octave apart.
pub const EQ_FREQS: [f64; EQ_BANDS] = [63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// Slider travel in each direction.
pub const EQ_RANGE_DB: f64 = 12.0;

/// Slider value (0..1, centre = flat) to dB.
pub fn eq_db(v: f32) -> f64 {
    (v as f64 * 2.0 - 1.0) * EQ_RANGE_DB
}
pub fn fmt_db(v: f32) -> String {
    let d = eq_db(v);
    if d.abs() < 0.05 { "0.0 dB".into() } else { format!("{:+.1} dB", d) }
}

pub const EQ_KNOBS: [ParamSpec; EQ_BANDS + 1] = [
    p("63", 0.5, fmt_db),
    p("125", 0.5, fmt_db),
    p("250", 0.5, fmt_db),
    p("500", 0.5, fmt_db),
    p("1K", 0.5, fmt_db),
    p("2K", 0.5, fmt_db),
    p("4K", 0.5, fmt_db),
    p("8K", 0.5, fmt_db),
    p("16K", 0.5, fmt_db),
    p("LEVEL", 0.5, fmt_db),
];

// ------------------------------------------------------------------ effects

/// RANGE on the octave pedal: 0 = one octave, 1 = one and two together, 2 = two octaves.
pub fn octave_range(v: f32) -> usize {
    if v < 1.0 / 3.0 { 0 } else if v < 2.0 / 3.0 { 1 } else { 2 }
}

/// MODE on the wah: the knob works the treadle, the playing does, or an oscillator does.
pub const WAH_PEDAL: usize = 0;
pub const WAH_TOUCH: usize = 1;
pub const WAH_AUTO: usize = 2;
pub fn wah_mode(v: f32) -> usize {
    if v < 1.0 / 3.0 { WAH_PEDAL } else if v < 2.0 / 3.0 { WAH_TOUCH } else { WAH_AUTO }
}
/// RATE on the wah: sweeps per second in AUTO.
pub const WAH_RATE: (f64, f64) = (0.25, 8.0);
pub fn wah_rate_hz(v: f32) -> f64 {
    log(v as f64, WAH_RATE.0, WAH_RATE.1)
}

/// In signal order: each pedal plays into the one on its right.
pub const PRE: [EffectSpec; 4] = [
    EffectSpec {
        id: "comp", name: "SQUEEZE", caption: "COMPRESSOR", wide: false, has_tap: false, slot: Slot::Mono,
        params: &[p("SUSTAIN", 0.5, ten), p("ATTACK", 0.35, ten), p("LEVEL", 0.5, ten), p("BLEND", 1.0, pct)],
    },
    EffectSpec {
        id: "octave", name: "OCTAVE TWIN", caption: "OCTAVE", wide: false, has_tap: false, slot: Slot::Mono,
        params: &[
            p("DOWN", 0.6, ten),
            p("UP", 0.0, ten),
            p("RANGE", 0.0, |v| ["1 OCTAVE", "1 + 2 OCTAVES", "2 OCTAVES"][octave_range(v)].into()),
            p("DRY", 0.75, |v| if v < 0.01 { "OFF (100% wet)".into() } else { ten(v) }),
        ],
    },
    EffectSpec {
        id: "wah", name: "AUTO WAH", caption: "WAH", wide: false, has_tap: true, slot: Slot::Mono,
        params: &[
            p("PEDAL", 0.5, ten),
            p("MODE", 1.0, |v| ["PEDAL", "TOUCH", "AUTO"][wah_mode(v)].into()),
            p("RATE", 0.5, |v| format!("{:.2} Hz · {:.0} BPM", wah_rate_hz(v), 60.0 * wah_rate_hz(v))),
            p("SENS", 0.7, ten),
        ],
    },
    EffectSpec {
        id: "od", name: "GREEN DRIVE", caption: "OVERDRIVE", wide: false, has_tap: false, slot: Slot::Oversampled,
        params: &[p("DRIVE", 0.35, ten), p("TONE", 0.5, ten), p("LEVEL", 0.6, ten)],
    },
];

pub const POST: [EffectSpec; 5] = [
    EffectSpec {
        id: "doubler", name: "DOUBLER", caption: "DOUBLER", wide: false, has_tap: false, slot: Slot::Stereo,
        params: &[
            p("AMOUNT", 0.5, pct),
            p("DELAY", 0.35, |v| format!("{:.0} ms", doubler_delay_ms(v))),
            p("WIDTH", 1.0, pct),
            p("MIX", 0.85, pct),
        ],
    },
    EffectSpec {
        id: "chorus", name: "TRI CHORUS", caption: "CHORUS", wide: false, has_tap: false, slot: Slot::Stereo,
        params: &[p("RATE", 0.3, |v| format!("{:.2} Hz", log(v as f64, 0.08, 6.0))), p("DEPTH", 0.5, ten), p("MIX", 0.5, pct)],
    },
    EffectSpec {
        id: "phaser", name: "PHASE 6", caption: "PHASER", wide: false, has_tap: false, slot: Slot::Stereo,
        params: &[
            p("RATE", 0.25, |v| format!("{:.2} Hz", log(v as f64, 0.05, 8.0))),
            p("DEPTH", 0.75, ten),
            p("RESO", 0.4, ten),
            p("MIX", 0.5, pct),
        ],
    },
    EffectSpec {
        id: "delay", name: "TAPE ECHO", caption: "DELAY", wide: true, has_tap: true, slot: Slot::Stereo,
        params: &[
            p("TIME", 0.6, |v| fmt_ms(delay_time_ms(v))),
            p("FEEDBACK", 0.38, pct),
            p("MIX", 0.3, pct),
            p("TONE", 0.55, ten),
            p("MOD", 0.3, ten),
            p("SPREAD", 0.6, pct),
            p("DUCK", 0.0, ten),
            p("DIFFUSE", 0.4, ten),
        ],
    },
    EffectSpec {
        id: "reverb", name: "CATHEDRAL", caption: "REVERB", wide: true, has_tap: false, slot: Slot::Stereo,
        params: &[
            p("DECAY", 0.45, |v| format!("{:.1} s", reverb_decay_s(v))),
            p("PREDELAY", 0.15, |v| format!("{:.0} ms", v * 200.0)),
            p("SIZE", 0.6, ten),
            p("TONE", 0.5, ten),
            p("MOD", 0.4, ten),
            p("SHIMMER", 0.0, pct),
            p("MIX", 0.3, pct),
        ],
    },
];

/// Most knobs any effect has.
pub const MAX_FX_PARAMS: usize = 8;
