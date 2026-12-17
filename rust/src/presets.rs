//! Factory presets and user presets. User presets are JSON key→value maps in
//! `app_dir()/presets`.

use std::collections::HashMap;
use std::path::PathBuf;

pub type State = HashMap<String, f32>;

/// Factory presets: partial states; unspecified values use defaults, effects off.
pub const FACTORY: [(&str, &str); 20] = [
    ("Init", "amp.CHANNEL=5 amp.GAIN=0.5 amp.BASS=0.5 amp.MIDDLE=0.5 amp.TREBLE=0.5 amp.PRESENCE=0.5 amp.MASTER=0.5"),
    ("Blackiron Clean", "amp.CHANNEL=6 amp.GAIN=0.15 amp.BASS=0.55 amp.MIDDLE=0.6 amp.TREBLE=0.5 amp.PRESENCE=0.4 amp.MASTER=0.8"),
    ("Blackiron Crunch", "amp.CHANNEL=5 amp.GAIN=0.65 amp.BASS=0.5 amp.MIDDLE=0.65 amp.TREBLE=0.5 amp.PRESENCE=0.45 amp.MASTER=0.6"),
    ("Blackiron Cranked", "amp.CHANNEL=5 amp.GAIN=0.5 amp.BASS=0.45 amp.MIDDLE=0.65 amp.TREBLE=0.5 amp.PRESENCE=0.4 amp.MASTER=0.8"),
    ("Blackiron Lead", "amp.CHANNEL=5 amp.GAIN=0.9 amp.BASS=0.45 amp.MIDDLE=0.7 amp.TREBLE=0.45 amp.PRESENCE=0.4 amp.MASTER=0.6 od.ON=1 od.DRIVE=0 od.LEVEL=0.7 od.TONE=0.5"),
    ("Molten Clean", "amp.CHANNEL=9 myna.NORMAL GAIN=0.35 myna.NORMAL VOLUME=0.85 myna.BASS=0.5 myna.MIDDLE=0.6 myna.TREBLE=0.5 myna.PRESENCE=0.45 myna.MASTER=0.75"),
    ("Molten Crunch", "amp.CHANNEL=9 myna.CRUNCH=1 myna.NORMAL GAIN=0.5 myna.NORMAL VOLUME=0.5 myna.BASS=0.55 myna.MIDDLE=0.6 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.MASTER=0.75"),
    ("Molten Rhythm", "amp.CHANNEL=10 myna.OVERDRIVE GAIN=0.6 myna.OVERDRIVE VOLUME=0.5 myna.BASS=0.5 myna.MIDDLE=0.55 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.DEPTH=0.5 myna.MASTER=0.75"),
    ("Molten Lead", "amp.CHANNEL=10 myna.OVERDRIVE GAIN=0.8 myna.OVERDRIVE VOLUME=0.5 myna.BASS=0.5 myna.MIDDLE=0.65 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.DEPTH=0.5 myna.MASTER=0.75"),
    ("Molten Solo", "amp.CHANNEL=10 myna.OVERDRIVE GAIN=0.85 myna.OVERDRIVE VOLUME=0.5 myna.BASS=0.5 myna.MIDDLE=0.65 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.DEPTH=0.4 myna.MASTER=0.75 delay.ON=1 delay.TIME=0.62 delay.FEEDBACK=0.35 delay.MIX=0.2 reverb.ON=1 reverb.MIX=0.2"),
    ("Real 100W Clean", "amp.CHANNEL=9 cab.MODEL=4 myna.BASS=0.5 myna.MIDDLE=0.5 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.DEPTH=0.5 myna.NORMAL GAIN=0.5 myna.NORMAL VOLUME=0.5 myna.MASTER=0.8"),
    ("Real 100W Crunch", "amp.CHANNEL=9 cab.MODEL=4 myna.CRUNCH=1 myna.BASS=0.5 myna.MIDDLE=0.5 myna.TREBLE=0.5 myna.PRESENCE=0.5 myna.DEPTH=0.5 myna.NORMAL GAIN=0.5 myna.NORMAL VOLUME=0.5 myna.MASTER=0.8"),
    ("Touch Wah", "amp.CHANNEL=9 myna.NORMAL GAIN=0.4 myna.NORMAL VOLUME=0.6 myna.MIDDLE=0.6 myna.TREBLE=0.5 myna.MASTER=0.75 wah.ON=1 wah.PEDAL=0.2 wah.MODE=0.5 wah.SENS=0.7"),
    ("Auto Wah", "amp.CHANNEL=5 amp.GAIN=0.6 amp.MIDDLE=0.6 amp.TREBLE=0.5 amp.MASTER=0.6 wah.ON=1 wah.PEDAL=0.5 wah.MODE=1 wah.RATE=0.6 wah.SENS=0.7"),
    ("Octave Down", "amp.CHANNEL=5 amp.GAIN=0.6 amp.MIDDLE=0.6 amp.TREBLE=0.5 amp.MASTER=0.6 octave.ON=1 octave.DOWN=0.65 octave.UP=0 octave.DRY=0.75"),
    ("Twelve String", "amp.CHANNEL=9 myna.NORMAL GAIN=0.35 myna.NORMAL VOLUME=0.85 myna.MIDDLE=0.6 myna.TREBLE=0.5 myna.MASTER=0.75 octave.ON=1 octave.DOWN=0 octave.UP=0.5 octave.DRY=0.75 reverb.ON=1 reverb.MIX=0.15"),
    ("Acoustic 1", "amp.BASS=0 amp.CHANNEL=3 amp.DEPTH=0 amp.GAIN=0.56 amp.MIDDLE=0 amp.PRESENCE=0.45 amp.TREBLE=0.73 cab.ON=0 comp.ATTACK=0.6 comp.LEVEL=0.35 comp.ON=1 comp.SUSTAIN=0.25 reverb.DECAY=0.2 reverb.MIX=0.32 reverb.MOD=0.2 reverb.ON=1 reverb.PREDELAY=0.05 reverb.SIZE=0.5"),
    ("Acoustic 2", "amp.BASS=0.2 amp.CHANNEL=3 amp.DEPTH=0 amp.GAIN=0.85 amp.MIDDLE=0.87 amp.PRESENCE=0.36 amp.TREBLE=1 cab.ON=0 comp.ATTACK=0.6 comp.LEVEL=0.35 comp.ON=1 comp.SUSTAIN=0.25 reverb.DECAY=0.35 reverb.MIX=0.35 reverb.MOD=0.2 reverb.ON=1 reverb.PREDELAY=0.05 reverb.SIZE=0.5"),
    ("Acoustic 3", "amp.CHANNEL=3 amp.DECAY=1 amp.DEPTH=0.5 amp.GAIN=0.5 amp.MIDDLE=0.5 amp.PRESENCE=0.4 amp.TREBLE=0.5 cab.ON=0 comp.ATTACK=0.6 comp.LEVEL=0.35 comp.ON=1 comp.SUSTAIN=0.25 reverb.DECAY=0.35 reverb.MIX=0.15 reverb.MOD=0.2 reverb.ON=1 reverb.PREDELAY=0.05 reverb.SIZE=0.5"),
    ("Acoustic Lake", "amp.BASS=0.625 amp.BRIGHT=1 amp.CHANNEL=3 amp.DEPTH=0.8 amp.GAIN=0.763 amp.MASTER=0.458 amp.MIDDLE=0.537 amp.PRESENCE=0.678 amp.TREBLE=0.657 cab.DISTANCE=0.12 cab.HIGH CUT=1 cab.LOW CUT=0 cab.MIC POS=0.24 delay.ON=1 eq.125=0.836 eq.16K=0.794 eq.1K=0.164 eq.250=0.794 eq.2K=0.193 eq.4K=0.296 eq.500=0.675 eq.63=0.754 eq.8K=0.689 reverb.DECAY=0.62 reverb.MIX=0.663 reverb.ON=1 reverb.PREDELAY=0.34 reverb.SHIMMER=1 reverb.TONE=0.7"),
];

