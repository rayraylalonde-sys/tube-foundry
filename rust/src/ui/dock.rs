//! The recorder's dock: a slim transport bar along the bottom of every page, and the eight tracks that slide up from it.
//! The page above is drawn smaller to make room (`page_view`).

use super::pages::{button, hot, pressed, with, ACCENT, DIM, HEADER, TEXT, WARN};
use super::painter::{rgb, rgba, with_alpha, Color, Painter, Rect};
use super::text::Font;
use super::{App, Hit};
use crate::standalone::recorder::{self, clock, Clip, Format, Recorder, State, TRACKS};
use std::sync::atomic::Ordering::Relaxed;

pub const BAR: f32 = 46.0;
const RULER: f32 = 31.0;
const LANE: f32 = 32.0;
const TRACKS_H: f32 = RULER + LANE * TRACKS as f32 + 6.0;
/// The controls left of the waveforms.
pub const STRIP: f32 = 476.0;
/// Pages are laid out at least this tall, and shrunk to fit what there is.
const MIN_PAGE: f32 = 604.0;

/// The box on the ruler.
const BLUE: Color = [1.0, 0.66, 0.26, 1.0];
const RED: Color = [0.92, 0.26, 0.22, 1.0];
const COLORS: [Color; TRACKS] = [
    [0.78, 0.30, 0.23, 1.0], [0.31, 0.52, 0.73, 1.0], [0.82, 0.60, 0.20, 1.0], [0.25, 0.59, 0.41, 1.0],
    [0.58, 0.38, 0.72, 1.0], [0.22, 0.62, 0.64, 1.0], [0.80, 0.40, 0.56, 1.0], [0.58, 0.60, 0.26, 1.0],
];

/// A control in the dock.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Rec {
    Toggle,
    Home,
    Play,
    Record,
    Loop,
    Click,
    CountIn,
    SyncFx,
    Bpm,
    BpmDown,
    BpmUp,
    Tap,
    Signature,
    ClickLevel,
    Undo,
    Folder,
    Arm(u8),
    /// The interface's input the track records.
    Input(u8),
    /// The RENDER menu, and what it offers.
    Render,
    RenderAs(Format),
    Mute(u8),
    Solo(u8),
    Level(u8),
    Pan(u8),
    Mono(u8),
    Load(u8),
    Snap,
    Ruler,
    Lane(u8),
    /// A line of the menu a right click on a track opens.
    Act(Act),
}

/// What that menu does to the track: with the part in the box, or without a box (`Cut`, `Copy` and `Delete`) all of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Act {
    Trim,
    /// So many times in a row.
    Loop(u8),
    Cut,
    Copy,
    Paste,
    Delete,
}

/// How much of the window the dock takes.
pub fn height(app: &App) -> f32 {
    if app.recorder().is_none() { 0.0 } else { BAR + (TRACKS_H * ease(app.dock)).round() }
}