/// Parses "key=value key=value"; keys may contain spaces ("cab.MIC POS"), so split on '=' boundaries.
pub fn parse_spec(spec: &str) -> State {
    let mut d = State::new();
    if spec.trim().is_empty() {
        return d;
    }
    let parts: Vec<&str> = spec.split('=').collect();
    let mut key = parts[0].to_string();
    for (i, seg) in parts.iter().enumerate().skip(1) {
        let sp = if i < parts.len() - 1 { seg.find(' ') } else { None };
        let val = match sp {
            Some(sp) => &seg[..sp],
            None => seg,
        };
        if let Ok(v) = val.trim().parse::<f32>() {
            d.insert(key.trim().to_string(), v);
        }
        if let Some(sp) = sp {
            key = seg[sp + 1..].to_string();
        }
    }
    d
}

/// Factory presets renamed, when LEAD II was retired into what is now the MOLTEN and when the amps got their Tube Foundry
/// names: (old name, new name).
const RENAMED: [(&str, &str); 11] = [
    ("Lead II Rhythm", "Molten Rhythm"), ("Lead II Solo", "Molten Solo"),
    ("Kestrel Clean", "Blackiron Clean"), ("Kestrel Crunch", "Blackiron Crunch"), ("Kestrel Cranked", "Blackiron Cranked"), ("Kestrel Lead", "Blackiron Lead"),
    ("Myna Clean", "Molten Clean"), ("Myna Crunch", "Molten Crunch"), ("Myna Rhythm", "Molten Rhythm"), ("Myna Lead", "Molten Lead"), ("Myna Solo", "Molten Solo"),
];

/// A factory preset's current name, for a name saved before it was renamed.
pub fn current_name(name: &str) -> &str {
    RENAMED.iter().find(|(old, _)| old.eq_ignore_ascii_case(name)).map(|(_, new)| *new).unwrap_or(name)
}

pub fn factory(name: &str) -> Option<State> {
    let name = current_name(name);
    FACTORY.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, s)| parse_spec(s))
}

pub fn is_factory(name: &str) -> bool {
    FACTORY.iter().any(|(n, _)| *n == name)
}

/// Where presets and settings are kept, apart from the original Jwala's: `%AppData%\\Tube Foundry` on Windows,
/// `~/.config/Tube Foundry` elsewhere. (The original falls back to the temp folder there, which is emptied at every
/// reboot, taking the presets with it.)
pub fn app_dir() -> PathBuf {
    let home = || std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"));
    ["APPDATA", "XDG_CONFIG_HOME"]
        .iter()
        .find_map(|v| std::env::var_os(v).filter(|d| !d.is_empty()).map(PathBuf::from))
        .or_else(home)
        .unwrap_or_else(std::env::temp_dir)
        .join("Tube Foundry")
}

/// The user's music folder, where the recorder keeps its takes.
pub fn music_dir() -> PathBuf {
    let home = ["HOME", "USERPROFILE"].iter().find_map(|v| std::env::var_os(v).filter(|d| !d.is_empty())).map(PathBuf::from).unwrap_or_else(app_dir);
    let music = home.join("Music");
    if music.is_dir() { music } else { home }
}

fn user_dir() -> PathBuf {
    app_dir().join("presets")
}