fn ease(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// The area pages are laid out in, and the scale they are drawn at.
pub fn page_view(app: &App) -> (Rect, f32) {
    let (w, h) = app.size();
    let room = (h - HEADER - height(app)).max(60.0);
    let s = (room / MIN_PAGE).min(1.0);
    (Rect::new(0.0, HEADER, w / s, room / s), s)
}

/// The stretch of timeline in view: its first sample and its length.
pub fn view(app: &App, rec: &Recorder) -> (f64, f64) {
    if let Some(v) = app.rec_view {
        return v;
    }
    let bar = rec.bar();
    let live = { let l = rec.live.lock().unwrap(); l.0 + (l.1.len() * recorder::PEAK) as i64 };
    let end = rec.end().max(rec.loop_b.load(Relaxed)).max(rec.pos()).max(live) as f64 * 1.02;
    (0.0, (end / (4.0 * bar)).ceil().max(4.0) * 4.0 * bar)
}

/// Where the waveforms are.
pub fn lanes(app: &App) -> Rect {
    let (w, h) = app.size();
    Rect::new(STRIP, h - height(app), w - STRIP - 14.0, TRACKS_H)
}

/// The place on the timeline under `x`, snapped to `snap` samples if not 0.
pub fn time_at(app: &App, rec: &Recorder, x: f32, snap: f64) -> f64 {
    let (a, len) = view(app, rec);
    let l = lanes(app);
    let t = (a + ((x - l.x) / l.w).clamp(0.0, 1.0) as f64 * len).max(0.0);
    if snap > 0.0 { (t / snap).round() * snap } else { t }
}

/// The track at a height in the window, with the dock open.
pub fn track_at(app: &App, y: f32) -> Option<usize> {
    let k = ((y - lanes(app).y - RULER) / LANE).floor();
    (app.dock == 1.0 && k >= 0.0 && k < TRACKS as f32).then_some(k as usize)
}

pub fn draw(app: &mut App, p: &mut Painter) {
    let Some(rec) = app.recorder().cloned() else { return };
    let (w, h) = app.size();
    let dock = Rect::new(0.0, h - height(app), w, height(app));
    app.hits.push((dock, Hit::Block));
    if app.dock > 0.0 {
        p.push_clip(Rect::new(0.0, dock.y - 14.0, w, dock.h - BAR + 14.0));
        p.grad(Rect::new(0.0, dock.y - 14.0, w, 14.0), 0.0, rgba(0, 0, 0, 0), rgba(0, 0, 0, 110));
        tracks(app, p, &rec, Rect::new(0.0, dock.y, w, TRACKS_H));
        p.pop_clip();
    }
    bar(app, p, &rec, Rect::new(0.0, h - BAR, w, BAR));
    if app.render_menu && app.dock == 1.0 {
        render_menu(app, p, &rec, dock.y);
    }
    if app.track_menu.is_some() && app.dock == 1.0 {
        track_menu(app, p, &rec);
    }
}

/// The columns of the STEREO and LOAD buttons, with MIX and SNAP above them.
const MIX_X: (f32, f32) = (376.0, 48.0);
const SNAP_X: (f32, f32) = (428.0, 38.0);

/// What a right click on a track offers, where it was clicked.
fn track_menu(app: &mut App, p: &mut Painter, rec: &Recorder) {
    let Some((t, x, y)) = app.track_menu else { return };
    let (w, h) = app.size();
    let (row, top) = (28.0, 24.0);
    let size = (252.0, top + 6.0 * row + 6.0);
    let r = Rect::new(x.min(w - size.0 - 6.0), y.min(h - size.1 - 6.0), size.0, size.1);
    p.rrect(Rect::new(r.x + 3.0, r.y + 5.0, r.w, r.h), 8.0, rgba(0, 0, 0, 130));
    p.rrect(r, 8.0, rgb(27, 27, 30));
    p.rrect_stroke(r, 8.0, 1.0, with_alpha(COLORS[t as usize], 200));
    app.hits.push((r, Hit::Block));
    let clip = rec.clip(t as usize);
    let marked = rec.marked();
    let sec = |n: i64| clock(n as f64 / rec.rate.load(Relaxed) as f64);
    let title = match (&clip, marked) {
        (None, _) => format!("TRACK {}  ·  empty", t + 1),
        (_, Some((a, b))) => format!("TRACK {}  ·  the box, {}", t + 1, sec(b - a)),
        (Some(c), None) => format!("TRACK {}  ·  no box: the whole track, {}", t + 1, sec(c.end() - c.start)),
    };
    p.text_in(Font::Bold, 7.5, &title, Rect::new(r.x + 14.0, r.y, r.w - 20.0, top), 0.0, 0.55, COLORS[t as usize]);
    let part = if marked.is_some() { "the box" } else { "the whole track" };
    let (any, boxed) = (clip.is_some(), clip.is_some() && marked.is_some());
    let lines = [
        ("Trim", Act::Trim, boxed, if marked.is_some() { "keep only the box".to_string() } else { "needs a box".into() }),
        ("Loop", Act::Loop(2), boxed, if marked.is_some() { String::new() } else { "needs a box".into() }),
        ("Cut", Act::Cut, any, part.to_string()),
        ("Copy", Act::Copy, any, part.to_string()),
        ("Paste", Act::Paste, rec.has_copy(), if rec.has_copy() { "at the playhead".into() } else { "nothing copied yet".into() }),
        ("Delete", Act::Delete, any, part.to_string()),
    ];
    for (i, (name, act, can, what)) in lines.into_iter().enumerate() {
        let b = Rect::new(r.x + 4.0, r.y + top + row * i as f32, r.w - 8.0, row);
        let hit = Hit::Rec(Rec::Act(act));
        let times = matches!(act, Act::Loop(_)) && can;
        if can && !times && hot(app, hit) {
            p.rrect(b, 5.0, rgb(58, 58, 61));
        }
        p.text_in(Font::Bold, 9.5, name, Rect::new(b.x + 10.0, b.y, 60.0, b.h), 0.0, 0.5, if can { TEXT } else { with(DIM, 0.55) });
        p.text_in(Font::Regular, 8.5, &what, Rect::new(b.x + 74.0, b.y, b.w - 80.0, b.h), 0.0, 0.5, with(DIM, if can { 1.0 } else { 0.55 }));
        app.hits.push((b, if can && !times { hit } else { Hit::Block }));
        if times {
            for (j, n) in [2u8, 3, 4, 8].into_iter().enumerate() {
                let c = Rect::new(b.x + 74.0 + 41.0 * j as f32, b.y + 3.0, 37.0, row - 6.0);
                button(app, p, c, &format!("{n}x"), Hit::Rec(Rec::Act(Act::Loop(n))), false, 8.0);
            }
        }
    }
}

/// WAV or MP3, above the MIX button.
fn render_menu(app: &mut App, p: &mut Painter, rec: &Recorder, y: f32) {
    let r = Rect::new(MIX_X.0, y - 92.0, 226.0, 88.0);
    p.rrect(Rect::new(r.x + 3.0, r.y + 5.0, r.w, r.h), 8.0, rgba(0, 0, 0, 120));
    p.rrect(r, 8.0, rgb(27, 27, 30));
    p.rrect_stroke(r, 8.0, 1.0, with_alpha(ACCENT, 140));
    app.hits.push((r, Hit::Block));
    let sec = |n: i64| clock(n as f64 / rec.rate.load(Relaxed) as f64);
    let what = match rec.marked() {
        Some((a, b)) => format!("MIX  ·  only the box, {}", sec(b - a)),
        None => format!("MIX  ·  the whole song, {}", sec(rec.end())),
    };
    p.text_in(Font::Bold, 7.5, &what, Rect::new(r.x + 16.0, r.y, r.w - 20.0, 25.0), 0.0, 0.55, ACCENT);
    for (i, (f, name, what)) in [(Format::Wav, "WAV", "full quality, 24 bit"), (Format::Mp3, "MP3", "small, 320 kbit/s")].into_iter().enumerate() {
        let hit = Hit::Rec(Rec::RenderAs(f));
        let b = Rect::new(r.x + 4.0, r.y + 25.0 + 29.0 * i as f32, r.w - 8.0, 29.0);
        if hot(app, hit) {
            p.rrect(b, 5.0, rgb(58, 58, 61));
        }
        p.text_in(Font::Bold, 9.5, name, Rect::new(b.x + 12.0, b.y, 50.0, b.h), 0.0, 0.5, TEXT);
        p.text_in(Font::Regular, 8.5, what, Rect::new(b.x + 58.0, b.y, b.w - 64.0, b.h), 0.0, 0.5, DIM);
        app.hits.push((b, hit));
    }
}

/// A button that stays lit while it is on.
fn lit(app: &mut App, p: &mut Painter, r: Rect, label: &str, hit: Rec, on: bool, c: Color) {
    let hit = Hit::Rec(hit);
    let h = hot(app, hit) || pressed(app, hit);
    p.rrect(r, 5.0, if on { with_alpha(c, 46) } else if h { rgb(46, 46, 49) } else { rgb(31, 31, 34) });
    p.rrect_stroke(r, 5.0, 1.0, if on { with_alpha(c, 220) } else { rgb(66, 66, 70) });
    p.text_in(Font::Bold, 8.0, label, r, 0.5, 0.5, if on { c } else { TEXT });
    app.hits.push((r, hit));
}

fn bar(app: &mut App, p: &mut Painter, rec: &Recorder, r: Rect) {
    p.grad(r, 0.0, rgb(30, 30, 33), rgb(15, 15, 17));
    p.fill(Rect::new(0.0, r.y, r.w, 1.0), with_alpha(ACCENT, 70));
    let (y, bh) = (r.y + 8.0, 30.0);
    let mut x = 14.0;
    let mut place = |w: f32, gap: f32| {
        let b = Rect::new(x, y, w, bh);
        x += w + gap;
        b
    };
    let state = rec.state();
    let on = |a: &std::sync::atomic::AtomicBool| a.load(Relaxed);

    // the tracks, up or down
    let b = place(112.0, 16.0);
    lit(app, p, b, "   RECORDER", Rec::Toggle, app.dock_open, ACCENT);
    let (cx, cy, d) = (b.x + 16.0, b.cy(), if app.dock_open { 2.5 } else { -2.5 });
    for s in [-1.0, 1.0] {
        p.line(cx + s * 5.0, cy - d, cx, cy + d, 1.8, if app.dock_open { ACCENT } else { TEXT });
    }

    // transport
    let b = place(34.0, 4.0);
    button(app, p, b, "", Hit::Rec(Rec::Home), false, 8.0);
    p.fill(Rect::new(b.cx() - 7.0, b.cy() - 6.0, 2.0, 12.0), TEXT);
    p.text_in(Font::Bold, 8.5, "◀", Rect::new(b.x + 4.0, b.y, b.w, b.h), 0.5, 0.5, TEXT);
    let b = place(42.0, 4.0);
    let running = state != State::Stopped;
    button(app, p, b, if running { "" } else { "▶" }, Hit::Rec(Rec::Play), running, 10.0);
    if running {
        p.rrect(Rect::centered(b.cx(), b.cy(), 11.0, 11.0), 1.5, TEXT);
    }
    let b = place(42.0, 14.0);
    let taking = matches!(state, State::Recording) || (state == State::CountIn && rec.wants_recording());
    button(app, p, b, "", Hit::Rec(Rec::Record), taking, 8.0);
    if state == State::Recording {
        p.glow(Rect::centered(b.cx(), b.cy(), 40.0, 40.0), with_alpha(RED, 110), with_alpha(RED, 0), 0.0);
    }
    p.ellipse(Rect::centered(b.cx(), b.cy(), 13.0, 13.0), if taking { RED } else { with(RED, 0.75) });

    // where we are
    let b = place(126.0, 14.0);
    p.rrect(b, 5.0, rgb(10, 10, 12));
    p.rrect_stroke(b, 5.0, 1.0, rgb(44, 44, 48));
    if state == State::CountIn {
        p.text_in(Font::Bold, 13.0, &format!("{}", rec.count.load(Relaxed)), b, 0.5, 0.5, WARN);
    } else {
        let (pos, beat) = (rec.pos() as f64, rec.beat());
        let s = pos / rec.rate.load(Relaxed).max(1) as f64;
        let beats = (pos / beat + 1e-6).floor() as i64;
        let n = rec.signature_now().0 as i64;
        let c = if state == State::Recording { RED } else { TEXT };
        p.text_in(Font::Bold, 11.0, &format!("{}:{:04.1}", (s / 60.0) as i64, s % 60.0), Rect::new(b.x + 8.0, b.y, 64.0, b.h), 0.0, 0.5, c);
        p.text_in(Font::Regular, 8.5, &format!("bar {}.{}", beats / n + 1, beats % n + 1), Rect::new(b.x + 60.0, b.y, b.w - 68.0, b.h), 1.0, 0.5, DIM);
    }
    let b = place(58.0, 14.0);
    lit(app, p, b, "LOOP", Rec::Loop, on(&rec.loop_on), rgb(255, 168, 66));

    // the click
    let b = place(92.0, 4.0);
    lit(app, p, b, "METRONOME", Rec::Click, on(&rec.metronome), WARN);
    let b = place(52.0, 4.0);
    slider(app, p, Rect::new(b.x + 4.0, b.y, b.w - 8.0, b.h), rec.metro_level.load(Relaxed), Rec::ClickLevel, None, with(WARN, 0.8));
    let b = place(74.0, 14.0);
    lit(app, p, b, "COUNT-IN", Rec::CountIn, on(&rec.count_in), WARN);

    // tempo
    let b = place(26.0, 2.0);
    button(app, p, b, "–", Hit::Rec(Rec::BpmDown), false, 10.0);
    let b = place(74.0, 2.0);
    p.rrect(b, 5.0, if hot(app, Hit::Rec(Rec::Bpm)) { rgb(28, 28, 31) } else { rgb(10, 10, 12) });
    p.rrect_stroke(b, 5.0, 1.0, rgb(44, 44, 48));
    let bpm = rec.bpm.load(Relaxed);
    let t = if (bpm - bpm.round()).abs() < 0.05 { format!("{bpm:.0}") } else { format!("{bpm:.1}") };
    p.text_in(Font::Bold, 11.0, &t, Rect::new(b.x + 8.0, b.y, 40.0, b.h), 0.0, 0.5, TEXT);
    p.text_in(Font::Regular, 8.0, "BPM", Rect::new(b.x, b.y, b.w - 8.0, b.h), 1.0, 0.5, DIM);
    app.hits.push((b, Hit::Rec(Rec::Bpm)));
    let b = place(26.0, 4.0);
    button(app, p, b, "+", Hit::Rec(Rec::BpmUp), false, 10.0);
    let b = place(42.0, 4.0);
    button(app, p, b, "TAP", Hit::Rec(Rec::Tap), false, 8.0);
    let (n, u) = rec.signature_now();
    let b = place(44.0, 4.0);
    button(app, p, b, &format!("{n}/{u}"), Hit::Rec(Rec::Signature), false, 8.5);
    let b = place(68.0, 14.0);
    lit(app, p, b, "SYNC FX", Rec::SyncFx, on(&rec.sync_fx), ACCENT);

    let n = rec.undo_left.load(Relaxed);
    let b = place(54.0, 4.0);
    button(app, p, b, "UNDO", Hit::Rec(Rec::Undo), false, 8.0);
    if n == 0 || state == State::Recording {
        p.rrect(b, 5.0, rgba(18, 18, 20, 170));
    }
    let b = place(60.0, 10.0);
    button(app, p, b, "FOLDER", Hit::Rec(Rec::Folder), false, 8.0);
    // what pressing record would do
    let room = r.right() - 26.0 - x;
    if room > 60.0 {
        let (s, c) = match rec.taking().or(rec.armed()) {
            Some(t) if state == State::Recording => (format!("REC TRACK {}", t + 1), RED),
            Some(t) => (format!("TRACK {} ARMED", t + 1), DIM),
            None => ("NO TRACK ARMED".into(), DIM),
        };
        p.text_fit(Font::Bold, 7.5, &s, Rect::new(x, y, room, bh), 1.0, c);
    }
}

/// A small horizontal slider; `mark` is where its notch is.
fn slider(app: &mut App, p: &mut Painter, r: Rect, v: f32, hit: Rec, mark: Option<f32>, c: Color) {
    let hit = Hit::Rec(hit);
    let y = r.cy();
    p.rrect(Rect::new(r.x, y - 2.0, r.w, 4.0), 2.0, rgb(8, 8, 10));
    let from = mark.filter(|m| *m == 0.5).unwrap_or(0.0);
    let (a, b) = (from.min(v), from.max(v));
    p.rrect(Rect::new(r.x + a * r.w, y - 2.0, (b - a) * r.w, 4.0), 2.0, with(c, 0.7));
    if let Some(m) = mark {
        p.fill(Rect::new(r.x + m * r.w - 0.5, y - 6.0, 1.0, 12.0), rgba(255, 255, 255, 60));
    }
    let hi = hot(app, hit) || pressed(app, hit);
    p.rrect(Rect::centered(r.x + v * r.w, y, 9.0, 16.0), 3.0, if hi { rgb(250, 250, 252) } else { rgb(196, 198, 204) });
    app.hits.push((r.inflate(5.0, 0.0), hit));
    app.rec_sliders.push((hit, r));
}

fn tracks(app: &mut App, p: &mut Painter, rec: &Recorder, r: Rect) {
    p.fill(r, rgb(21, 22, 25));
    p.fill(Rect::new(r.x, r.y, r.w, 1.0), with_alpha(ACCENT, 70));
    let area = Rect::new(STRIP, r.y, r.w - STRIP - 14.0, RULER + LANE * TRACKS as f32);
    let (va, vlen) = view(app, rec);
    let x_at = |t: f64| area.x + ((t - va) / vlen) as f32 * area.w;
    let state = rec.state();
    let taking = rec.taking();
    let solo = rec.tracks.iter().any(|t| t.solo.load(Relaxed));
    let lanes = Rect::new(area.x, r.y + RULER, area.w, LANE * TRACKS as f32);

    for t in 0..TRACKS {
        let c = &rec.tracks[t];
        let (k, col) = (t as u8, COLORS[t]);
        let row = Rect::new(0.0, r.y + RULER + LANE * t as f32, r.w, LANE);
        // anywhere on the track that isn't a control selects it, and slides it when dragged
        app.hits.push((row, Hit::Rec(Rec::Lane(k))));
        let selected = rec.selected() == Some(t);
        if selected {
            p.fill(row, with_alpha(col, 70));
        } else if hot(app, Hit::Rec(Rec::Lane(k))) {
            p.fill(row, rgba(255, 255, 255, 9));
        }
        p.fill(Rect::new(0.0, row.bottom() - 1.0, r.w, 1.0), rgba(255, 255, 255, 14));
        p.fill(Rect::new(0.0, row.y, 4.0, LANE - 1.0), col);
        let bh = 25.0;
        let by = row.y + ((LANE - bh) / 2.0).round();
        p.text_in(Font::Bold, 10.0, &format!("{}", t + 1), Rect::new(10.0, by, 14.0, bh), 0.5, 0.5, with(TEXT, 0.9));

        let armed = c.armed.load(Relaxed);
        let b = Rect::new(30.0, by, 34.0, bh);
        button(app, p, b, "", Hit::Rec(Rec::Arm(k)), armed, 8.0);
        p.ellipse(Rect::centered(b.cx(), b.cy(), 10.0, 10.0), if armed { RED } else { with(RED, 0.35) });
        let n = rec.first_input.load(Relaxed) + rec.input_of(t) + 1;
        button(app, p, Rect::new(68.0, by, 36.0, bh), &format!("IN {n}"), Hit::Rec(Rec::Input(k)), false, 7.5);
        lit(app, p, Rect::new(110.0, by, 26.0, bh), "M", Rec::Mute(k), c.mute.load(Relaxed), WARN);
        lit(app, p, Rect::new(140.0, by, 26.0, bh), "S", Rec::Solo(k), c.solo.load(Relaxed), rgb(240, 215, 90));

        // the level, with what the track is playing behind it
        let lv = c.level.load(Relaxed);
        let f = Rect::new(180.0, by, 92.0, bh);
        let pk = c.peak.load(Relaxed);
        if pk > 1e-3 {
            let m = (1.0 + 20.0 * pk.log10() / 48.0).clamp(0.0, 1.0);
            p.rrect(Rect::new(f.x, f.bottom() - 3.0, f.w * m, 2.0), 1.0, if pk > 0.95 { RED } else { with(col, 0.9) });
        }
        slider(app, p, f, lv, Rec::Level(k), Some(recorder::LEVEL_UNITY), col);
        let db = if lv <= 0.0 { "-∞".into() } else { format!("{:+.1}", recorder::level_db(lv)) };
        p.text_in(Font::Regular, 8.0, &db, Rect::new(276.0, by, 32.0, bh), 1.0, 0.5, DIM);
        let pan = c.pan.load(Relaxed);
        slider(app, p, Rect::new(324.0, by, 40.0, bh), pan, Rec::Pan(k), Some(0.5), rgb(200, 202, 208));
        let hov = |h| hot(app, Hit::Rec(h)) || pressed(app, Hit::Rec(h));
        if hov(Rec::Pan(k)) {
            let s = match ((pan - 0.5) * 200.0).round() as i32 { 0 => "CENTRE".into(), v if v < 0 => format!("{}% LEFT", -v), v => format!("{v}% RIGHT") };
            p.text_in(Font::Bold, 6.5, &s, Rect::new(304.0, row.y - 1.0, 80.0, 10.0), 0.5, 0.5, TEXT);
        }
        let clip = rec.clip(t);
        let mono = c.mono.load(Relaxed) || clip.as_ref().is_some_and(|c| c.r.is_none());
        button(app, p, Rect::new(376.0, by, 48.0, bh), if mono { "MONO" } else { "STEREO" }, Hit::Rec(Rec::Mono(k)), false, 6.5);
        button(app, p, Rect::new(428.0, by, 38.0, bh), "LOAD", Hit::Rec(Rec::Load(k)), false, 6.5);

        // the waveform
        let lane = Rect::new(area.x, row.y + 1.0, area.w, LANE - 3.0);
        p.fill(lane, if armed { rgb(19, 15, 17) } else { rgb(13, 13, 16) });
        if selected {
            p.fill(lane, with_alpha(col, 44));
        }
        let silent = c.mute.load(Relaxed) || (solo && !c.solo.load(Relaxed));
        p.push_clip(lane);
        let mut wave = |level: &dyn Fn(i64, i64) -> f32, from: i64, to: i64, col: Color| {
            let step = 2.0f32;
            let per = vlen / area.w as f64 * step as f64;
            let (a, b) = ((x_at(from as f64).max(lane.x) / step).floor() * step, x_at(to as f64).min(lane.right()));
            p.rrect(Rect::new(a, lane.y, (b - a).max(1.0), lane.h), 3.0, with_alpha(col, 26));
            let mut x = a;
            while x < b {
                let t0 = va + ((x - area.x) / area.w) as f64 * vlen;
                let v = level(t0 as i64, (t0 + per).ceil() as i64);
                let hh = (v.min(1.0).powf(0.7) * (lane.h - 4.0)).max(1.0);
                p.fill(Rect::new(x, lane.cy() - hh / 2.0, step, hh), col);
                x += step;
            }
        };
        if let Some(c) = &clip {
            let c: &Clip = c;
            let dim = if silent { 0.3 } else if taking == Some(t) { 0.4 } else { 0.85 };
            // where it is being dragged to
            let by = app.slide.filter(|s| s.0 == t).map_or(0, |s| s.1 - c.start);
            wave(&|a, b| c.level(a - by, b - by), c.start + by, c.end() + by, with(col, dim));
        }
        if taking == Some(t) {
            let live = rec.live.lock().unwrap();
            let (s, peaks) = (live.0, &live.1);
            let pk = recorder::PEAK as i64;
            wave(
                &|a, b| {
                    let (a, b) = (((a - s) / pk).max(0) as usize, (((b - s) / pk) + 1).max(0) as usize);
                    peaks.get(a.min(peaks.len())..b.min(peaks.len())).unwrap_or(&[]).iter().fold(0.0, |m, v| m.max(*v))
                },
                s,
                s + peaks.len() as i64 * pk,
                RED,
            );
        }
        let name = match &clip {
            Some(c) if app.slide.is_some_and(|s| s.0 == t && s.2.is_none()) => format!("{}  ·  starts at {}", c.name, clock(app.slide.map_or(0, |s| s.1) as f64 / rec.rate.load(Relaxed) as f64)),
            Some(c) if selected => format!("{}  ·  {}  ·  its settings are loaded: click the track again to save them", c.name, app.amp_name()),
            None if rec.tracks[t].rendering.load(Relaxed) > 0 => format!("Pasting, {}%", rec.tracks[t].rendering.load(Relaxed).min(99)),
            Some(c) => {
                let how = c.sound.as_ref().map(|s| format!("  ·  {s}")).unwrap_or_default();
                match rec.tracks[t].rendering.load(Relaxed) {
                    0 => format!("{}{how}", c.name),
                    n => format!("{}{how}  ·  playing it through the amp, {}%", c.name, n.min(99)),
                }
            }
            None if taking == Some(t) => String::new(),
            None if armed => "Press ● to record your guitar here, or LOAD a WAV or MP3".into(),
            None => "LOAD a WAV or MP3, or arm the track to record".into(),
        };
        let c = if clip.is_some() { rgba(255, 255, 255, 170) } else { rgba(255, 255, 255, 70) };
        p.text(Font::Semibold, 7.5, &name, lane.x + 7.0, lane.y + 2.0, if selected { rgb(255, 255, 255) } else { c });
        p.pop_clip();
        if selected {
            p.rrect_stroke(Rect::new(row.x + 1.0, row.y, row.w - 2.0, row.h - 1.0), 3.0, 2.0, col);
        }
    }
    if rec.loading.load(Relaxed) > 0 {
        p.text_in(Font::Bold, 8.0, "LOADING…", Rect::new(14.0, r.y, 100.0, RULER), 0.0, 0.5, WARN);
    } else {
        for (s, x, w) in [("ARM", 30.0, 34.0), ("INPUT", 68.0, 36.0), ("MUTE  SOLO", 104.0, 68.0), ("LEVEL", 180.0, 92.0), ("PAN", 318.0, 46.0)] {
            p.text_in(Font::ArialBold, 6.0, s, Rect::new(x, r.y, w, RULER), 0.5, 0.6, DIM);
        }
    }

    let mixing = rec.mixing.load(Relaxed);
    for (x, label, hit, on, c) in [
        (MIX_X, if mixing { "MIXING" } else { "MIX" }, Rec::Render, app.render_menu || mixing, ACCENT),
        (SNAP_X, "SNAP", Rec::Snap, rec.snap.load(Relaxed), BLUE),
    ] {
        let b = Rect::new(x.0, r.y + 4.0, x.1, 25.0);
        lit(app, p, b, "", hit, on, c);
        p.text_in(Font::Bold, 7.0, label, b, 0.5, 0.5, if on { c } else { TEXT });
    }

    // the ruler: bars, as many numbers as fit, then the loop and the playhead over everything
    let ruler = Rect::new(area.x, r.y, area.w, RULER);
    p.fill(ruler, rgb(27, 28, 32));
    app.hits.push((ruler, Hit::Rec(Rec::Ruler)));
    p.push_clip(Rect::new(area.x, r.y, area.w, RULER + lanes.h));
    let (bar, px) = (rec.bar(), area.w as f64 / vlen);
    let mut every = 1.0;
    while bar * every * px < 38.0 {
        every *= 2.0;
    }
    if rec.beat() * px > 12.0 {
        let mut k = (va / rec.beat()).ceil();
        while k * rec.beat() < va + vlen {
            p.fill(Rect::new(x_at(k * rec.beat()), ruler.bottom() - 4.0, 1.0, 4.0), rgba(255, 255, 255, 50));
            k += 1.0;
        }
    }
    let mut k = (va / (bar * every)).floor() * every;
    while k * bar < va + vlen {
        let x = x_at(k * bar);
        p.fill(Rect::new(x, ruler.bottom() - 9.0, 1.0, 9.0), rgba(255, 255, 255, 90));
        p.fill(Rect::new(x, lanes.y, 1.0, lanes.h), rgba(255, 255, 255, 13));
        p.text(Font::Regular, 7.0, &format!("{}", k as i64 + 1), x + 4.0, ruler.y + 2.0, DIM);
        k += every;
    }
    // the box: bright while LOOP goes round it
    if let Some((a, b)) = rec.marked() {
        let on = rec.loop_on.load(Relaxed);
        let (x0, x1) = (x_at(a as f64), x_at(b as f64));
        p.fill(Rect::new(x0, ruler.y, x1 - x0, RULER), with_alpha(BLUE, if on { 80 } else { 52 }));
        p.fill(Rect::new(x0, lanes.y, x1 - x0, lanes.h), with_alpha(BLUE, if on { 24 } else { 17 }));
        for x in [x0, x1 - 1.5] {
            p.fill(Rect::new(x, ruler.y, 1.5, RULER + lanes.h), with_alpha(BLUE, if on { 190 } else { 130 }));
        }
        let len = clock((b - a) as f64 / rec.rate.load(Relaxed) as f64);
        if x1 - x0 > 40.0 {
            p.text_in(Font::Bold, 7.0, &len, Rect::new(x0.max(area.x), ruler.y + 10.0, x1.min(area.right()) - x0.max(area.x), 12.0), 0.5, 0.5, BLUE);
        }
    }
    let x = x_at(rec.pos() as f64);
    let c = if state == State::Recording { RED } else { rgb(255, 255, 255) };
    p.fill(Rect::new(x - 0.75, ruler.y, 1.5, RULER + lanes.h), with_alpha(c, 220));
    p.rrect(Rect::new(x - 4.0, ruler.y, 8.0, 7.0), 2.0, c);
    p.pop_clip();
}