pub fn user_names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(user_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

pub fn load_user(name: &str) -> Option<State> {
    let text = std::fs::read_to_string(user_dir().join(format!("{name}.json"))).ok()?;
    let mut st: State = serde_json::from_str(&text).ok()?;
    crate::spec::update_state(&mut st);
    upgrade(&mut st);
    Some(st)
}

/// Brings settings saved by an earlier rebuild up to date, keeping how they sound.
pub fn upgrade(st: &mut State) {
    lift_treble(st);
    split_mics(st);
    from_1_1(st);
}

/// 1.1 drove the amp at a hidden level (GUITAR) and used INPUT only as a volume. INPUT drives the amp again: it takes
/// GUITAR's place, and OUTPUT makes up the volume INPUT was giving, so the sound is the same.
fn from_1_1(st: &mut State) {
    let Some(guitar) = st.remove("global.GUITAR") else { return };
    let Some(input) = st.insert("global.INPUT".into(), guitar) else { return };
    if let Some(out) = st.get_mut("global.OUTPUT") {
        let loud = crate::spec::loudness_1_1(input, guitar);
        *out = if loud <= 0.0 { 0.0 } else { (*out + (20.0 * loud.log10()) as f32 / 46.0).clamp(0.0, 1.0) };
    }
}

/// Settings saved when both mics were on one speaker (up to rebuild.3): the pair swaps over, so that MIC 1 is the one on the
/// left, and its mic goes on the speaker next to the other's. Full states only.
fn split_mics(st: &mut State) {
    if !st.contains_key("cab.DISTANCE") || st.contains_key("cab.SPEAKER 2") {
        return;
    }
    // switching from an acoustic preset to another head used to leave the cab off
    if st.get("cab.ON") == Some(&0.0) && st.get("amp.CHANNEL").is_some_and(|&c| c != crate::spec::ACOUSTIC as f32) {
        st.insert("cab.ON".into(), 1.0);
    }
    let get = |k: &str, d: f32| st.get(k).copied().unwrap_or(d);
    let (one, two) = (get("cab.MIC 1", 0.0), get("cab.MIC 2", 4.0));
    let at = get("cab.SPEAKER", 0.0);
    let mut new = vec![("cab.SPEAKER 2", at), ("cab.SPEAKER", if at as i32 % 2 == 0 { at + 1.0 } else { at - 1.0 })];
    if two > 0.0 {
        new.extend([("cab.MIC 1", two - 1.0), ("cab.MIC 2", one + 1.0), ("cab.BLEND", 1.0 - get("cab.BLEND", 0.3))]);
        new.extend([("cab.MIC POS", get("cab.MIC 2 POS", 0.5)), ("cab.MIC 2 POS", get("cab.MIC POS", 0.3))]);
        new.extend([("cab.DISTANCE", get("cab.MIC 2 DISTANCE", 0.15)), ("cab.MIC 2 DISTANCE", get("cab.DISTANCE", 0.15))]);
        new.extend([("cab.ANGLE", get("cab.MIC 2 ANGLE", 0.0)), ("cab.MIC 2 ANGLE", get("cab.ANGLE", 0.0))]);
    } else {
        new.extend([("cab.MIC 1", one), ("cab.BLEND", get("cab.BLEND", 0.7))]);
    }
    st.extend(new.into_iter().map(|(k, v)| (k.to_string(), v)));
}

/// Settings saved before TREBLE was recentred (rebuild.3: the amps are 4 dB darker on top, the WREN 6 dB): turns the knobs up
/// so they sound as they did, as far as the knobs go. Full states only; those have every cab knob.
fn lift_treble(st: &mut State) {
    if !st.contains_key("cab.DISTANCE") || st.contains_key("cab.BLEND") {
        return;
    }
    let wren = st.get("amp.CHANNEL").copied() == Some(crate::spec::ACOUSTIC as f32);
    for (k, up) in [("amp.TREBLE", if wren { 0.3 } else { 0.35 }), ("myna.TREBLE", 0.35)] {
        if let Some(v) = st.get_mut(k) {
            *v = (*v + up).min(1.0);
        }
    }
}

/// Strips characters that can't be in a file name.
pub fn safe_name(n: &str) -> String {
    n.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c) && !c.is_control()).collect::<String>().trim().to_string()
}

pub fn save_user(name: &str, st: &State) -> std::io::Result<()> {
    std::fs::create_dir_all(user_dir())?;
    let mut sorted: Vec<(&String, &f32)> = st.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let map: serde_json::Map<String, serde_json::Value> = sorted.into_iter().map(|(k, v)| (k.clone(), serde_json::json!(*v))).collect();
    std::fs::write(user_dir().join(format!("{}.json", safe_name(name))), serde_json::to_string_pretty(&map)?)
}

pub fn delete_user(name: &str) {
    let _ = std::fs::remove_file(user_dir().join(format!("{name}.json")));
}

/// All preset names in browse order: factory first, then user.
pub fn all_names() -> Vec<String> {
    FACTORY.iter().map(|(n, _)| n.to_string()).chain(user_names()).collect()
}

/// Factory or user preset by name.
pub fn get(name: &str) -> Option<State> {
    if is_factory(current_name(name)) { factory(name) } else { load_user(name) }
}

