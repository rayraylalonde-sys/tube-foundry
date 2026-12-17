//! Everything on screen, ported from the C# WinForms pages (HeaderBar, PedalPage, AmpPanel,
//! CabPage, TunerPanel). Drawn every frame; each frame also records the click regions.

use super::dock;
use super::painter::{rgb, rgba, with_alpha, Color, Painter, Rect, ShadowTerm, TexId};
use super::text::{self, Font};
use super::{App, Field, Hit};
use crate::params::Knob;
use crate::presets;
use crate::spec::{self, EffectSpec};
use std::sync::atomic::Ordering;

pub const ACCENT: Color = [1.0, 150.0 / 255.0, 52.0 / 255.0, 1.0];
pub const TEXT: Color = [235.0 / 255.0, 225.0 / 255.0, 205.0 / 255.0, 1.0];
pub const WARN: Color = [1.0, 0.62, 0.25, 1.0];
pub const DIM: Color = [150.0 / 255.0, 140.0 / 255.0, 125.0 / 255.0, 1.0];
const ROW1: f32 = 66.0;
const ROW2: f32 = 50.0;
pub const HEADER: f32 = ROW1 + ROW2;

/// `c` with its opacity times `a`.
pub fn with(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], c[3] * a]
}

pub fn draw(app: &mut App, p: &mut Painter, dt: f64) {
    let (w, h) = app.size();
    // anything beyond the layout (spare room while the window is being resized) in the frame colour
    p.fill(Rect::new(0.0, 0.0, 1e5, 1e5), rgb(15, 15, 17));
    // the page, drawn smaller when the recorder's dock leaves it less room than it needs
    let (body, sc) = dock::page_view(app);
    let dy = HEADER * (1.0 - sc);
    let mark = p.begin_group(sc);
    p.push_clip(body);
    if app.tuner_open {
        tuner(app, p, body, dt);
    } else {
        match app.page {
            0 => pedal_page(app, p, body, false),
            1 => amp_page(app, p, body),
            2 => cab_page(app, p, body),
            3 => eq_page(app, p, body),
            _ => pedal_page(app, p, body, true),
        }
    }
    p.pop_clip();
    p.end_group(mark, sc, dy);
    let shrink = |r: &mut Rect| *r = Rect::new(r.x * sc, r.y * sc + dy, r.w * sc, r.h * sc);
    app.hits.iter_mut().for_each(|(r, _)| shrink(r));
    app.fader_tracks.iter_mut().for_each(|(_, r)| shrink(r));
    header(app, p, w);
    dock::draw(app, p);
    let above = dock::height(app);
    if let Some((msg, _)) = &app.message {
        let msg = msg.clone();
        let tw = text::measure(Font::Semibold, 9.5, &msg) + 32.0;
        let r = Rect::new((w - tw) / 2.0, h - above - 44.0, tw, 32.0);
        p.rrect(r, 8.0, rgba(21, 21, 24, 235));
        p.rrect_stroke(r, 8.0, 1.0, with_alpha(ACCENT, 140));
        p.text_in(Font::Semibold, 9.5, &msg, r, 0.5, 0.5, TEXT);
    }
    if let Some((r, lines)) = app.tip.take() {
        p.rrect(r, 6.0, rgba(14, 14, 17, 245));
        p.rrect_stroke(r, 6.0, 1.0, with_alpha(ACCENT, 130));
        p.text(Font::Bold, 8.5, &lines[0], r.x + 12.0, r.y + 6.0, TEXT);
        p.text(Font::Semibold, 8.0, &lines[1], r.x + 12.0, r.y + 22.0, DIM);
    }
    preset_menu(app, p);
    dialog(app, p, w, h);
    audio_settings(app, p, w, h);
    // resize grip
    let g = Rect::new(w - 18.0, h - 18.0, 18.0, 18.0);
    for k in 0..3 {
        let o = 4.0 + k as f32 * 4.0;
        p.line(g.right() - 3.0, g.bottom() - o, g.right() - o, g.bottom() - 3.0, 1.4, rgba(255, 255, 255, 70));
    }
    app.hits.push((g, Hit::Resize));
}

// ===================================================================== widgets

pub fn hot(app: &App, h: Hit) -> bool {
    app.hot == Some(h) && app.pressed.is_none()
}

pub fn pressed(app: &App, h: Hit) -> bool {
    app.pressed == Some(h)
}

/// GDI+ `Gfx.Led`.
fn led(p: &mut Painter, r: Rect, on: bool, c: Color) {
    if on {
        p.glow(r.inflate(r.w * 0.9, r.h * 0.9), with_alpha(c, 190), with_alpha(c, 0), 0.0);
    }
    p.ellipse(r, if on { c } else { [c[0] / 4.0, c[1] / 4.0, c[2] / 4.0, 1.0] });
    p.ellipse(Rect::new(r.x + r.w * 0.25, r.y + r.h * 0.18, r.w * 0.35, r.h * 0.3), rgba(255, 255, 255, if on { 200 } else { 70 }));
    p.ellipse_stroke(r, 1.0, rgba(0, 0, 0, 140));
}

pub fn button(app: &mut App, p: &mut Painter, r: Rect, label: &str, hit: Hit, active: bool, pt: f32) {
    let (h, pr) = (hot(app, hit), pressed(app, hit));
    let bg = if pr { rgb(63, 63, 66) } else if active { rgb(64, 64, 67) } else if h { rgb(51, 51, 54) } else { rgb(37, 37, 40) };
    p.rrect(r, 5.0, bg);
    p.rrect_stroke(r, 5.0, 1.0, if active { ACCENT } else { rgb(73, 73, 76) });
    p.text_in(Font::Bold, pt, label, r, 0.5, 0.5, if active { rgb(255, 255, 255) } else { TEXT });
    app.hits.push((r, hit));
}

/// Latching switch with an LED (channel buttons, cab on…).
fn switch(app: &mut App, p: &mut Painter, r: Rect, label: &str, hit: Hit, on: bool, led_c: Color) {
    switch_scaled(app, p, r, label, hit, on, led_c, 1.0);
}

/// `switch` with its LED, label and corners scaled by `s` (the tuner scales with the window).
#[allow(clippy::too_many_arguments)]
fn switch_scaled(app: &mut App, p: &mut Painter, r: Rect, label: &str, hit: Hit, on: bool, led_c: Color, s: f32) {
    let h = hot(app, hit);
    let top = if on { rgb(59, 59, 62) } else if h { rgb(42, 42, 45) } else { rgb(31, 31, 34) };
    p.grad(r, 5.0 * s, top, rgb(12, 10, 8));
    p.rrect_stroke(r, 5.0 * s, 1.2, if on { with_alpha(led_c, 120) } else { rgba(0, 0, 0, 140) });
    led(p, Rect::new(r.x + 8.0 * s, r.cy() - 3.5 * s, 7.0 * s, 7.0 * s), on, led_c);
    p.text_in(Font::ArialBold, 7.5 * s, label, Rect::new(r.x + 16.0 * s, r.y, r.w - 18.0 * s, r.h), 0.5, 0.5, if on { rgb(245, 235, 210) } else { DIM });
    app.hits.push((r, hit));
}

struct KnobLook {
    ticks: Option<Color>,
    /// The page bakes the shadow (pedal pages), so draw none here.
    baked_shadow: bool,
    /// Where the pointer ends, as a fraction of the knob image's width.
    pointer_to: f32,
    pointer: Color,
}

fn knob(app: &mut App, p: &mut Painter, r: Rect, k: Knob, img: TexId, look: KnobLook) {
    let v = app.params.knob(k).value();
    let (cx, cy) = (r.cx(), r.cy());
    if let Some(tc) = look.ticks {
        let (r0, r1) = (r.w / 2.0 + 3.0, r.w / 2.0 + (r.w * 0.12).max(6.0));
        for t in 0..=10 {
            let a = ((-150.0 + 30.0 * t as f32 - 90.0) as f32).to_radians();
            let len = if t % 5 == 0 { r1 + 3.0 } else { r1 };
            p.line(cx + a.cos() * r0, cy + a.sin() * r0, cx + a.cos() * len, cy + a.sin() * len, 1.6, tc);
        }
    }
    if !look.baked_shadow {
        p.ellipse(Rect::new(r.x + r.w * 0.04, r.y + r.h * 0.09, r.w, r.h), rgba(0, 0, 0, 110));
    }
    p.image(img, r);
    let ang = (-150.0 + 300.0 * v - 90.0f32).to_radians();
    let (p0, p1) = (r.w * 0.1, r.w * look.pointer_to);
    let (x0, y0, x1, y1) = (cx + ang.cos() * p0, cy + ang.sin() * p0, cx + ang.cos() * p1, cy + ang.sin() * p1);
    let w = (r.w * 0.035).max(1.6);
    p.line(x0, y0, x1, y1, w + 2.5, rgba(0, 0, 0, 150));
    p.line(x0, y0, x1, y1, w, look.pointer);
    app.hits.push((r.inflate(6.0, 6.0), Hit::Knob(k)));
}

/// Value bubble under the hovered or dragged knob (drawn last so it sits on top).
fn knob_tooltips(app: &App, p: &mut Painter) {
    let target = match (app.pressed, app.hot) {
        (Some(Hit::Knob(k)), _) => Some(k),
        (None, Some(Hit::Knob(k))) => Some(k),
        _ => None,
    };
    let Some(k) = target else { return };
    let Some((r, _)) = app.hits.iter().find(|(_, h)| *h == Hit::Knob(k)) else { return };
    let r = r.inflate(-6.0, -6.0);
    let s = (app.params.knob_spec(k).fmt)(app.params.knob(k).value());
    let tw = text::measure(Font::Bold, 8.5, &s);
    let b = Rect::new(r.cx() - tw / 2.0 - 5.0, r.bottom() + 4.0, tw + 10.0, 17.0);
    p.rrect(b, 5.0, rgba(15, 15, 18, if app.pressed.is_some() { 235 } else { 190 }));
    p.text_in(Font::Bold, 8.5, &s, b, 0.5, 0.5, ACCENT);
}

fn meter(p: &mut Painter, r: Rect, peak: f32) {
    let db = 20.0 * (peak + 1e-6).log10();
    p.fill(r, rgb(12, 12, 14));
    const SEGS: usize = 16;
    let sl = (r.h - 2.0) / SEGS as f32;
    for i in 0..SEGS {
        let seg_db = -60.0 + i as f32 * 3.75;
        let c = if i >= SEGS - 2 { rgb(255, 50, 40) } else if i >= SEGS - 5 { rgb(255, 190, 40) } else { rgb(70, 220, 90) };
        let c = if db >= seg_db { c } else { with_alpha(c, 35) };
        p.fill(Rect::new(r.x + 1.0, r.bottom() - 1.0 - (i + 1) as f32 * sl + 1.0, r.w - 2.0, sl - 1.5), c);
    }
}

fn vignette(p: &mut Painter, r: Rect, alpha: u8) {
    p.push_clip(r);
    p.glow(r.inflate(r.w * 0.25, r.h * 0.4), rgba(0, 0, 0, 0), rgba(0, 0, 0, alpha), 0.0);
    p.pop_clip();
}

/// GDI+ `Gfx.Shadow`: three stacked translucent rounded rects.
fn box_shadow(p: &mut Painter, r: Rect, rad: f32, alpha: u8, dx: f32, dy: f32) {
    for i in (1..=3).rev() {
        let i = i as f32;
        p.rrect(Rect::new(r.x + dx - i * 2.0, r.y + dy - i * 2.0, r.w + i * 4.0, r.h + i * 4.0), rad + i * 2.0, rgba(0, 0, 0, (alpha as f32 / (i + 1.0)) as u8));
    }
}

// ===================================================================== header

fn header(app: &mut App, p: &mut Painter, w: f32) {
    p.grad(Rect::new(0.0, 0.0, w, ROW1), 0.0, rgb(31, 31, 34), rgb(16, 16, 19));
    p.fill(Rect::new(0.0, ROW1, w, ROW2), rgb(11, 11, 13));
    p.fill(Rect::new(0.0, ROW1, w, 1.0), with_alpha(ACCENT, 70));
    p.fill(Rect::new(0.0, HEADER - 1.0, w, 1.0), with_alpha(ACCENT, 70));
    let (lx, ly, lw, lh) = crate::logo::HEADER;
    p.image(app.tex("logo_header.png"), Rect::new(lx, ly, lw, lh));
    // version, baseline-aligned just after the logo
    let base = crate::logo::HEADER_BASELINE;
    let vx = crate::logo::HEADER_END + 8.0;
    p.text(Font::ArialBold, 14.0, concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR")), vx, base - text::line_metrics(Font::ArialBold, 14.0).ascent, DIM);

    // right side: (standalone) settings and power, then meters and global knobs
    let mut x = w - 16.0;
    if app.audio.is_some() {
        x -= 34.0;
        let gear = Rect::new(x, 16.0, 34.0, 34.0);
        p.ellipse(gear, if hot(app, Hit::Gear) { rgb(47, 47, 50) } else { rgb(29, 29, 32) });
        p.text_in(Font::Regular, 14.0, "⚙", gear, 0.5, 0.5, TEXT);
        app.hits.push((gear, Hit::Gear));
        x -= 44.0;
        let pw = Rect::new(x, 16.0, 34.0, 34.0);
        let on = app.audio_running();
        let c = if on { rgb(90, 230, 110) } else { rgb(230, 70, 50) };
        if on {
            p.glow(pw.inflate(8.0, 8.0), with_alpha(c, 90), with_alpha(c, 0), 0.0);
        }
        p.ellipse(pw, if hot(app, Hit::Power) { rgb(47, 47, 50) } else { rgb(29, 29, 32) });
        let ir = pw.inflate(-9.0, -9.0);
        p.arc(ir.cx(), ir.cy(), ir.w / 2.0, -60.0, 300.0, 2.4, c);
        p.line(pw.cx(), ir.y - 2.0, pw.cx(), pw.cy(), 2.4, c);
        app.hits.push((pw, Hit::Power));
        x -= 14.0;
    } else {
        x -= 16.0;
    }
    let meter_r = Rect::new(x, 12.0, 8.0, 42.0);
    let meter_l = Rect::new(x - 11.0, 12.0, 8.0, 42.0);
    x -= 47.0;
    let meter_in = Rect::new(x, 12.0, 8.0, 42.0);
    x -= 16.0;
    let pk = app.tex("pedal_knob.png");
    for i in (0..3).rev() {
        x -= 58.0;
        let r = Rect::new(x + 12.0, 7.0, 34.0, 34.0);
        knob(app, p, r, Knob::Global(i), pk, KnobLook { pointer_to: 0.44, ticks: None, baked_shadow: false, pointer: rgb(250, 248, 240) });
        p.text_in(Font::ArialBold, 6.5, spec::GLOBALS[i].name, Rect::new(r.x - 14.0, r.bottom() + 2.0, r.w + 28.0, 12.0), 0.5, 0.5, DIM);
    }
    let sh = &app.shared;
    meter(p, meter_in, sh.meter_in.load(Ordering::Relaxed));
    meter(p, meter_l, sh.meter_l.load(Ordering::Relaxed));
    meter(p, meter_r, sh.meter_r.load(Ordering::Relaxed));
    // the overload light comes on for overloads that can be heard, and goes out by itself
    let (clips, top) = (sh.in_clips.load(Ordering::Relaxed), sh.in_peak.load(Ordering::Relaxed));
    let label = Rect::new(meter_in.x - 11.0, meter_in.bottom() + 1.0, 30.0, 10.0);
    if sh.in_over.load(Ordering::Relaxed) {
        p.glow(label.inflate(6.0, 6.0), rgba(255, 50, 40, 120), rgba(255, 50, 40, 0), 0.0);
        p.rrect(label, 3.0, rgb(225, 45, 35));
        p.text_in(Font::ArialBold, 6.5, "CLIP", label, 0.5, 0.5, rgb(255, 255, 255));
    } else {
        p.text_in(Font::ArialBold, 6.5, "IN", label, 0.5, 0.5, DIM);
    }
    let area = Rect::new(meter_in.x - 11.0, meter_in.y - 4.0, 28.0, 58.0);
    app.hits.push((area, Hit::MeterIn));
    if hot(app, Hit::MeterIn) {
        let db = if top > 1e-4 { format!("{:.1} dB", 20.0 * top.log10()) } else { "nothing yet".into() };
        let lines = if clips > 0 {
            [format!("Input overloaded {clips} times"), "Turn down the gain on your interface or your guitar. Click to start again".to_string()]
        } else {
            [format!("Loudest input: {db}"), "Click to start again. Aim for -12 to -6 dB at your hardest".to_string()]
        };
        let tw = lines.iter().map(|s| text::measure(Font::Semibold, 8.5, s)).fold(0.0f32, f32::max) + 24.0;
        app.tip = Some((Rect::new((area.cx() - tw / 2.0).min(w - tw - 8.0), area.bottom() + 8.0, tw, 42.0), lines));
    }
    p.text_in(Font::ArialBold, 6.5, "OUT", Rect::new(meter_l.x - 12.0, meter_l.bottom() + 1.0, 42.0, 10.0), 0.5, 0.5, DIM);

    // preset group centred between the logo and the global knobs
    let cx = (270.0 + x) / 2.0 - 40.0;
    button(app, p, Rect::new(cx - 190.0, 17.0, 32.0, 32.0), "◀", Hit::PresetPrev, false, 8.5);
    let pr = Rect::new(cx - 152.0, 17.0, 304.0, 32.0);
    p.rrect(pr, 6.0, if hot(app, Hit::PresetMenu) { rgb(41, 41, 44) } else { rgb(27, 27, 30) });
    p.rrect_stroke(pr, 6.0, 1.0, with_alpha(ACCENT, 110));
    let track = app.recorder().and_then(|r| r.selected()).map(|t| format!("TRACK {}  ·  ", t + 1)).unwrap_or_default();
    let name = format!("{track}{}{}", app.preset_name, if app.dirty { " *" } else { "" });
    p.text_fit(Font::Bold, 10.5, &name, Rect::new(pr.x + 10.0, pr.y, pr.w - 34.0, pr.h), 0.5, TEXT);
    p.text_in(Font::Bold, 10.5, "▾", Rect::new(pr.right() - 26.0, pr.y, 20.0, pr.h), 0.5, 0.5, ACCENT);
    app.hits.push((pr, Hit::PresetMenu));
    button(app, p, Rect::new(cx + 158.0, 17.0, 32.0, 32.0), "▶", Hit::PresetNext, false, 8.5);
    button(app, p, Rect::new(cx + 198.0, 17.0, 62.0, 32.0), "SAVE", Hit::Save, false, 8.5);
    let tuner_open = app.tuner_open;
    button(app, p, Rect::new(cx + 268.0, 17.0, 76.0, 32.0), "♩ TUNER", Hit::Tuner, tuner_open, 8.5);

    // row 2: signal chain navigation
    p.text(Font::Bold, 7.5, "SIGNAL CHAIN", 18.0, ROW1 + 18.0, DIM);
    const PAGES: [&str; 5] = ["PEDALS", "AMP", "CAB", "EQ", "EFFECTS"];
    let (tw, gap) = (140.0, 30.0);
    let total = tw * PAGES.len() as f32 + gap * (PAGES.len() - 1) as f32;
    let tx = (w - total) / 2.0;
    for i in 0..PAGES.len() {
        let b = Rect::new(tx + i as f32 * (tw + gap), ROW1 + 6.0, tw, ROW2 - 12.0);
        let active = app.page == i && !app.tuner_open;
        let h = hot(app, Hit::Tab(i));
        p.rrect(b, 6.0, if active { rgb(48, 48, 51) } else if h { rgb(35, 35, 38) } else { rgb(23, 23, 26) });
        p.rrect_stroke(b, 6.0, if active { 1.5 } else { 1.0 }, if active { ACCENT } else { rgb(55, 55, 58) });
        p.text_in(Font::Bold, 8.5, PAGES[i], Rect::new(b.x, b.y + 2.0, b.w, b.h / 2.0), 0.5, 0.5, if active { rgb(255, 255, 255) } else { TEXT });
        let sub = Rect::new(b.x, b.y + b.h / 2.0, b.w, b.h / 2.0 - 2.0);
        if i == 3 && app.params.eq_on.value() {
            // the slider positions in miniature
            let bw = 7.0;
            let start = b.x + (b.w - bw * spec::EQ_BANDS as f32) / 2.0;
            let (mid, half) = (sub.cy(), sub.h / 2.0 - 3.0);
            p.fill(Rect::new(start, mid - 0.5, bw * spec::EQ_BANDS as f32, 1.0), rgba(255, 255, 255, 50));
            for (k, f) in app.params.eq.iter().take(spec::EQ_BANDS).enumerate() {
                let d = (f.value() - 0.5) * 2.0 * half;
                let bar = Rect::new(start + k as f32 * bw + 1.5, mid - d.max(0.0), bw - 3.0, d.abs().max(1.5));
                p.rrect(bar, 1.0, rgba(236, 238, 244, 220));
            }
        } else if i == 3 {
            p.text_in(Font::Bold, 7.0, "BYPASSED", sub, 0.5, 0.5, DIM);
        } else if i == 0 || i == 4 {
            let fx = if i == 0 { &app.params.pre } else { &app.params.post };
            let dw = ((b.w - 12.0) / fx.len() as f32).min(30.0);
            let start = b.x + (b.w - dw * fx.len() as f32) / 2.0;
            for (k, f) in fx.iter().enumerate() {
                let d = Rect::new(start + k as f32 * dw + 3.0, sub.y + 3.0, dw - 6.0, sub.h - 6.0);
                p.rrect(d, 3.0, if f.on.value() { rgba(236, 238, 244, 200) } else { rgba(255, 255, 255, 50) });
            }
        } else {
            let s = if i == 1 {
                let c = app.params.channel.value();
                let ch = spec::CHANNELS[c.clamp(0, spec::LAST_CHANNEL) as usize];
                // the selected head's own BRIGHT: the MYNA's selected channel's
                let bright = if c == spec::MYNA_NORMAL {
                    app.params.myna_bright.value()
                } else if c == spec::MYNA_OVERDRIVE {
                    app.params.myna_od_bright.value()
                } else {
                    app.params.bright.value()
                };
                let bright = if spec::head_of(c) == spec::HEAD_K800 { app.params.k800_bright.value() } else { bright };
                if bright { format!("{ch} · BRIGHT") } else { ch.to_string() }
            } else if !app.params.cab_on.value() {
                "BYPASSED".to_string()
            } else if app.params.channel.value() == spec::ACOUSTIC {
                "MIC ONLY".to_string()
            } else {
                spec::CAB_MODELS[app.params.cab_model.value().clamp(0, 5) as usize].to_string()
            };
            // an electric amp with no speaker is easy to miss and hard to listen to
            let warn = i == 2 && !app.params.cab_on.value() && app.params.channel.value() != spec::ACOUSTIC;
            p.text_in(Font::Bold, 7.0, if warn { "OFF" } else { &s }, sub, 0.5, 0.5, if warn { WARN } else { DIM });
        }
        if i + 1 < PAGES.len() {
            p.text_in(Font::Bold, 12.0, "→", Rect::new(b.right(), b.y, gap, b.h), 0.5, 0.5, with_alpha(ACCENT, 120));
        }
        app.hits.push((b, Hit::Tab(i)));
    }
    let sr = app.shared.sample_rate.load(Ordering::Relaxed);
    let status = if let Some(a) = &app.audio {
        if a.host.running() { format!("{} · {} samples · CPU {:.0}%", a.host.status(), app.shared.block_size.load(Ordering::Relaxed), app.shared.cpu.load(Ordering::Relaxed) * 100.0) } else { a.error.clone().unwrap_or_else(|| a.host.status()) }
    } else if sr > 0.0 {
        format!("{:.1} kHz · {} smp · CPU {:.0}%", sr / 1000.0, app.shared.block_size.load(Ordering::Relaxed), app.shared.cpu.load(Ordering::Relaxed) * 100.0)
    } else {
        "audio stopped".to_string()
    };
    let st = Rect::new(tx + total + 20.0, ROW1, w - (tx + total + 20.0) - 24.0, ROW2);
    let status = if app.software_render() { format!("{status}  ·  CPU rendering (no GPU)") } else { status };
    let bad = app.audio.as_ref().is_some_and(|a| !a.host.running());
    p.text_fit(Font::Regular, 7.5, &status, st, 1.0, if bad { rgb(230, 120, 90) } else { DIM });
    knob_tooltips(app, p);
}

// ===================================================================== pedal pages

const IRON_TOP: Color = [52.0 / 255.0, 44.0 / 255.0, 38.0 / 255.0, 1.0];
const IRON_LOW: Color = [27.0 / 255.0, 22.0 / 255.0, 19.0 / 255.0, 1.0];
/// What is printed on a pedal's lid: cream, or dark on the two light enamels.
fn ink(id: &str) -> Color {
    if matches!(id, "wah" | "delay") { rgba(34, 24, 14, 235) } else { rgba(240, 226, 194, 235) }
}

/// Accent colours matching the enamel of the enclosures.
fn accent(id: &str) -> Color {
    match id {
        "comp" => rgb(214, 92, 76),
        "od" => rgb(86, 176, 130),
        "octave" => rgb(104, 160, 214),
        "wah" => rgb(224, 172, 62),
        "doubler" => rgb(206, 96, 128),
        "chorus" => rgb(70, 186, 178),
        "phaser" => rgb(238, 132, 60),
        "delay" => rgb(214, 192, 150),
        _ => rgb(142, 130, 226),
    }
}

/// Width of a small pedal at this pedal's height: concept measurements are fractions of it.
fn unit(b: Rect) -> f32 {
    b.h * 200.0 / 360.0
}

fn knob_size(b: Rect) -> f32 {
    unit(b) * 0.24
}

/// Knobs in two rows: small pedals 2 per row (odd one centred), wide pedals 4 per row.
fn knob_center(sp: &EffectSpec, b: Rect, k: usize) -> (f32, f32) {
    let n = sp.params.len();
    let per_row = if sp.wide { 4 } else { 2 };
    let (row, col) = (k / per_row, k % per_row);
    let in_row = per_row.min(n - row * per_row);
    let cx = if sp.wide {
        b.x + b.w * (0.5 + (col as f32 - (in_row as f32 - 1.0) / 2.0) * 0.2)
    } else {
        b.x + b.w * if in_row == 1 { 0.5 } else if col == 0 { 0.28 } else { 0.72 }
    };
    (cx, b.y + b.h * (0.095 + row as f32 * 0.18))
}

struct PedalLayout {
    bodies: Vec<Rect>,
    scale: f32,
    divider_y: f32,
}

fn pedal_layout(specs: &[EffectSpec], area: Rect) -> PedalLayout {
    // concept proportions: a small pedal is ~12% of the page width with ~0.9 pedal-widths between
    // pedals; the five-pedal effects page tightens the gaps so its pedals stay about the same size
    let (base_h, small_w, wide_w, top, bottom) = (360.0, 200.0, 390.0, 100.0, 124.0);
    let gap = if specs.len() > 4 { 120.0 } else { 176.0 };
    let total: f32 = specs.iter().map(|e| if e.wide { wide_w } else { small_w }).sum::<f32>() + gap * (specs.len() - 1) as f32;
    let s = ((area.w - 100.0) / total).min((area.h - top - bottom) / base_h).min(0.117 * area.w / small_w).clamp(0.45, 1.45);
    let mut x = area.x + (area.w - total * s) / 2.0;
    let y = area.y + top + (area.h - top - bottom - base_h * s) / 2.0;
    let bodies = specs
        .iter()
        .map(|e| {
            let w = if e.wide { wide_w } else { small_w } * s;
            let b = Rect::new(x, y, w, base_h * s);
            x += w + gap * s;
            b
        })
        .collect();
    PedalLayout { bodies, scale: s, divider_y: y + base_h * s + 30.0 * s }
}

/// The enclosure: side chrome ports cut from the concept, then the pastel body over them.
fn enclosure(app: &App, p: &mut Painter, sp: &EffectSpec, b: Rect) {
    let u = unit(b);
    let (left, right) = (app.tex("port_left.png"), app.tex("port_right.png"));
    let sz = |t: TexId| p.tex_sizes[t.0];
    let py = b.y + b.h * 0.44;
    let (lw0, lh0) = sz(left);
    let (lw, lh) = (u * 0.069, u * 0.069 * lh0 as f32 / lw0 as f32);
    p.image(left, Rect::new(b.x - lw + 1.0, py - lh / 2.0, lw, lh));
    let (rw0, rh0) = sz(right);
    let (rw, rh) = (u * 0.064, u * 0.064 * rh0 as f32 / rw0 as f32);
    p.image(right, Rect::new(b.right() - 1.0, py - rh / 2.0, rw, rh));
    p.image(app.tex(&format!("pastel_{}.png", sp.id)), b);
}

fn footswitch_rect(sp: &EffectSpec, b: Rect, second: bool) -> Rect {
    let u = unit(b);
    let fs = u * 0.29;
    let cx = if sp.has_tap { b.x + b.w * if second { 0.7 } else { 0.3 } } else { b.cx() };
    Rect::centered(cx, b.y + b.h * 0.755, fs, fs)
}

fn led_rect(sp: &EffectSpec, b: Rect, second: bool) -> Rect {
    let u = unit(b);
    let s = u * 0.085;
    let cx = if sp.has_tap { b.x + b.w * if second { 0.7 } else { 0.3 } } else { b.cx() };
    Rect::centered(cx, b.y + b.h * 0.615, s, s)
}

fn pedal_page(app: &mut App, p: &mut Painter, area: Rect, post: bool) {
    let specs: &[EffectSpec] = if post { &spec::POST } else { &spec::PRE };
    let (title, subtitle) = if post {
        ("POST EFFECTS", "Stereo doubler, modulation, delay and reverb after the cab — delay and reverb tails ring out when switched off")
    } else {
        ("PRE-AMP PEDALS", "Dynamics, octave, wah and drive in front of the amp, played left to right — click a footswitch to engage, drag knobs (Shift = fine, double-click = reset)")
    };
    let lay = pedal_layout(specs, area);
    let s = lay.scale;

    p.grad(area, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, title, 30.0, area.y + 20.0, rgb(246, 236, 216));
    p.text(Font::Regular, 9.0, subtitle, 33.0, area.y + 52.0, rgba(226, 212, 190, 160));

    // GPU soft shadows (light from the upper left: twice as far right as down), cached per layout:
    // the pedals with their ports on the slate, then knobs and footswitches on the pedal lids
    let u = unit(lay.bodies[0]);
    let key = layout_key(area, post as u64);
    let bodies = lay.bodies.clone();
    p.shadow(
        0,
        key,
        [
            ShadowTerm { dx: u * 0.024, dy: u * 0.012, blur: u * 0.015, strength: 0.6 },
            ShadowTerm { dx: u * 0.14, dy: u * 0.07, blur: u * 0.1, strength: 0.5 },
            ShadowTerm { dx: u * 0.32, dy: u * 0.16, blur: u * 0.32, strength: 0.4 },
        ],
        |op| {
            for (sp, b) in specs.iter().zip(&bodies) {
                enclosure(app, op, sp, *b);
            }
        },
        None,
    );
    for (sp, b) in specs.iter().zip(&lay.bodies) {
        enclosure(app, p, sp, *b);
    }
    let parts = |op: &mut Painter| {
        for (sp, b) in specs.iter().zip(&bodies) {
            let ks = knob_size(*b);
            for k in 0..sp.params.len() {
                let (cx, cy) = knob_center(sp, *b, k);
                op.image(app.tex(&format!("knob_{}.png", sp.id)), Rect::centered(cx, cy, ks, ks));
            }
            let fs = app.tex(&format!("footswitch_{}.png", sp.id));
            op.image(fs, footswitch_rect(sp, *b, false));
            if sp.has_tap {
                op.image(fs, footswitch_rect(sp, *b, true));
            }
        }
    };
    let lids = |op: &mut Painter| {
        for (sp, b) in specs.iter().zip(&bodies) {
            op.image(app.tex(&format!("pastel_{}.png", sp.id)), *b);
        }
    };
    p.shadow(
        1,
        key,
        [
            ShadowTerm { dx: u * 0.03, dy: u * 0.015, blur: u * 0.012, strength: 0.75 },
            ShadowTerm { dx: u * 0.14, dy: u * 0.07, blur: u * 0.06, strength: 0.65 },
            ShadowTerm { dx: u * 0.24, dy: u * 0.12, blur: u * 0.16, strength: 0.4 },
        ],
        parts,
        Some(&lids),
    );

    for (i, (sp, b)) in specs.iter().zip(&lay.bodies).enumerate() {
        let b = *b;
        let params = app.params.clone();
        let fx = if post { &params.post[i] } else { &params.pre[i] };
        let on = fx.on.value();
        print(p, sp, b, s);

        let ks = knob_size(b);
        let img = app.tex(&format!("knob_{}.png", sp.id));
        for k in 0..sp.params.len() {
            let (cx, cy) = knob_center(sp, b, k);
            let kn = if post { Knob::Post(i, k) } else { Knob::Pre(i, k) };
            knob(app, p, Rect::centered(cx, cy, ks, ks), kn, img, KnobLook { pointer_to: 0.44, ticks: None, baked_shadow: true, pointer: rgb(250, 248, 240) });
        }

        let fs_img = app.tex(&format!("footswitch_{}.png", sp.id));
        let dot = app.tex(&format!("led_off_{}.png", sp.id));
        let stomp = Hit::Stomp(post, i);
        let fr = footswitch_rect(sp, b, false);
        p.image(fs_img, if pressed(app, stomp) { fr.inflate(-2.0, -2.0) } else { fr });
        app.hits.push((fr.inflate(10.0, 10.0), stomp));
        led_glow(app, p, led_rect(sp, b, false), on, dot, None);
        if sp.has_tap {
            let tr = footswitch_rect(sp, b, true);
            // the delay's tap sets its time, the wah's its sweep
            let (tap, period) = if post { (Hit::Tap, spec::delay_time_ms(fx.knobs[0].value())) } else { (Hit::WahTap, 1000.0 / spec::wah_rate_hz(fx.knobs[2].value())) };
            p.image(fs_img, if pressed(app, tap) { tr.inflate(-2.0, -2.0) } else { tr });
            app.hits.push((tr.inflate(10.0, 10.0), tap));
            let period = period.max(1.0) as u128;
            let blink = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % period < 70).unwrap_or(false);
            led_glow(app, p, led_rect(sp, b, true), blink, dot, Some(rgb(120, 255, 150)));
        }
    }

    // divider and caption row
    let r = area;
    p.fill(Rect::new(40.0, lay.divider_y, r.w - 80.0, 1.0), rgba(255, 255, 255, 40));
    let mut slots = vec![0.0; specs.len()];
    for i in 0..specs.len() {
        let cx = lay.bodies[i].cx();
        let left = if i > 0 { cx - lay.bodies[i - 1].cx() } else { 2.0 * (cx - 20.0) };
        let right = if i + 1 < specs.len() { lay.bodies[i + 1].cx() - cx } else { 2.0 * (r.w - 20.0 - cx) };
        slots[i] = left.min(right) * 0.92;
    }
    let mut cs = (r.w / 80.0).clamp(11.0, 22.0);
    for (i, sp) in specs.iter().enumerate() {
        cs = cs.min(20.0 * slots[i] / text::measure(Font::Bold, 20.0, sp.caption));
    }
    let cs = cs.max(6.0);
    let ch = text::line_metrics(Font::Bold, cs).height() * 1.1;
    for (i, sp) in specs.iter().enumerate() {
        let b = lay.bodies[i];
        let on = if post { app.params.post[i].on.value() } else { app.params.pre[i].on.value() };
        let cr = Rect::new(b.cx() - slots[i] / 2.0, lay.divider_y + 12.0, slots[i], ch);
        p.text_in(Font::Bold, cs, sp.caption, cr, 0.5, 0.5, if on { rgb(245, 246, 248) } else { rgba(245, 246, 248, 105) });
        if on {
            let uw = (b.w * 0.3).min(46.0 * s);
            p.rrect(Rect::new(b.cx() - uw / 2.0, cr.bottom() + 4.0 * s, uw, (3.0 * s).max(2.0)), 1.5 * s, accent(sp.id));
        }
        // what the pedal's selector knob is on, which its pointer alone doesn't say
        let k = match sp.id {
            "octave" => 2,
            "wah" => 1,
            _ => continue,
        };
        let says = (sp.params[k].fmt)(app.params.pre[i].knobs[k].value());
        p.text_in(Font::Semibold, (cs * 0.6).max(7.5), &says, Rect::new(cr.x, cr.bottom() + 10.0 * s, cr.w, cs * 1.4), 0.5, 0.5, if on { accent(sp.id) } else { rgba(245, 246, 248, 80) });
    }
}

/// Text printed on the lid: knob labels, the pedal name, ON/TAP.
fn print(p: &mut Painter, sp: &EffectSpec, b: Rect, s: f32) {
    let ink = ink(sp.id);
    let u = unit(b);
    let kf = (6.75 * s).max(5.6);
    let ks = knob_size(b);
    // drawn at 80% size but letter-spaced out to the width the label has at full size
    for (k, ps) in sp.params.iter().enumerate() {
        let (cx, cy) = knob_center(sp, b, k);
        let width = text::measure(Font::Semibold, kf, ps.name);
        let top = cy + ks / 2.0 + (text::line_metrics(Font::Semibold, kf).height() - text::line_metrics(Font::Semibold, kf * 0.8).height()) / 2.0 + kf * 0.75;
        p.text_spaced(Font::Semibold, kf * 0.8, ps.name, cx - width / 2.0, top, width, ink);
    }
    let _ = u;

    // the pedal name: one bold line, or two lines with the top word in the regular weight. Every pedal
    // on both pages uses GREEN DRIVE's size (two lines fitted to a small pedal), so the names match;
    // a name only shrinks below it if it couldn't otherwise fit its own pedal.
    let words: Vec<&str> = sp.name.splitn(2, ' ').collect();
    let name_r = Rect::new(b.x + b.w * 0.08, b.y + b.h * 0.405, b.w * 0.84, b.h * 0.155);
    let fonts: Vec<Font> = if words.len() == 2 { vec![Font::Regular, Font::Bold] } else { vec![Font::Bold] };
    let mut nf = pedal_name_size(b);
    for (w, f) in words.iter().zip(&fonts) {
        nf = nf.min(20.0 * name_r.w / text::measure(*f, 20.0, w));
    }
    let nf = nf.max(8.0);
    let lh = text::line_metrics(Font::Bold, nf).height() * 0.9;
    let mut ny = name_r.y + (name_r.h - lh * words.len() as f32) / 2.0;
    for (w, f) in words.iter().zip(&fonts) {
        p.text_in(*f, nf, w, Rect::new(b.x, ny, b.w, lh), 0.5, 0.5, ink);
        ny += lh;
    }

    if sp.has_tap {
        let lf = (7.5 * s).max(6.0);
        let ly = b.y + b.h * 0.615;
        p.text_in(Font::Bold, lf, "ON", Rect::new(b.x + b.w * 0.3 + 10.0 * s, ly - lf, 60.0, lf * 2.0), 0.0, 0.5, ink);
        p.text_in(Font::Bold, lf, "TAP", Rect::new(b.x + b.w * 0.7 + 10.0 * s, ly - lf, 60.0, lf * 2.0), 0.0, 0.5, ink);
    }
}

/// Font size of "GREEN DRIVE" (two lines) fitted to a small pedal of this height: the size every
/// pedal name uses.
fn pedal_name_size(b: Rect) -> f32 {
    let s = b.h / 360.0;
    let small_w = unit(b);
    let name_w = small_w * 0.84;
    let name_h = b.h * 0.155;
    let lh_unit = text::line_metrics(Font::Bold, 1.0).height();
    let mut nf = (28.0 * s).min(name_h / (2.0 * lh_unit * 0.9));
    for (w, f) in [("GREEN", Font::Regular), ("DRIVE", Font::Bold)] {
        nf = nf.min(20.0 * name_w / text::measure(f, 20.0, w));
    }
    nf
}

/// The concept's LED: the unlit dot, or its glow (3x the LED size) when lit; `tint` recolours the glow.
fn led_glow(app: &App, p: &mut Painter, r: Rect, on: bool, off: TexId, tint: Option<Color>) {
    if !on {
        p.image(off, r);
        return;
    }
    let glow = app.tex("led_glow.png");
    p.image_tinted(glow, r.inflate(r.w, r.h), tint.unwrap_or([1.0; 4]));
}

fn layout_key(area: Rect, extra: u64) -> u64 {
    ((area.w as u64) << 40) ^ ((area.h as u64) << 20) ^ ((area.y as u64) << 8) ^ extra
}

// ===================================================================== amp page

/// Cabinet width relative to the head in the stack render.
const AMP_CAB_W: f32 = 1.15;

/// The stack's width on the page: as wide as fits, but never so big that the head's bottom edge (`rel` wide, `aspect` high
/// to its width) goes off the page, as it would with the recorder open.
fn stack_width(r: Rect, rel: f32, aspect: f32) -> f32 {
    ((r.w - 100.0) / AMP_CAB_W).min(1400.0).max(600.0).min((r.h - 96.0 - 14.0) / (rel * aspect))
}

/// The amp page: the head that plays the current channel, and the selector between them.
fn amp_page(app: &mut App, p: &mut Painter, r: Rect) {
    let head = spec::head_of(app.params.channel.value());
    match head {
        spec::HEAD_K800 => kestrel_page(app, p, r),
        spec::HEAD_WREN => wren_page(app, p, r),
        _ => myna_page(app, p, r),
    }
    head_select(app, p, r, head);
}

/// The heads offered by the amp page's HEAD dropdown, in `spec::HEAD_*` order: (name, blurb, faceplate image).
const HEADS: [(&str, &str, &str); 3] = [
    ("MOLTEN", "2-channel lead, Soldano SLO-100", "myna_head.png"),
    ("BLACKIRON", "Lead head, Marshall JCM800 2203", "kestrel_head.png"),
    ("FLUX", "Acoustic guitar simulator (original design)", "wren_head.png"),
];

/// A head's faceplate shrunk to fit `b` (aspect kept, centred), on a dark well.
fn head_thumb(app: &App, p: &mut Painter, b: Rect, img: &str) {
    p.rrect(b, 3.0, rgb(16, 16, 18));
    let (iw, ih) = app.tex_size(img);
    let s = ((b.w - 4.0) / iw).min((b.h - 4.0) / ih);
    let head = Rect::new(b.cx() - iw * s / 2.0, b.cy() - ih * s / 2.0, iw * s, ih * s);
    p.image(app.tex(img), head);
    if img == "wren_head.png" {
        // the WREN's knobs too
        let kd = head.w * W_KNOB_TEX_D;
        for i in 0..7 {
            p.image(app.tex(W_KNOB_IMG[i]), Rect::centered(head.x + head.w * W_KNOB_X[i], head.y + head.h * W_KNOB_Y[i], kd, kd));
        }
    } else if img == "myna_head.png" {
        // the MYNA's panel is cleared too: its knobs, toggles and lamp
        let at = |f: (f32, f32)| (head.x + head.w * f.0, head.y + head.h * f.1);
        let put = |p: &mut Painter, img: &str, c: (f32, f32), d: f32| p.image(app.tex(img), Rect::centered(c.0, c.1, head.w * d, head.w * d));
        for i in 0..10 {
            put(p, M_KNOB_IMG[i], at((M_KNOB_X[i], M_KNOB_Y[i])), M_KNOB_TEX_D);
        }
        put(p, "myna_channel_down.png", at(M_CHANNEL), M_CHANNEL_D);
        for (j, fx) in M_RIGHT_X.iter().enumerate() {
            let (img, d) = if j == 2 { ("myna_lamp_on.png", M_LAMP_D) } else { (if j >= 3 { "myna_toggle_up.png" } else { "myna_toggle_down.png" }, M_TOGGLE_D) };
            put(p, img, at((*fx, M_ROW_Y)), d);
        }
    }
}

/// The HEAD dropdown at the top right of the amp page: the current head's thumbnail and name, opening into a
/// list of every head with a larger thumbnail.
fn head_select(app: &mut App, p: &mut Painter, r: Rect, cur: usize) {
    // big enough that the head's name is the size of the page title beside it
    let (bw, bh) = (320.0, 44.0);
    let br = Rect::new(r.right() - 30.0 - bw, r.y + 12.0, bw, bh);
    let open = app.head_menu;
    p.text_in(Font::Bold, 8.0, "HEAD", Rect::new(br.x - 60.0, br.y, 52.0, bh), 1.0, 0.5, DIM);
    let bg = if open { rgb(51, 51, 54) } else if hot(app, Hit::HeadMenu) { rgb(41, 41, 44) } else { rgb(27, 27, 30) };
    p.rrect(br, 6.0, bg);
    p.rrect_stroke(br, 6.0, 1.0, with_alpha(ACCENT, 110));
    let (name, _, img) = HEADS[cur];
    head_thumb(app, p, Rect::new(br.x + 5.0, br.y + 5.0, 72.0, bh - 10.0), img);
    p.text_fit(Font::Semibold, 15.0, name, Rect::new(br.x + 88.0, br.y, bw - 118.0, bh), 0.0, TEXT);
    p.text_in(Font::Bold, 13.0, if open { "▴" } else { "▾" }, Rect::new(br.right() - 26.0, br.y, 20.0, bh), 0.5, 0.5, ACCENT);
    app.hits.push((br, Hit::HeadMenu));
    if !open {
        return;
    }

    let row = 52.0;
    let mw = 320.0f32.max(bw);
    let notice = wrap_lines(Font::Regular, NOTICE_PT, TRADEMARK_NOTICE, mw - 28.0);
    let foot = 14.0 + notice.len() as f32 * NOTICE_LINE;
    let m = Rect::new(br.right() - mw, br.bottom() + 4.0, mw, HEADS.len() as f32 * row + 8.0 + foot);
    p.rrect(Rect::new(m.x + 4.0, m.y + 6.0, m.w, m.h), 8.0, rgba(0, 0, 0, 120));
    p.rrect(m, 8.0, rgb(27, 27, 30));
    p.rrect_stroke(m, 8.0, 1.0, rgb(71, 71, 74));
    app.hits.push((m, Hit::Block));
    // the footer: the trademark notice under the list
    let fy = m.y + 4.0 + HEADS.len() as f32 * row + 6.0;
    p.line(m.x + 14.0, fy, m.right() - 14.0, fy, 1.0, rgba(255, 255, 255, 18));
    for (k, line) in notice.iter().enumerate() {
        p.text(Font::Regular, NOTICE_PT, line, m.x + 14.0, fy + 6.0 + k as f32 * NOTICE_LINE, rgba(205, 210, 220, 110));
    }
    for (i, &(name, blurb, img)) in HEADS.iter().enumerate() {
        let hit = Hit::AmpModel(i as u8);
        let ir = Rect::new(m.x + 4.0, m.y + 4.0 + i as f32 * row, m.w - 8.0, row);
        if i == cur {
            p.rrect(ir, 5.0, rgb(44, 44, 48));
            p.rrect_stroke(ir, 5.0, 1.0, with_alpha(ACCENT, 70));
        } else if hot(app, hit) {
            p.rrect(ir, 5.0, rgb(58, 58, 61));
        }
        head_thumb(app, p, Rect::new(ir.x + 6.0, ir.y + 6.0, 86.0, row - 12.0), img);
        let tx = ir.x + 102.0;
        let tw = ir.right() - tx - 22.0;
        p.text_fit(Font::Bold, 9.5, name, Rect::new(tx, ir.y + 8.0, tw, 18.0), 0.0, if i == cur { rgb(255, 255, 255) } else { TEXT });
        p.text_fit(Font::Regular, 7.5, blurb, Rect::new(tx, ir.y + 26.0, tw, 16.0), 0.0, DIM);
        if i == cur {
            p.text_in(Font::Bold, 9.5, "✓", Rect::new(ir.right() - 22.0, ir.y, 18.0, row), 0.5, 0.5, ACCENT);
        }
        app.hits.push((ir, hit));
    }
}

/// The legal notice at the foot of the HEAD dropdown: the real amps the heads are based on are named only to describe them.
pub(crate) const TRADEMARK_NOTICE: &str = "Marshall, JCM800, Soldano and SLO-100 are trademarks or registered trademarks of their respective owners (e.g. Boutique Amps Distribution for Soldano and SLO-100). They are named only to identify the amps whose sound was studied. Tube Foundry is not affiliated with or endorsed by them.";
const NOTICE_PT: f32 = 7.0;
const NOTICE_LINE: f32 = 11.0;

/// `s` word-wrapped to lines no wider than `width`.
fn wrap_lines(font: Font, pt: f32, s: &str, width: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in s.split(' ') {
        let trial = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if !cur.is_empty() && text::measure(font, pt, &trial) > width {
            lines.push(std::mem::replace(&mut cur, w.to_string()));
        } else {
            cur = trial;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

// ------------------------------------------------------------------ KESTREL K-800

// The faceplate is the concept render itself (tools/gen_kestrel_panel.py, cut by tools/cut_kestrel.py), with
// every knob, jack, toggle and the jewel as drawn; the page only adds what moves. Positions are fractions of
// kestrel_head.png, as printed by tools/cut_kestrel.py.
/// PRESENCE BASS MIDDLE TREBLE MASTER PREAMP: the six a 2203 has.
/// Each knob's pivot: the centre of its skirt and of its printed scale (tools/kestrel_scale.py).
const K_KNOB_X: [f32; 6] = [0.2883, 0.3584, 0.4249, 0.4926, 0.5585, 0.6225];
const K_KNOB_Y: f32 = 0.7125;
const K_KNOB_D: f32 = 0.0557;
const K_JACK_HIGH: (f32, f32) = (0.1053, 0.7494);
const K_BRIGHT: (f32, f32) = (0.1627, 0.7494);
const K_JACK_LOW: (f32, f32) = (0.2206, 0.7494);
const K_STANDBY: (f32, f32) = (0.7483, 0.7177);
const K_POWER: (f32, f32) = (0.8131, 0.7177);
const K_JEWEL: (f32, f32) = (0.8857, 0.7086);
/// Patches of the render with the switch in its other position (BRIGHT and both toggles down, jewel unlit).
const K_BRIGHT_PATCH: [f32; 4] = [0.1469, 0.7154, 0.1785, 0.7834];
const K_STANDBY_PATCH: [f32; 4] = [0.7209, 0.6587, 0.7757, 0.7766];
const K_POWER_PATCH: [f32; 4] = [0.7857, 0.6587, 0.8404, 0.7766];
const K_JEWEL_PATCH: [f32; 4] = [0.8594, 0.6519, 0.9121, 0.7653];
/// Jack bore diameter, as a fraction of the head's width.
const K_JACK_D: f32 = 0.0135;
/// The head's width relative to the Onyx head's (it is a taller box).
const K_WIDTH: f32 = 0.9;

fn kestrel_page(app: &mut App, p: &mut Painter, r: Rect) {
    let (kw0, kh0) = app.tex_size("kestrel_head.png");
    let (cw0, ch0) = app.tex_size("amp_cab.png");
    let hw = stack_width(r, K_WIDTH, kh0 / kw0);
    let kw = hw * K_WIDTH;
    let head = Rect::new(r.x + (r.w - kw) / 2.0, r.y + 96.0, kw, kw * kh0 / kw0);
    let cw = hw * AMP_CAB_W;
    let cab = Rect::new(r.x + (r.w - cw) / 2.0, head.bottom() - head.h * 0.004, cw, cw * ch0 / cw0);
    let at = |f: (f32, f32)| (head.x + head.w * f.0, head.y + head.h * f.1);
    let patch = |b: [f32; 4]| Rect::new(head.x + head.w * b[0], head.y + head.h * b[1], head.w * (b[2] - b[0]), head.h * (b[3] - b[1]));

    p.grad(r, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, "AMPLIFIER", 30.0, r.y + 20.0, rgb(246, 236, 216));
    p.text(Font::Regular, 9.0, "BLACKIRON, based on the Marshall JCM800 2203: PREAMP is the gain, MASTER pushes the power amp — click a jack for the HIGH or LOW input", 33.0, r.y + 52.0, rgba(226, 212, 190, 160));

    let u = kw / 1.6;
    let key = layout_key(r, 8);
    let (head_t, cab_t) = (app.tex("kestrel_head.png"), app.tex("kestrel_cab.png"));
    p.shadow(
        2,
        key,
        [
            ShadowTerm { dx: u * 0.012, dy: u * 0.006, blur: u * 0.01, strength: 0.6 },
            ShadowTerm { dx: u * 0.07, dy: u * 0.035, blur: u * 0.05, strength: 0.5 },
            ShadowTerm { dx: u * 0.16, dy: u * 0.08, blur: u * 0.16, strength: 0.4 },
        ],
        |op| {
            op.image(cab_t, cab);
            op.image(head_t, head);
        },
        None,
    );
    p.image(cab_t, cab);
    p.image(head_t, head);
    let ring = |p: &mut Painter, c: (f32, f32), d: f32| p.ellipse_stroke(Rect::centered(c.0, c.1, d, d), 1.4, rgba(255, 255, 255, 110));

    // the knobs are the render's own; a pointer shows where each is set
    let kd = kw * K_KNOB_D;
    for (i, fx) in K_KNOB_X.iter().enumerate() {
        let k = Knob::Amp(spec::K800_KNOBS[i].0);
        let c = at((*fx, K_KNOB_Y));
        let v = app.params.knob(k).value();
        let ang = (-150.0 + 300.0 * v - 90.0f32).to_radians();
        let (p0, p1) = (kd * 0.12, kd * 0.47);
        let (x0, y0, x1, y1) = (c.0 + ang.cos() * p0, c.1 + ang.sin() * p0, c.0 + ang.cos() * p1, c.1 + ang.sin() * p1);
        let w = (kd * 0.045).max(1.6);
        p.line(x0, y0, x1, y1, w + 2.0, rgba(0, 0, 0, 170));
        p.line(x0, y0, x1, y1, w, rgb(250, 248, 240));
        let kr = Rect::centered(c.0, c.1, kd, kd);
        if hot(app, Hit::Knob(k)) {
            ring(p, c, kd * 1.12);
        }
        app.hits.push((kr.inflate(6.0, 6.0), Hit::Knob(k)));
    }

    // input jacks: the selected one has the guitar's plug in it
    let ch = app.params.channel.value();
    let jd = kw * K_JACK_D;
    for (j, pos) in [K_JACK_HIGH, K_JACK_LOW].into_iter().enumerate() {
        let c = at(pos);
        let chan = spec::K800_HIGH + j as i32;
        if ch == chan {
            // a chrome sleeve filling the bore, the plug's black barrel inside it
            let jr = Rect::centered(c.0, c.1, jd * 1.3, jd * 1.3);
            p.ellipse(jr.inflate(jd * 0.12, jd * 0.12), rgba(0, 0, 0, 120));
            p.grad(jr, jr.w * 0.5, rgb(236, 236, 234), rgb(112, 112, 116));
            p.grad(jr.inflate(-jd * 0.28, -jd * 0.28), jd * 0.4, rgb(78, 78, 82), rgb(10, 10, 12));
        }
        if hot(app, Hit::Channel(chan as u8)) {
            ring(p, c, jd * 2.6);
        }
        app.hits.push((Rect::centered(c.0, c.1, jd * 2.6, jd * 2.6), Hit::Channel(chan as u8)));
    }

    // BRIGHT: the render has the mini toggle up (on), the patch down
    let c = at(K_BRIGHT);
    if !app.params.k800_bright.value() {
        p.image(app.tex("kestrel_bright_off.png"), patch(K_BRIGHT_PATCH));
    }
    if hot(app, Hit::KBright) {
        ring(p, c, jd * 2.6);
    }
    app.hits.push((Rect::centered(c.0, c.1, jd * 2.6, jd * 2.6), Hit::KBright));

    // STANDBY (the big black toggle) and POWER (the chrome one): the render has both up, the patches down
    if app.params.standby.value() {
        p.image(app.tex("kestrel_standby_off.png"), patch(K_STANDBY_PATCH));
    }
    let on = app.audio.is_none() || app.audio_running();
    if !on {
        p.image(app.tex("kestrel_power_off.png"), patch(K_POWER_PATCH));
        p.image(app.tex("kestrel_jewel_off.png"), patch(K_JEWEL_PATCH));
    } else {
        let jc = at(K_JEWEL);
        let g = kw * 0.05;
        p.glow(Rect::centered(jc.0, jc.1, g, g), rgba(255, 40, 30, 90), rgba(255, 40, 30, 0), 0.15);
    }
    let sb = patch(K_STANDBY_PATCH);
    if hot(app, Hit::Standby) {
        ring(p, at(K_STANDBY), sb.w * 0.9);
    }
    app.hits.push((sb, Hit::Standby));
    if app.audio.is_some() {
        let pw = patch(K_POWER_PATCH);
        if hot(app, Hit::Power) {
            ring(p, at(K_POWER), pw.w * 0.9);
        }
        app.hits.push((pw, Hit::Power));
        app.hits.push((patch(K_JEWEL_PATCH), Hit::Power));
    }
}

// ------------------------------------------------------------------ WREN

// The acoustic channel's head. The faceplate is the concept render (concepts/acoustic_W3wren_3mesh_802.png)
// with its control panel cleared and the lit power lamp kept; tools/cut_wren.py cuts it and prints these
// positions as fractions of wren_head.png. The knobs and small buttons are the render's own.
/// BODY BASS MID TREBLE AIR RESO LEVEL, each where it stands in the render.
const W_KNOB_X: [f32; 7] = [0.2685, 0.3401, 0.4123, 0.4851, 0.5583, 0.6298, 0.7042];
const W_KNOB_Y: [f32; 7] = [0.8072, 0.8072, 0.8079, 0.8085, 0.8098, 0.8111, 0.8118];
/// DECAY, a brass toggle left of the knobs.
const W_DECAY_X: f32 = 0.1500;
/// BRIGHT, a brass toggle between the knobs and the lamp.
const W_BRIGHT_X: f32 = 0.7783;
const W_ROW_Y: f32 = 0.8092;
/// The labels' centre.
const W_LABEL_Y: f32 = 0.7025;
/// Fractions of the head's width (tools/cut_wren_knob.py): a knob's cap and skirt (for its shadow), its sprite with
/// the printed ticks, and the turning faces.
const W_KNOB_D: f32 = 0.0460;
const W_KNOB_TEX_D: f32 = 0.0836;
const W_CAP_D: [f32; 7] = [0.0393, 0.0399, 0.0393, 0.0386, 0.0386, 0.0393, 0.0386];
const W_KNOB_IMG: [&str; 7] = ["wren_knob0.png", "wren_knob1.png", "wren_knob2.png", "wren_knob3.png", "wren_knob4.png", "wren_knob5.png", "wren_knob6.png"];
const W_CAP_IMG: [&str; 7] = ["wren_cap0.png", "wren_cap1.png", "wren_cap2.png", "wren_cap3.png", "wren_cap4.png", "wren_cap5.png", "wren_cap6.png"];
const W_LAMP: (f32, f32) = (0.8613, 0.7981);
/// The lamp unlit (wren_lamp_off.png), over the render's lit lamp.
const W_LAMP_PATCH: [f32; 4] = [0.8309, 0.7361, 0.8904, 0.8577];
/// The lamp lit with its halo (wren_lamp_on.png).
const W_LAMP_ON_PATCH: [f32; 4] = [0.81188, 0.69604, 0.91125, 0.89911];
/// The head's width relative to the Onyx head's (it is a taller box).
const W_WIDTH: f32 = 0.88;
/// A toggle's nut, across the flats, as a fraction of the head's width; and the nut's width in its sprites
/// (wren_toggle_up.png / _down.png, printed by tools/cut_wren_toggle.py).
const W_TOGGLE_D: f32 = 0.030;
const W_TOGGLE_NUT: f32 = 0.4167;

fn wren_page(app: &mut App, p: &mut Painter, r: Rect) {
    const PRINT: Color = [58.0 / 255.0, 52.0 / 255.0, 46.0 / 255.0, 0.92];
    let (ww0, wh0) = app.tex_size("wren_head.png");
    let (cw0, ch0) = app.tex_size("wren_cab.png");
    let hw = stack_width(r, W_WIDTH, wh0 / ww0);
    let ww = hw * W_WIDTH;
    let head = Rect::new(r.x + (r.w - ww) / 2.0, r.y + 96.0, ww, ww * wh0 / ww0);
    let cw = hw * AMP_CAB_W;
    let cab = Rect::new(r.x + (r.w - cw) / 2.0, head.bottom() - head.h * 0.004, cw, cw * ch0 / cw0);
    let at = |fx: f32, fy: f32| (head.x + head.w * fx, head.y + head.h * fy);
    let patch = |b: [f32; 4]| Rect::new(head.x + head.w * b[0], head.y + head.h * b[1], head.w * (b[2] - b[0]), head.h * (b[3] - b[1]));

    p.grad(r, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, "AMPLIFIER", 30.0, r.y + 20.0, rgb(246, 236, 216));
    p.text(Font::Regular, 9.0, "FLUX, an original design: turns an electric guitar into a miked acoustic — DECAY shortens the ring, BRIGHT adds bite", 33.0, r.y + 52.0, rgba(226, 212, 190, 160));

    // GPU soft shadows like the KESTREL page: the stack on the slate, then the knobs on the panel
    let u = ww / 1.6;
    let key = layout_key(r, 9);
    let (head_t, cab_t) = (app.tex("wren_head.png"), app.tex("wren_cab.png"));
    p.shadow(
        2,
        key,
        [
            ShadowTerm { dx: u * 0.012, dy: u * 0.006, blur: u * 0.01, strength: 0.6 },
            ShadowTerm { dx: u * 0.07, dy: u * 0.035, blur: u * 0.05, strength: 0.5 },
            ShadowTerm { dx: u * 0.16, dy: u * 0.08, blur: u * 0.16, strength: 0.4 },
        ],
        |op| {
            op.image(cab_t, cab);
            op.image(head_t, head);
        },
        None,
    );
    p.image(cab_t, cab);
    p.image(head_t, head);

    let kd = ww * W_KNOB_TEX_D;
    let parts = |op: &mut Painter| {
        for i in 0..7 {
            let c = at(W_KNOB_X[i], W_KNOB_Y[i]);
            let d = ww * W_KNOB_D;
            op.ellipse(Rect::centered(c.0 + d * 0.04, c.1 - d * 0.05, d, d), [0.0, 0.0, 0.0, 1.0]);
        }
    };
    let face = |op: &mut Painter| op.image(head_t, head);
    p.shadow(
        3,
        layout_key(r, 10),
        [
            ShadowTerm { dx: kd * 0.03, dy: kd * 0.04, blur: kd * 0.03, strength: 0.5 },
            ShadowTerm { dx: kd * 0.09, dy: kd * 0.11, blur: kd * 0.09, strength: 0.4 },
            ShadowTerm { dx: kd * 0.19, dy: kd * 0.23, blur: kd * 0.2, strength: 0.25 },
        ],
        parts,
        Some(&face),
    );

    // printing on the panel: labels above the controls, dark on the cream
    let lf = (ww / 140.0).clamp(6.0, 9.5);
    let label = |p: &mut Painter, x: f32, s: &str| p.text_in(Font::ArialBold, lf, s, Rect::new(x - 60.0, head.y + head.h * W_LABEL_Y - lf, 120.0, lf * 2.0), 0.5, 0.5, PRINT);

    // the render's knobs (tools/cut_wren_knob.py): body, ticks and index line stay put, the cap's face turns
    for i in 0..7 {
        let c = at(W_KNOB_X[i], W_KNOB_Y[i]);
        p.image(app.tex(W_KNOB_IMG[i]), Rect::centered(c.0, c.1, kd, kd));
        let v = app.params.knob(Knob::Amp(i)).value();
        let d = ww * W_CAP_D[i];
        p.image_rotated(app.tex(W_CAP_IMG[i]), Rect::centered(c.0, c.1, d, d), (-150.0 + 300.0 * v).to_radians());
        let hit = ww * W_KNOB_D;
        app.hits.push((Rect::centered(c.0, c.1, hit, hit).inflate(6.0, 6.0), Hit::Knob(Knob::Amp(i))));
        label(p, c.0, spec::ACOUSTIC_KNOB_NAMES[i]);
    }

    // DECAY and BRIGHT: the brass toggle render (tools/cut_wren_toggle.py), bat up when on
    let ring = |p: &mut Painter, c: (f32, f32), d: f32| p.ellipse_stroke(Rect::centered(c.0, c.1, d, d), 1.4, with_alpha(PRINT, 140));
    let nut = ww * W_TOGGLE_D;
    let sd = nut / 1.25;
    let (t_up, t_down) = (app.tex("wren_toggle_up.png"), app.tex("wren_toggle_down.png"));
    let toggle = |p: &mut Painter, c: (f32, f32), on: bool| {
        let s = nut / W_TOGGLE_NUT;
        p.image(if on { t_up } else { t_down }, Rect::centered(c.0, c.1, s, s));
    };
    let c = at(W_DECAY_X, W_ROW_Y);
    toggle(p, c, app.params.decay.value());
    label(p, c.0, "DECAY");
    if hot(app, Hit::Decay) {
        ring(p, c, sd * 2.4);
    }
    app.hits.push((Rect::centered(c.0, c.1, sd * 2.4, sd * 2.4), Hit::Decay));
    let c = at(W_BRIGHT_X, W_ROW_Y);
    toggle(p, c, app.params.bright.value());
    label(p, c.0, "BRIGHT");
    if hot(app, Hit::Bright) {
        ring(p, c, sd * 2.4);
    }
    app.hits.push((Rect::centered(c.0, c.1, sd * 2.4, sd * 2.4), Hit::Bright));

    // power: the lamp lit and glowing, or put out
    let on = app.audio.is_none() || app.audio_running();
    let lc = at(W_LAMP.0, W_LAMP.1);
    if on {
        p.image(app.tex("wren_lamp_on.png"), patch(W_LAMP_ON_PATCH));
    } else {
        p.image(app.tex("wren_lamp_off.png"), patch(W_LAMP_PATCH));
    }
    label(p, lc.0, "POWER");
    if app.audio.is_some() {
        let lr = Rect::centered(lc.0, lc.1, ww * 0.05, ww * 0.05);
        if hot(app, Hit::Power) {
            ring(p, lc, lr.w);
        }
        app.hits.push((lr, Hit::Power));
    }
}

// ------------------------------------------------------------------ MYNA

// The MYNA: a two-channel 100 W lead head in the SLO-100 family (dsp::amp_myna). The faceplate is the concept render
// (concepts/myna_F_2002.png) with its silver panel cleared and the MYNA logo kept; tools/cut_myna.py cuts it and the
// controls, and prints these positions as fractions of myna_head.png.
/// NORMAL GAIN VOLUME, OVERDRIVE GAIN VOLUME, BASS MIDDLE TREBLE PRESENCE DEPTH MASTER (`spec::myna` order): each
/// channel's GAIN and VOLUME as far apart as the tone knobs, on one row, with the slot toggle centred between the
/// pairs; the rest where they stand in the render.
const M_KNOB_X: [f32; 10] = [0.0833, 0.1375, 0.2316, 0.2858, 0.3471, 0.4018, 0.4565, 0.5111, 0.5643, 0.6180];
const M_KNOB_Y: [f32; 10] = [0.7827, 0.7827, 0.7827, 0.7827, 0.7849, 0.7836, 0.7836, 0.7836, 0.7849, 0.7849];
/// A knob's sprite (with its soft contact shadow), as a fraction of the head's width; the knob itself (its hit area).
const M_KNOB_TEX_D: f32 = 0.0484;
const M_KNOB_D: f32 = 0.0383;
/// The printed scale round each knob: eleven ticks, 0 to 10, from M_SCALE_R out, short and long (0, 5 and 10).
const M_SCALE_R: f32 = 0.0202;
const M_TICK: (f32, f32) = (0.0029, 0.0051);
const M_KNOB_IMG: [&str; 10] = [
    "myna_knob0.png", "myna_knob1.png", "myna_knob2.png", "myna_knob3.png", "myna_knob4.png",
    "myna_knob5.png", "myna_knob6.png", "myna_knob7.png", "myna_knob8.png", "myna_knob9.png",
];
const M_KNOB_NAMES: [&str; 10] = ["GAIN", "VOLUME", "GAIN", "VOLUME", "BASS", "MIDDLE", "TREBLE", "PRESENCE", "DEPTH", "MASTER"];
/// The NORMAL / OVERDRIVE slot toggle between the two channels' knobs, and its square sprite's width.
const M_CHANNEL: (f32, f32) = (0.1845, 0.7827);
const M_CHANNEL_D: f32 = 0.0263;
/// The right section, left to right: the BRIGHT and CRUNCH toggles, the jewel lamp, the STANDBY and POWER toggles.
const M_RIGHT_X: [f32; 5] = [0.6846, 0.7418, 0.7995, 0.8572, 0.9149];
const M_ROW_Y: f32 = 0.7830;
const M_TOGGLE_D: f32 = 0.0344;
const M_LAMP_D: f32 = 0.0385;
/// The names' row above the controls, and the NORMAL / OVERDRIVE headings' row under their knobs.
const M_LABEL_Y: f32 = 0.7030;
const M_GROUP_Y: f32 = 0.8693;
/// The head's width relative to the Onyx head's.
const M_WIDTH: f32 = 0.92;

fn myna_page(app: &mut App, p: &mut Painter, r: Rect) {
    const PRINT: Color = [16.0 / 255.0, 16.0 / 255.0, 18.0 / 255.0, 0.9];
    let (mw0, mh0) = app.tex_size("myna_head.png");
    let (cw0, ch0) = app.tex_size("amp_cab.png");
    let hw = stack_width(r, M_WIDTH, mh0 / mw0);
    let mw = hw * M_WIDTH;
    let head = Rect::new(r.x + (r.w - mw) / 2.0, r.y + 96.0, mw, mw * mh0 / mw0);
    let cw = hw * AMP_CAB_W;
    let cab = Rect::new(r.x + (r.w - cw) / 2.0, head.bottom() - head.h * 0.004, cw, cw * ch0 / cw0);
    let at = |f: (f32, f32)| (head.x + head.w * f.0, head.y + head.h * f.1);

    p.grad(r, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, "AMPLIFIER", 30.0, r.y + 20.0, rgb(246, 236, 216));
    p.text(Font::Regular, 9.0, "MOLTEN, based on the Soldano SLO-100: GAIN is the preamp drive, VOLUME and MASTER the level — flip the slot toggle for NORMAL or OVERDRIVE", 33.0, r.y + 52.0, rgba(226, 212, 190, 160));

    let u = mw / 1.6;
    let key = layout_key(r, 12);
    let (head_t, cab_t) = (app.tex("myna_head.png"), app.tex("amp_cab.png"));
    // the tubes glow while the power is on: they warm up and cool down over a moment (myna_head_off.png is the head
    // with them cold, from tools/myna_tubes_off.py; the lit head fades in over it)
    let on = app.audio.is_none() || app.audio_running();
    let target = if on { 1.0 } else { 0.0 };
    let now = std::time::Instant::now();
    let dt = now.duration_since(app.tube_at).as_secs_f32().min(0.1);
    app.tube_at = now;
    app.tube_glow = if app.tube_glow < 0.0 {
        target
    } else {
        // filaments take a little longer to come up than to fade
        let tau = if on { 0.8 } else { 0.5 };
        let g = app.tube_glow + (target - app.tube_glow) * (1.0 - (-dt / tau).exp());
        if (g - target).abs() < 0.003 { target } else { g }
    };
    let glow = app.tube_glow;
    p.shadow(
        2,
        key,
        [
            ShadowTerm { dx: u * 0.012, dy: u * 0.006, blur: u * 0.01, strength: 0.6 },
            ShadowTerm { dx: u * 0.07, dy: u * 0.035, blur: u * 0.05, strength: 0.5 },
            ShadowTerm { dx: u * 0.16, dy: u * 0.08, blur: u * 0.16, strength: 0.4 },
        ],
        |op| {
            op.image(cab_t, cab);
            op.image(head_t, head);
        },
        None,
    );
    p.image(cab_t, cab);
    if glow < 1.0 {
        p.image(app.tex("myna_head_off.png"), head);
    }
    if glow > 0.0 {
        p.image_tinted(head_t, head, [glow; 4]);
    }

    // printing on the panel: black on the silver, names above the controls, the channel headings under their knobs
    let lf = (mw / 155.0).clamp(6.0, 9.0);
    let row = |p: &mut Painter, x: f32, w: f32, y: f32, s: &str, pt: f32| {
        p.text_in(Font::ArialBold, pt, s, Rect::new(x - w / 2.0, y - pt, w, pt * 2.0), 0.5, 0.5, PRINT)
    };
    let label_y = head.y + head.h * M_LABEL_Y;
    let label = |p: &mut Painter, x: f32, s: &str| row(p, x, 120.0, label_y, s, lf);
    let group = |p: &mut Painter, a: usize, b: usize, s: &str| {
        let (x0, x1) = (head.x + head.w * M_KNOB_X[a] - mw * 0.012, head.x + head.w * M_KNOB_X[b] + mw * 0.012);
        let y = head.y + head.h * M_GROUP_Y;
        let tw = s.len() as f32 * lf * 0.95 + lf * 1.6;
        let mid = (x0 + x1) / 2.0;
        p.line(x0, y, mid - tw / 2.0, y, 1.1, PRINT);
        p.line(mid + tw / 2.0, y, x1, y, 1.1, PRINT);
        row(p, mid, tw, y, s, lf);
    };
    group(p, 0, 1, "NORMAL");
    group(p, 2, 3, "OVERDRIVE");

    // the printed scales, under the knobs and their shadows
    let tick_w = (mw * 0.0011).max(1.1);
    for i in 0..10 {
        let (sx, sy) = at((M_KNOB_X[i], M_KNOB_Y[i]));
        let r0 = mw * M_SCALE_R;
        for t in 0..11 {
            let a = (-150.0 + 30.0 * t as f32).to_radians();
            let len = mw * if t % 5 == 0 { M_TICK.1 } else { M_TICK.0 };
            let (sn, cs) = (a.sin(), -a.cos());
            p.line(sx + sn * r0, sy + cs * r0, sx + sn * (r0 + len), sy + cs * (r0 + len), tick_w, PRINT);
        }
    }

    // the render's knobs stay put; the white pointer turns on each
    let ring = |p: &mut Painter, c: (f32, f32), d: f32| p.ellipse_stroke(Rect::centered(c.0, c.1, d, d), 1.4, rgba(20, 20, 24, 150));
    let kd = mw * M_KNOB_TEX_D;
    for i in 0..10 {
        let c = at((M_KNOB_X[i], M_KNOB_Y[i]));
        p.image(app.tex(M_KNOB_IMG[i]), Rect::centered(c.0, c.1, kd, kd));
        let k = Knob::Myna(i);
        let v = app.params.knob(k).value();
        p.image_rotated(app.tex("myna_pointer.png"), Rect::centered(c.0, c.1, kd, kd), (-150.0 + 300.0 * v).to_radians());
        let hit = mw * M_KNOB_D;
        if hot(app, Hit::Knob(k)) {
            ring(p, c, hit * 1.08);
        }
        app.hits.push((Rect::centered(c.0, c.1, hit, hit).inflate(6.0, 6.0), Hit::Knob(k)));
        label(p, c.0, M_KNOB_NAMES[i]);
    }

    // NORMAL / OVERDRIVE: the slot toggle, up for NORMAL
    let od = app.params.channel.value() == spec::MYNA_OVERDRIVE;
    let c = at(M_CHANNEL);
    let d = mw * M_CHANNEL_D;
    p.image(app.tex(if od { "myna_channel_down.png" } else { "myna_channel_up.png" }), Rect::centered(c.0, c.1, d, d));
    // too narrow a gap for the names: short marks just above and below the slot
    row(p, c.0, 40.0, c.1 - d * 0.5 - lf * 0.45, "NRM", lf * 0.7);
    row(p, c.0, 40.0, c.1 + d * 0.5 + lf * 0.45, "OD", lf * 0.7);
    let to = if od { spec::MYNA_NORMAL } else { spec::MYNA_OVERDRIVE } as u8;
    if hot(app, Hit::Channel(to)) {
        ring(p, c, d * 1.0);
    }
    app.hits.push((Rect::centered(c.0, c.1, d * 0.9, d), Hit::Channel(to)));

    // the right section: BRIGHT, CRUNCH, the jewel, STANDBY (up = operate), POWER
    let td = mw * M_TOGGLE_D;
    let on = app.audio.is_none() || app.audio_running();
    let toggles: [(&str, bool, Option<Hit>); 4] = [
        // one BRIGHT toggle: it shows and flips the selected channel's
        ("BRIGHT", if od { app.params.myna_od_bright.value() } else { app.params.myna_bright.value() }, Some(Hit::MynaSwitch(0))),
        ("CRUNCH", app.params.myna_crunch.value(), Some(Hit::MynaSwitch(1))),
        ("STANDBY", !app.params.standby.value(), Some(Hit::Standby)),
        ("POWER", on, if app.audio.is_some() { Some(Hit::Power) } else { None }),
    ];
    for (j, (name, up, hit)) in toggles.into_iter().enumerate() {
        let c = at((M_RIGHT_X[if j < 2 { j } else { j + 1 }], M_ROW_Y));
        p.image(app.tex(if up { "myna_toggle_up.png" } else { "myna_toggle_down.png" }), Rect::centered(c.0, c.1, td, td));
        label(p, c.0, name);
        if let Some(h) = hit {
            if hot(app, h) {
                ring(p, c, td * 1.05);
            }
            app.hits.push((Rect::centered(c.0, c.1, td, td), h));
        }
    }

    // the jewel: lit (with a glow) while audio runs
    let c = at((M_RIGHT_X[2], M_ROW_Y));
    let d = mw * M_LAMP_D;
    if on {
        p.glow(Rect::centered(c.0, c.1, d * 2.0, d * 2.0), rgba(255, 40, 30, 110), rgba(255, 40, 30, 0), 0.2);
    }
    p.image(app.tex(if on { "myna_lamp_on.png" } else { "myna_lamp_off.png" }), Rect::centered(c.0, c.1, d, d));
    if app.audio.is_some() {
        app.hits.push((Rect::centered(c.0, c.1, d * 0.9, d * 0.9), Hit::Power));
    }
}

// ===================================================================== cab page

/// One cabinet graphic per speaker model, all cut from the same 4x12 render (tools/cut_cab.py) so they share one
/// pixel scale: the miked speaker's centre is in cab_412.png pixels of that image.
struct CabArt {
    img: &'static str,
    /// The speakers' centres, in the order `cab.SPEAKER` counts them.
    spk: &'static [(f32, f32)],
}
const SPK_412: &[(f32, f32)] = &[(968.0, 403.0), (363.0, 403.0), (965.0, 941.0), (363.0, 941.0)];
/// 4x12 V30, 2x12 Alnico, 1x12 Open, USER IR (shown as the 4x12), 4x12 Open and 2x12 V30. The first speaker is the top
/// right one where there are two columns, as in the concept.
const CAB_ART: [CabArt; 6] = [
    CabArt { img: "cab_412.png", spk: SPK_412 },
    CabArt { img: "cab_212.png", spk: &[(967.0, 403.0), (364.0, 403.0)] },
    CabArt { img: "cab_112.png", spk: &[(358.0, 391.0)] },
    CabArt { img: "cab_412.png", spk: SPK_412 },
    CabArt { img: "cab_412_closed.png", spk: SPK_412 },
    CabArt { img: "cab_212.png", spk: &[(967.0, 403.0), (364.0, 403.0)] },
];
/// Cone radius in those pixels, and the 4x12's width (which sets the scale).
const CAB_SPK_R: f32 = 181.6;
const CAB_412_W: f32 = 1332.0;
struct CabLayout {
    /// Where the 4x12 would stand: it sets the scale, and the smaller cabs stand centred on the same floor in it.
    slot: Rect,
    bx: Rect,
    panel: Rect,
    /// The centres of the speakers the two mics are on, and every speaker's.
    spk: [(f32, f32); 2],
    all: Vec<(f32, f32)>,
    spk_r: f32,
    img: &'static str,
}

fn cab_layout(app: &App, r: Rect) -> CabLayout {
    let (cw0, ch0) = app.tex_size("cab_412.png");
    let pw = 380.0;
    // room for the title above and the mic stand's feet and the mic readout below
    // and room between the cab and the panel for the mic stand
    let gap = 150.0;
    let h = (r.h - 170.0).min((r.w - pw - gap - 80.0) * ch0 / cw0).max(300.0);
    let w = h * cw0 / ch0;
    let total = w + gap + pw;
    let (x0, y0) = (r.x + (r.w - total) / 2.0, r.y + 96.0);
    let slot = Rect::new(x0, y0, w, h);
    let art = &CAB_ART[app.params.cab_model.value().clamp(0, 5) as usize];
    let k = w / CAB_412_W;
    let (aw, ah) = app.tex_size(art.img);
    let (bw, bh) = (aw * k, ah * k);
    let bx = Rect::new(slot.cx() - bw / 2.0, slot.bottom() - bh, bw, bh);
    let at: Vec<(f32, f32)> = art.spk.iter().map(|s| (bx.x + s.0 * k, bx.y + s.1 * k)).collect();
    CabLayout {
        slot,
        bx,
        panel: Rect::new(slot.right() + gap, y0, pw, h),
        spk: std::array::from_fn(|t| at[app.params.cab_speaker[t].value().max(0) as usize % at.len()]),
        all: at,
        spk_r: CAB_SPK_R * k,
        img: art.img,
    }
}

/// The knobs (`spec::CAB_KNOBS`) of the mic the panel is on: position, distance, angle.
pub fn mic_knobs(tab: u8) -> [usize; 3] {
    use spec::cab as c;
    if tab == 1 { [c::POS2, c::DISTANCE2, c::ANGLE2] } else { [c::POS, c::DISTANCE, c::ANGLE] }
}

/// Which side a mic stands on: MIC 1 the left, MIC 2 the right.
fn mic_side(tab: u8) -> f32 {
    if tab == 1 { 1.0 } else { -1.0 }
}

/// Mic position for a drag to `x`: the dust cap at the speaker's centre, out to the cone on the mic's own side.
pub fn mic_value(app: &App, x: f32) -> Option<f32> {
    let (body, sc) = dock::page_view(app);
    let (l, x) = (cab_layout(app, body), x / sc);
    let t = app.mic_tab & 1;
    Some(((x - l.spk[t as usize].0) * mic_side(t) / (l.spk_r * 0.92)).clamp(0.0, 1.0))
}

/// Pixels per centimetre in the mic and stand renders (tools/mics.py).
const MIC_PX: f32 = 27.0;

/// One mic as drawn: its render, where that goes, and where its stand's boom meets it.
struct MicView {
    img: &'static str,
    rect: Rect,
    head: (f32, f32),
    boom: (f32, f32),
    side: f32,
    /// Layout pixels per centimetre for the stand, and for the mic, which grows as it comes away from the cab.
    k: f32,
    scale: f32,
    cm: f32,
}

fn mic_view(app: &App, l: &CabLayout, t: u8) -> MicView {
    let v = |i: usize| app.params.cab[i].value();
    let kn = mic_knobs(t);
    let kind = if t == 0 { app.params.mic1.value() } else { app.params.mic2.value() - 1 }.clamp(0, 4) as usize;
    let turn = (spec::mic_deg(v(kn[2])) / 30.0).round().clamp(0.0, 2.0) as usize;
    let (side, cm) = (mic_side(t), spec::mic_cm(v(kn[1])));
    let art = &super::mic_art::MICS[kind][t as usize & 1][turn];
    let k = l.slot.w / 60.0;
    let scale = k * (1.0 + 0.28 * cm / 64.0);
    let s = l.spk[t as usize & 1];
    let head = (s.0 + side * v(kn[0]) * l.spk_r * 0.92, s.1);
    let u = scale / MIC_PX;
    let at = |p: (f32, f32)| (head.0 + (p.0 - art.head.0) * u, head.1 + (p.1 - art.head.1) * u);
    let o = at((0.0, 0.0));
    MicView { img: art.img, rect: Rect::new(o.0, o.1, art.size.0 * u, art.size.1 * u), head, boom: at(art.boom), side, k, scale, cm }
}

/// A length of the stand's satin black tube between two points: lines of light and shade along it, lit from the upper left.
fn stand_tube(op: &mut Painter, a: (f32, f32), b: (f32, f32), w: f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    // the side of the tube that faces the light
    let (mut nx, mut ny) = (-dy / len, dx / len);
    if nx * -0.8 + ny * -0.6 < 0.0 {
        (nx, ny) = (-nx, -ny);
    }
    let mut strip = |off: f32, width: f32, c: Color| {
        let (ox, oy) = (nx * off * w, ny * off * w);
        op.line(a.0 + ox, a.1 + oy, b.0 + ox, b.1 + oy, width * w, c);
    };
    strip(0.0, 1.0, rgb(13, 13, 15));
    strip(0.06, 0.74, rgb(25, 25, 28));
    strip(0.14, 0.46, rgb(40, 40, 44));
    strip(0.20, 0.24, rgb(74, 75, 80));
    strip(0.22, 0.09, rgb(128, 130, 136));
    strip(-0.40, 0.07, rgb(44, 45, 50));
}

/// The stand at the cab's side (tripod, pole, clutch and boom), then the mic on it.
fn draw_mic(app: &App, op: &mut Painter, l: &CabLayout, m: &MicView) {
    use super::mic_art::{BASE, JOINT};
    let edge = if m.side > 0.0 { l.bx.right() } else { l.bx.x };
    let s = l.slot.w / 666.0;
    let floor = l.bx.bottom() + 12.0 * s;
    let x = edge + m.side * 52.0 * s;
    // on the shorter cabs the clutch stays well above the floor
    let joint = (x, (m.boom.1 + 125.0 * s).min(floor - 120.0 * s));
    let put = |op: &mut Painter, art: &super::mic_art::Art, at: (f32, f32), k: f32| {
        let u = k / MIC_PX;
        op.image(app.tex(art.img), Rect::new(at.0 - art.head.0 * u, at.1 - art.head.1 * u, art.size.0 * u, art.size.1 * u));
    };
    let kb = m.k * 0.62;
    let top = floor - (BASE.boom.1 - BASE.head.1) * kb / MIC_PX;
    stand_tube(op, (x, top + 2.0), joint, 1.7 * kb);
    put(op, &BASE, (x, top), kb);
    // the boom runs on a little past the clutch
    let (dx, dy) = (joint.0 - m.boom.0, joint.1 - m.boom.1);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let end = (joint.0 + dx / len * 34.0 * s, joint.1 + dy / len * 34.0 * s);
    stand_tube(op, m.boom, end, 1.25 * m.k);
    put(op, &JOINT[(m.side > 0.0) as usize], joint, m.k * 0.9);
    op.image(app.tex(m.img), m.rect);
}

fn cab_page(app: &mut App, p: &mut Painter, r: Rect) {
    let l = cab_layout(app, r);
    let (bx, panel) = (l.bx, l.panel);
    let model = app.params.cab_model.value().clamp(0, 5) as u64;
    p.grad(r, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, "CABINET", 30.0, r.y + 20.0, rgb(246, 236, 216));
    if app.params.channel.value() == spec::ACOUSTIC {
        // an acoustic isn't played through a speaker: say so where it can't be missed
        p.text(Font::Semibold, 10.0, "FLUX is an acoustic guitar, so it skips the speaker cabinet: changing cabinets does nothing. Only the mics and room shape its sound.", 33.0, r.y + 52.0, rgb(255, 190, 110));
    } else {
        p.text(Font::Regular, 9.0, "Drag a mic from the dust cap out to the cone, or click a speaker to move the selected mic to it", 33.0, r.y + 52.0, rgba(226, 212, 190, 160));
    }

    // GPU soft shadows like the amp page: the cab on the slate, then the mic and its stand on the cab
    let u = l.slot.w / 1.6;
    let cab_t = app.tex(l.img);
    p.shadow(
        4,
        layout_key(r, 11 + (model << 4)),
        [
            ShadowTerm { dx: u * 0.012, dy: u * 0.006, blur: u * 0.01, strength: 0.6 },
            ShadowTerm { dx: u * 0.07, dy: u * 0.035, blur: u * 0.05, strength: 0.5 },
            ShadowTerm { dx: u * 0.16, dy: u * 0.08, blur: u * 0.16, strength: 0.4 },
        ],
        |op| op.image(cab_t, bx),
        None,
    );
    p.image(cab_t, bx);

    // a click on another speaker moves the mics to it
    if model != 3 {
        for (i, c) in l.all.iter().enumerate() {
            let r = Rect::centered(c.0, c.1, l.spk_r * 2.0, l.spk_r * 2.0);
            if l.all.len() > 1 && hot(app, Hit::Speaker(i as u8)) {
                p.ellipse_stroke(r, 2.0, with_alpha(ACCENT, 90));
            }
            app.hits.push((r, Hit::Speaker(i as u8)));
        }
    }

    // the mics, one from each side: drag one across its speaker from the dust cap (centre) out to the cone
    let two = app.params.mic2.value() > 0 && model != 3;
    let tab = app.mic_tab & 1;
    let mk = mic_knobs(tab);
    let shown: Vec<u8> = (0..2u8).filter(|&t| t == 0 || two).collect();
    let views: Vec<MicView> = shown.iter().map(|&t| mic_view(app, &l, t)).collect();
    for (&t, m) in shown.iter().zip(&views) {
        let mut key = layout_key(r, 12 + (model << 4) + ((t as u64) << 8));
        for v in [m.head.0, m.head.1, m.scale, m.rect.w] {
            key = (key ^ v.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        // the light comes from the upper left; the further off the grille, the longer and softer the shadow
        let d = m.k * (1.0 + 0.22 * m.cm);
        p.shadow(
            if t == 0 { 5 } else { 7 },
            key,
            [
                ShadowTerm { dx: d * 0.5, dy: d * 0.6, blur: d * 0.35, strength: 0.6 },
                ShadowTerm { dx: d * 1.1, dy: d * 1.4, blur: d * 1.0, strength: 0.5 },
                ShadowTerm { dx: d * 2.0, dy: d * 2.6, blur: d * 2.4, strength: 0.35 },
            ],
            |op| draw_mic(app, op, &l, m),
            None,
        );
        draw_mic(app, p, &l, m);
        app.hits.push((m.rect, Hit::Mic(t)));
    }
    // numbered marks by the capsules
    for (&t, m) in shown.iter().zip(&views) {
        let on = t == tab;
        let lit = hot(app, Hit::Mic(t)) || pressed(app, Hit::Mic(t));
        let c = Rect::centered(m.head.0 - m.side * m.k * 4.6, m.head.1 - m.k * 4.2, 19.0, 19.0);
        p.ellipse(c, if on { ACCENT } else { rgb(46, 46, 50) });
        p.ellipse_stroke(c, if lit { 2.0 } else { 1.0 }, if lit { rgb(255, 255, 255) } else { rgba(0, 0, 0, 160) });
        p.text_in(Font::Bold, 8.5, if t == 0 { "1" } else { "2" }, c, 0.5, 0.5, if on { rgb(20, 20, 22) } else { TEXT });
        app.hits.push((c, Hit::Mic(t)));
    }
    let describe = |t: u8| {
        let v = |i: usize| (spec::CAB_KNOBS[i].fmt)(app.params.cab[i].value());
        let kind = if t == 0 { app.params.mic1.value() } else { app.params.mic2.value() - 1 };
        let k = mic_knobs(t);
        format!("{} {} · {} · {}", spec::MICS[kind.clamp(0, 4) as usize].0, v(k[0]), v(k[1]), v(k[2]))
    };
    if !app.params.cab_on.value() && app.params.channel.value() != spec::ACOUSTIC {
        p.text(Font::Bold, 9.0, "THE CAB IS OFF: you are hearing the amp with no speaker. Press CAB ON.", 33.0, r.y + 70.0, WARN);
    }
    let lbl = if two { format!("1:  {}      2:  {}", describe(0), describe(1)) } else { format!("1:  {}", describe(0)) };
    p.text_in(Font::Bold, 8.5, &lbl, Rect::new(l.slot.x - 40.0, bx.bottom() + 40.0, l.slot.w + 80.0, 20.0), 0.5, 0.5, ACCENT);
    // control panel
    box_shadow(p, panel, 12.0, 140, 6.0, 10.0);
    p.grad(panel, 12.0, rgba(33, 33, 36, 235), rgba(16, 16, 19, 235));
    p.rrect_stroke(panel, 12.0, 1.0, with_alpha(ACCENT, 90));
    p.text(Font::Bold, 14.0, "CABINET", panel.x + 18.0, panel.y + 16.0, ACCENT);
    let acoustic = app.params.channel.value() == spec::ACOUSTIC;
    let note = if acoustic { "SPEAKER MODEL — bypassed on the acoustic channel" } else { "SPEAKER MODEL" };
    p.text(Font::Bold, 8.0, note, panel.x + 22.0, panel.y + 50.0, DIM);
    let cab_on = app.params.cab_on.value();
    switch(app, p, Rect::new(panel.right() - 104.0, panel.y + 16.0, 84.0, 28.0), "CAB ON", Hit::CabOn, cab_on, rgb(255, 160, 60));
    let model = app.params.cab_model.value();
    let cell = |k: usize, y: f32, h: f32| Rect::new(panel.x + 20.0 + (k % 3) as f32 * 115.0, panel.y + y + (k / 3) as f32 * (h + 6.0), 110.0, h);
    for (k, i) in [0u8, 4, 1, 2, 5].into_iter().enumerate() {
        button(app, p, cell(k, 70.0, 28.0), spec::CAB_MODELS[i as usize], Hit::CabModel(i), model == i as i32, 8.5);
    }
    // the user's own IR: LOAD IR… until one is loaded, then USER IR to switch to it (and, once on it, to load another)
    let loaded = app.shared.user_ir.lock().unwrap().is_some();
    button(app, p, cell(5, 70.0, 28.0), if loaded { "USER IR" } else { "LOAD IR…" }, Hit::LoadIr, loaded && model == 3, 8.5);
    let ir_name = app
        .shared
        .user_ir
        .lock()
        .unwrap()
        .as_ref()
        .map(|u| std::path::Path::new(&u.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default());
    if let Some(n) = ir_name {
        p.text_fit(Font::Regular, 8.0, &n, Rect::new(panel.x + 135.0, panel.y + 134.0, panel.w - 155.0, 14.0), 0.0, DIM);
    }

    // the mics: which one the controls below are for, its type, then its place
    p.text(Font::Bold, 8.0, "MICROPHONES", panel.x + 22.0, panel.y + 150.0, DIM);
    let blend = app.params.cab[spec::cab::BLEND].value();
    let share = |b: f32| format!("{:.0}%", 100.0 * b);
    let tabs = if two { [format!("MIC 1 · {}", share(1.0 - blend)), format!("MIC 2 · {}", share(blend))] } else { ["MIC 1".into(), "MIC 2 · OFF".into()] };
    for (t, name) in tabs.iter().enumerate() {
        button(app, p, cell(t, 168.0, 28.0), name, Hit::MicTab(t as u8), tab == t as u8, 8.5);
    }
    let flip = app.params.mic_phase.value();
    switch(app, p, cell(2, 168.0, 28.0), "FLIP PHASE", Hit::MicPhase, flip && two, rgb(255, 170, 70));
    let kind = if tab == 1 { app.params.mic2.value() } else { app.params.mic1.value() + 1 };
    let n = if tab == 1 { 6 } else { 5 };
    let w = (340.0 - 5.0 * (n - 1) as f32) / n as f32;
    for k in 0..n {
        let v = if tab == 1 { k as u8 } else { k as u8 + 1 };
        let name = if v == 0 { "OFF" } else { spec::MICS[v as usize - 1].0 };
        button(app, p, Rect::new(panel.x + 20.0 + k as f32 * (w + 5.0), panel.y + 202.0, w, 28.0), name, Hit::MicKind(v), kind == v as i32, 8.5);
    }
    let about = if kind > 0 { spec::MICS[(kind as usize - 1).min(4)].1 } else { "One mic on the cab" };
    p.text(Font::Regular, 8.5, about, panel.x + 22.0, panel.y + 237.0, DIM);

    let img = app.tex("knob_iron.png");
    let names = ["POSITION", "DISTANCE", "ANGLE", "MIC 2 BLEND", "LOW CUT", "HIGH CUT"];
    let knobs = [mk[0], mk[1], mk[2], spec::cab::BLEND, spec::cab::LOW_CUT, spec::cab::HIGH_CUT];
    // two rows, closer together in a small window
    let (top, bottom) = (panel.y + 262.0, panel.bottom() - 12.0);
    let row = ((bottom - top) / 2.0).min(112.0);
    let ks = (row - 34.0).clamp(34.0, 58.0);
    for (i, (&k, name)) in knobs.iter().zip(names).enumerate() {
        let cx = panel.x + 20.0 + 340.0 / 3.0 * ((i % 3) as f32 + 0.5);
        let cy = top + row * (i / 3) as f32 + 18.0 + ks / 2.0;
        let kr = Rect::centered(cx, cy, ks, ks);
        knob(app, p, kr, Knob::Cab(k), img, KnobLook { pointer_to: 0.44, ticks: Some(with_alpha(ACCENT, 150)), baked_shadow: false, pointer: ACCENT });
        p.text_in(Font::ArialBold, 7.5, name, Rect::new(kr.x - 30.0, kr.y - 22.0, kr.w + 60.0, 14.0), 0.5, 0.5, TEXT);
        let val = (spec::CAB_KNOBS[k].fmt)(app.params.cab[k].value());
        if row > 88.0 {
            p.text_in(Font::Regular, 8.0, &val, Rect::new(kr.x - 30.0, kr.bottom() + 5.0, kr.w + 60.0, 12.0), 0.5, 0.5, DIM);
        }
    }
}

// ===================================================================== graphic EQ page

/// The rack unit (eq_panel.png, cut from concepts/eq_AR_3_level.png by tools/cut_eq.py): width / height.
const EQ_ASPECT: f32 = 2.3309;
/// Inside the display's bezel, as fractions of the panel: x0, y0, x1, y1.
const EQ_GLASS: [f32; 4] = [0.0729, 0.1020, 0.9263, 0.4472];
/// The rows of values above the sliders and names below them, down the panel's height.
const EQ_VALUE_Y: f32 = 0.462;
const EQ_NAME_Y: f32 = 0.925;
/// Height of an EQ slider's thumb.
pub const FADER_THUMB_H: f32 = 20.0;
/// Height / width of eq_thumb.png.
const EQ_THUMB_ASPECT: f32 = 94.0 / 192.0;
/// The response display spans ±this many dB.
const EQ_VIEW_DB: f32 = 18.0;

fn eq_page(app: &mut App, p: &mut Painter, r: Rect) {
    const GLOW: Color = [1.0, 122.0 / 255.0, 22.0 / 255.0, 1.0];
    const CORE: Color = [1.0, 206.0 / 255.0, 112.0 / 255.0, 1.0];
    p.grad(r, 0.0, IRON_TOP, IRON_LOW);
    p.text(Font::Semibold, 15.0, "GRAPHIC EQ", 30.0, r.y + 20.0, rgb(246, 236, 216));
    p.text(Font::Regular, 9.0, "Nine octave bands after the cab, before the post effects — drag a slider (double-click = 0 dB, wheel = fine steps)", 33.0, r.y + 52.0, rgba(226, 212, 190, 160));

    let on = app.params.eq_on.value();
    let vals: Vec<f32> = app.params.eq.iter().map(|k| k.value()).collect();

    // the rack unit, as large as fits under the title
    let (top, bottom) = (r.y + 84.0, r.bottom() - 30.0);
    let mut uw = (r.w - 120.0).min(1300.0);
    if uw / EQ_ASPECT > bottom - top {
        uw = (bottom - top) * EQ_ASPECT;
    }
    let uh = uw / EQ_ASPECT;
    let unit = Rect::new(r.x + (r.w - uw) / 2.0, top + ((bottom - top - uh) / 2.0).max(0.0), uw, uh);
    let px = |f: f32| unit.x + f * uw;
    let py = |f: f32| unit.y + f * uh;
    let panel_t = app.tex("eq_panel.png");
    let thumb_t = app.tex("eq_thumb.png");
    let u = uw / 1.6;
    p.shadow(
        4,
        layout_key(r, 40),
        [
            ShadowTerm { dx: u * 0.008, dy: u * 0.012, blur: u * 0.01, strength: 0.6 },
            ShadowTerm { dx: u * 0.03, dy: u * 0.05, blur: u * 0.05, strength: 0.45 },
            ShadowTerm { dx: u * 0.06, dy: u * 0.1, blur: u * 0.14, strength: 0.35 },
        ],
        |op| op.image(panel_t, unit),
        None,
    );
    p.image(panel_t, unit);

    // EQ ON and FLAT, top right above the unit
    switch(app, p, Rect::new(unit.right() - 84.0, r.y + 22.0, 84.0, 28.0), "EQ ON", Hit::EqOn, on, rgb(255, 160, 60));
    button(app, p, Rect::new(unit.right() - 160.0, r.y + 22.0, 64.0, 28.0), "FLAT", Hit::EqFlat, false, 8.0);

    // response display on the glass: log frequency 20 Hz–20 kHz, ±18 dB
    let scr = Rect::new(px(EQ_GLASS[0]), py(EQ_GLASS[1]), (EQ_GLASS[2] - EQ_GLASS[0]) * uw, (EQ_GLASS[3] - EQ_GLASS[1]) * uh);
    let fx = |f: f64| scr.x + scr.w * ((f / 20.0).ln() / 1000f64.ln()) as f32;
    let dy = |d: f64| scr.cy() - (d as f32 / EQ_VIEW_DB) * (scr.h / 2.0 - 8.0);
    for d in [-12.0, -6.0, 0.0, 6.0, 12.0] {
        let y = dy(d);
        p.fill(Rect::new(scr.x + 4.0, y, scr.w - 8.0, 1.0), rgba(255, 170, 80, if d == 0.0 { 60 } else { 22 }));
        let lbl = if d == 0.0 { "0".to_string() } else { format!("{:+}", d) };
        p.text_in(Font::Regular, 6.5, &lbl, Rect::new(scr.x + 8.0, y - 10.0, 30.0, 10.0), 0.0, 1.0, rgba(255, 170, 80, 120));
    }
    for (i, f) in spec::EQ_FREQS.iter().enumerate() {
        let x = fx(*f);
        p.fill(Rect::new(x, scr.y + 4.0, 1.0, scr.h - 8.0), rgba(255, 170, 80, 20));
        p.text_in(Font::Regular, 6.5, spec::EQ_KNOBS[i].name, Rect::new(x - 20.0, scr.bottom() - 16.0, 40.0, 12.0), 0.5, 0.5, rgba(255, 170, 80, 120));
    }
    p.push_clip(scr.inflate(-3.0, -3.0));
    // at the running rate, so the top band's squeeze towards Nyquist shows as it sounds
    let fs = app.shared.sample_rate.load(Ordering::Relaxed) as f64;
    let fs = if fs > 0.0 { fs } else { 48000.0 };
    let n = 180;
    let resp = crate::dsp::eq::response(&vals, fs);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let f = 20.0 * 1000f64.powf(k as f64 / n as f64);
            (fx(f), dy(resp(f.min(0.499 * fs)).clamp(-40.0, 40.0)))
        })
        .collect();
    // a molten glow round a bright core
    let passes: &[(f32, Color)] = if on { &[(14.0, with_alpha(GLOW, 18)), (6.0, with_alpha(GLOW, 60)), (2.2, CORE)] } else { &[(2.0, with_alpha(DIM, 150))] };
    for &(w, c) in passes {
        for s in pts.windows(2) {
            p.line(s[0].0, s[0].1, s[1].0, s[1].1, w, c);
        }
    }
    p.pop_clip();
    if !on {
        p.text_in(Font::Bold, 8.0, "BYPASSED", Rect::new(scr.right() - 110.0, scr.y + 8.0, 100.0, 14.0), 1.0, 0.5, DIM);
    }

    // sliders: nine bands, a gap, then LEVEL
    let (left, right) = (unit.x + 64.0, unit.right() - 22.0);
    let sw = (right - left) / (spec::EQ_KNOBS.len() as f32 + 0.6);
    // the thumb's centre travels from just under the values to just over the names
    let (vy, ny) = (py(EQ_VALUE_Y), py(EQ_NAME_Y));
    let (y0, y1) = (vy + 28.0, ny - 12.0);
    let ty = |v: f32| y1 - v * (y1 - y0);
    for d in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
        let y = ty(0.5 + d / (2.0 * spec::EQ_RANGE_DB as f32));
        let lbl = if d == 0.0 { "0 dB".to_string() } else { format!("{:+}", d) };
        p.text_in(Font::ArialBold, 6.5, &lbl, Rect::new(left - 46.0, y - 6.0, 38.0, 12.0), 1.0, 0.5, DIM);
    }
    let fader_hot = |app: &App, k: Knob| hot(app, Hit::Fader(k)) || pressed(app, Hit::Fader(k));
    let mut caps: Vec<(Rect, f32, bool)> = Vec::with_capacity(spec::EQ_KNOBS.len());
    for i in 0..spec::EQ_KNOBS.len() {
        let k = Knob::Eq(i);
        let level = i == spec::EQ_BANDS;
        let cx = left + sw * (i as f32 + 0.5 + if level { 0.6 } else { 0.0 });
        let v = vals[i];
        if level {
            let sx = cx - sw * 0.8;
            p.fill(Rect::new(sx, y0 - 8.0, 1.0, y1 - y0 + 16.0), rgba(255, 255, 255, 30));
        }
        // scale ticks
        for t in 0..=8 {
            let y = y0 + (y1 - y0) * t as f32 / 8.0;
            let half = if t == 4 { sw * 0.34 } else if t % 2 == 0 { sw * 0.26 } else { sw * 0.18 };
            p.fill(Rect::new(cx - half, y, half * 2.0, 1.0), rgba(255, 255, 255, if t == 4 { 70 } else { 26 }));
        }
        // the slot, lit from 0 dB to the thumb
        let slot = Rect::new(cx - 3.0, y0 - 4.0, 6.0, y1 - y0 + 8.0);
        p.rrect(slot, 3.0, rgb(4, 4, 4));
        p.rrect_stroke(slot, 3.0, 1.0, rgba(255, 255, 255, 22));
        let (ym, yt) = (ty(0.5), ty(v));
        if on && (yt - ym).abs() > 0.5 {
            p.rrect(Rect::new(cx - 2.0, ym.min(yt), 4.0, (yt - ym).abs()), 2.0, with_alpha(GLOW, 200));
        }
        // the thumb
        let tw = (sw * 0.6).clamp(26.0, 46.0);
        let th = FADER_THUMB_H;
        // chrome cap (eq_thumb.png, from concepts/fader_td_F_2.png): drawn after the loop, over its soft shadow
        let iw = tw + 4.0;
        caps.push((Rect::centered(cx, yt, iw, iw * EQ_THUMB_ASPECT), tw, fader_hot(app, k)));
        // value above the slot, name below
        let val = (spec::EQ_KNOBS[i].fmt)(v);
        p.text_in(Font::Bold, 7.5, &val, Rect::new(cx - sw / 2.0, vy, sw, 14.0), 0.5, 0.5, if fader_hot(app, k) { ACCENT } else { TEXT });
        let name = if level { "LEVEL".to_string() } else { format!("{} Hz", spec::EQ_KNOBS[i].name.replace('K', "k")) };
        p.text_in(Font::ArialBold, 7.0, &name, Rect::new(cx - sw / 2.0, ny, sw, 12.0), 0.5, 0.5, if level { ACCENT } else { DIM });
        app.hits.push((Rect::new(cx - sw / 2.0, y0 - th / 2.0 - 2.0, sw, y1 - y0 + th + 4.0), Hit::Fader(k)));
        app.fader_tracks.push((k, Rect::new(cx - 1.0, y0, 2.0, y1 - y0)));
    }

    // GPU soft shadows like the pedal pages (light from the upper left), re-rendered when a fader moves
    let cw = caps.first().map_or(40.0, |c| c.1);
    let key = caps.iter().fold(layout_key(r, 50), |h, c| h.rotate_left(7) ^ (c.0.y * 4.0) as u64);
    let occ = caps.iter().map(|c| c.0).collect::<Vec<_>>();
    p.shadow(
        6,
        key,
        [
            ShadowTerm { dx: cw * 0.05, dy: cw * 0.025, blur: cw * 0.04, strength: 0.75 },
            ShadowTerm { dx: cw * 0.2, dy: cw * 0.1, blur: cw * 0.12, strength: 0.6 },
            ShadowTerm { dx: cw * 0.4, dy: cw * 0.2, blur: cw * 0.3, strength: 0.4 },
        ],
        |op| {
            for c in &occ {
                op.image(thumb_t, *c);
            }
        },
        None,
    );
    let s = if on { 1.0 } else { 0.6 };
    for (cap, tw, is_hot) in caps {
        p.image_tinted(thumb_t, cap, [s, s, s, 1.0]);
        if is_hot {
            p.rrect(Rect::new(cap.cx() - tw / 2.0 + 6.0, cap.bottom() + 1.0, tw - 12.0, 2.0), 1.0, ACCENT);
        }
    }
}

// ===================================================================== tuner

const STRINGS: [(&str, f64); 6] = [("E2", 40.0), ("A2", 45.0), ("D3", 50.0), ("G3", 55.0), ("B3", 59.0), ("E4", 64.0)];

const LED_GREEN: Color = [80.0 / 255.0, 1.0, 130.0 / 255.0, 1.0];
const LED_AMBER: Color = [1.0, 170.0 / 255.0, 40.0 / 255.0, 1.0];
const LED_RED: Color = [1.0, 60.0 / 255.0, 50.0 / 255.0, 1.0];
const LED_WHITE: Color = [235.0 / 255.0, 235.0 / 255.0, 225.0 / 255.0, 1.0];
const LED_GHOST: Color = [1.0, 1.0, 1.0, 14.0 / 255.0];

/// Meter colour for a cents offset.
fn led_col(c: f64) -> Color {
    let a = c.abs();
    if a <= 5.0 {
        LED_GREEN
    } else if a <= 25.0 {
        LED_AMBER
    } else {
        LED_RED
    }
}

/// One LED dot, with a soft halo when lit.
fn led_dot(p: &mut Painter, cx: f32, cy: f32, d: f32, col: Color, glow: bool) {
    if glow {
        p.glow(Rect::centered(cx, cy, d * 3.2, d * 3.2), with_alpha(col, 70), with_alpha(col, 0), 0.0);
    }
    p.ellipse(Rect::centered(cx, cy, d, d), col);
}

/// Width of `s` as an LED dot matrix `rows` cells tall, in cells × `pitch`.
fn led_text_w(s: &str, rows: u32, pitch: f32) -> f32 {
    text::dot_mask(Font::ArialBold, s, rows).w as f32 * pitch
}

/// Draws `s` as an LED dot matrix with its left edge at `x` and its baseline at `baseline` (px).
/// `glow` adds a halo per lit dot.
#[allow(clippy::too_many_arguments)]
fn led_text(p: &mut Painter, s: &str, x: f32, baseline: f32, rows: u32, pitch: f32, col: Color, glow: bool, fine: bool) {
    let m = text::dot_mask(Font::ArialBold, s, rows);
    let top = baseline - m.baseline as f32 * pitch;
    let glow = glow && col[3] > 0.5;
    // the smallest dots are drawn a touch fuller so they don't fade out
    let d = pitch * if fine { 0.9 } else { 0.85 };
    for y in 0..m.h {
        for xx in 0..m.w {
            if m.on(xx, y) {
                led_dot(p, x + (xx as f32 + 0.5) * pitch, top + (y as f32 + 0.5) * pitch, d, col, glow);
            }
        }
    }
}

/// The tuner is laid out in a fixed design space (the cent meter spans x 0..900, the readout starts at y 0)
/// and drawn at a fixed size, centred in the page.
struct TunerLayout {
    ox: f32,
    oy: f32,
    s: f32,
}

impl TunerLayout {
    // the block: glass bezel to the CLOSE button, in design units
    const LEFT: f32 = -74.0;
    const TOP: f32 = 38.0;
    const W: f32 = 1048.0;
    const H: f32 = 508.0;

    fn new(r: Rect) -> TunerLayout {
        // keep clear of the TUNER title at the top left
        let (top_pad, side_pad, bottom_pad) = (70.0, 30.0, 20.0);
        // fixed size, shrinking only if the page is ever too small to hold it
        let s = ((r.w - 2.0 * side_pad) / Self::W).min((r.h - top_pad - bottom_pad) / Self::H).clamp(0.4, 1.0);
        let ox = r.x + (r.w - Self::W * s) / 2.0 - Self::LEFT * s;
        let oy = (r.y + (r.h - Self::H * s) / 2.0).max(r.y + top_pad) - Self::TOP * s;
        TunerLayout { ox, oy, s }
    }
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.s
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.s
    }
    fn r(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x(x), self.y(y), w * self.s, h * self.s)
    }
    /// Text in design units: `x`/`base` are the left edge and baseline, `pitch` the design dot spacing.
    #[allow(clippy::too_many_arguments)]
    fn led(&self, p: &mut Painter, s: &str, x: f32, base: f32, rows: u32, pitch: f32, col: Color) {
        led_text(p, s, self.x(x), self.y(base), rows, pitch * self.s, col, pitch >= 2.5, pitch < 2.5);
    }
    /// `led` centred on `cx`.
    #[allow(clippy::too_many_arguments)]
    fn led_c(&self, p: &mut Painter, s: &str, cx: f32, base: f32, rows: u32, pitch: f32, col: Color) {
        self.led(p, s, cx - led_text_w(s, rows, pitch) / 2.0, base, rows, pitch, col);
    }
}

fn tuner(app: &mut App, p: &mut Painter, r: Rect, dt: f64) {
    p.fill(r, rgb(9, 9, 9));
    p.text(Font::Bold, 15.0, "TUNER", 28.0, r.y + 18.0, with_alpha(ACCENT, 220));
    p.text(Font::Regular, 9.0, "Play a single string and let it ring.  T or Esc closes the tuner.", 31.0, r.y + 48.0, rgba(230, 220, 200, 160));

    let l = TunerLayout::new(r);
    let s = l.s;
    let (mw, cx) = (900.0, 450.0);
    let (my, strobe_y) = (254.0, 346.0);

    // glossy glass screen behind the readout, meter and strobe
    let screen = l.r(-68.0, 44.0, 1036.0, 356.0);
    box_shadow(p, Rect::new(screen.x, screen.y + 8.0 * s, screen.w, screen.h), 16.0 * s, 120, 0.0, 6.0 * s);
    for (k, c) in [rgb(30, 30, 33), rgb(150, 150, 155), rgb(70, 70, 74), rgb(20, 20, 22)].into_iter().enumerate() {
        let i = k as f32 * 1.5 * s;
        p.rrect_stroke(screen.inflate(6.0 * s - i, 6.0 * s - i), 16.0 * s - i, 2.0 * s, c);
    }
    p.image_rounded(app.tex("tuner_glass.jpg"), screen, [0.0, 0.0, 1.0, 1.0], 12.0 * s);

    let sig = app.tuner.has_signal;
    let (note, oct, cents) = if sig { app.tuner.describe(app.tuner.frequency) } else { ("-", 0, 0.0) };
    let ac = cents.abs();
    let col = if !sig { rgb(120, 120, 120) } else if ac < 3.0 { LED_GREEN } else if ac < 15.0 { LED_AMBER } else { LED_RED };

    // note: big dot-matrix letter with the octave beside it
    let nw = led_text_w(note, 30, 3.0);
    let nx = cx - nw / 2.0;
    if sig {
        p.glow(l.r(cx - 130.0, 34.0, 260.0, 160.0), with_alpha(col, 34), with_alpha(col, 0), 0.0);
    }
    l.led(p, note, nx, 156.0, 30, 3.0, col);
    if sig {
        l.led(p, &oct.to_string(), nx + nw + 8.0, 156.0, 16, 2.5, col);
    }

    // frequency and cents
    if sig {
        let hz = format!("{:.2} HZ", app.tuner.frequency);
        let ct = format!("{}{:.1} ¢", if cents >= 0.0 { "+" } else { "" }, cents);
        let (w1, w2) = (led_text_w(&hz, 12, 1.875), led_text_w(&ct, 12, 1.875));
        let x0 = cx - (w1 + 30.0 + w2) / 2.0;
        l.led(p, &hz, x0, 198.0, 12, 1.875, LED_WHITE);
        l.led(p, &ct, x0 + w1 + 30.0, 198.0, 12, 1.875, col);
    } else {
        l.led_c(p, "WAITING FOR A NOTE", cx, 198.0, 12, 1.875, rgb(150, 150, 150));
    }

    // nearest standard-tuning string
    let midi = if sig { 69.0 + 12.0 * (app.tuner.frequency / app.tuner.reference_a).log2() } else { -100.0 };
    let mut nearest = None;
    let mut best = 1.5;
    for (i, (_, m)) in STRINGS.iter().enumerate() {
        if (midi - m).abs() < best {
            best = (midi - m).abs();
            nearest = Some(i);
        }
    }
    for (i, (name, _)) in STRINGS.iter().enumerate() {
        let bx = cx - 174.0 + i as f32 * 58.0 + 4.0;
        let b = l.r(bx, 208.0, 50.0, 24.0);
        let on = nearest == Some(i);
        if on {
            p.glow(b.inflate(10.0 * s, 10.0 * s), with_alpha(col, 40), with_alpha(col, 0), 0.4);
        }
        p.rrect_stroke(b, 5.0 * s, 2.0 * s, if on { with_alpha(col, 230) } else { rgba(255, 255, 255, 40) });
        l.led_c(p, name, bx + 25.0, 228.0, 11, 1.5, if on { col } else { rgb(150, 150, 150) });
    }

    // cent meter: 41 LED bars; the needle lights one bar and the trail back to centre glows faintly
    let target = if sig { cents.clamp(-50.0, 50.0) } else { 0.0 };
    app.needle += (target - app.needle) * (1.0 - (-dt * 12.0).exp());
    for k in 0..41 {
        let c = -50.0 + k as f64 * 2.5;
        let x = k as f32 * (mw / 40.0);
        let tall = if k % 10 == 0 { 44.0 } else if k == 20 { 36.0 } else { 30.0 };
        let bar = l.r(x - 7.0, my + 44.0 - tall, 14.0, tall);
        let n = app.needle;
        let lit = sig && (c - n).abs() <= 1.3;
        let trail = sig && ((c > 0.0 && c <= n) || (c < 0.0 && c >= n));
        let sc = led_col(c);
        if lit {
            p.glow(bar.inflate(14.0 * s, 14.0 * s), with_alpha(sc, 90), with_alpha(sc, 0), 0.3);
            p.rrect(bar, 3.0 * s, sc);
        } else if k == 20 {
            p.rrect(bar, 3.0 * s, with_alpha(LED_GREEN, 70));
        } else if trail {
            p.rrect(bar, 3.0 * s, with_alpha(sc, 85));
        } else {
            p.rrect(bar, 3.0 * s, rgba(255, 255, 255, 16));
        }
    }
    for (c, lab) in [(-50.0, "-50"), (-25.0, "-25"), (0.0, "0"), (25.0, "+25"), (50.0, "+50")] {
        l.led_c(p, lab, (c + 50.0) / 100.0 * mw, my + 68.0, 11, 1.5, rgb(170, 170, 165));
    }
    let grey = rgb(90, 90, 90);
    l.led_c(p, "b", -46.0, my + 40.0, 19, 1.875, if sig && cents < -3.0 { LED_AMBER } else { grey });
    l.led_c(p, "#", mw + 46.0, my + 40.0, 19, 1.875, if sig && cents > 3.0 { LED_AMBER } else { grey });

    // strobe: two rows of LED dots; blocks drift left when flat, right when sharp, stand still in tune
    if sig {
        app.strobe_phase += cents * 2.2 * dt;
    }
    let shift = (app.strobe_phase * 2.0).floor() as i64;
    for row in 0..2i64 {
        for k in 0..=90i64 {
            let on = sig && (k - shift + row * 3).rem_euclid(8) < 4;
            led_dot(p, l.x(k as f32 * 10.0), l.y(strobe_y + 4.0 + row as f32 * 14.0), 7.0 * s, if on { with_alpha(col, 230) } else { LED_GHOST }, on);
        }
    }

    // gloss: the glass sheen added back over the LEDs (tint alpha 0 = additive), so the light sits under the glass
    p.image_rounded_tinted(app.tex("tuner_sheen.jpg"), screen, 12.0 * s, [1.0, 1.0, 1.0, 0.0]);

    let by = 460.0;
    button(app, p, l.r(cx - 150.0, by, 34.0, 32.0), "◀", Hit::RefDown, false, 8.5 * s);
    let ra = format!("A4 = {:.0} Hz", app.tuner.reference_a);
    p.text_in(Font::Bold, 10.0 * s, &ra, l.r(cx - 110.0, by, 160.0, 32.0), 0.5, 0.5, TEXT);
    button(app, p, l.r(cx + 56.0, by, 34.0, 32.0), "▶", Hit::RefUp, false, 8.5 * s);
    let mute = app.shared.tuner.mute_output.load(Ordering::Relaxed);
    switch_scaled(app, p, l.r(cx + 110.0, by + 2.0, 140.0, 28.0), "MUTE OUTPUT", Hit::TunerMute, mute, rgb(255, 80, 60), s);
    button(app, p, l.r(cx - 60.0, by + 52.0, 120.0, 34.0), "CLOSE TUNER", Hit::TunerClose, false, 8.5 * s);
}

// ===================================================================== overlays

fn preset_menu(app: &mut App, p: &mut Painter) {
    let Some(menu) = &app.menu else { return };
    let (w, h) = app.size();
    let cx = (270.0 + w - 300.0) / 2.0 - 40.0;
    let row = 26.0;
    let is_user = presets::user_names().contains(&app.preset_name);
    let max_rows = (((h - 60.0) / row) as usize).max(4);
    let shown: Vec<(usize, String)> = menu.items.iter().cloned().enumerate().skip(menu.scroll).take(max_rows).collect();
    let user_from = menu.user_from;
    let headers = 1 + (user_from < menu.items.len() && menu.scroll <= user_from) as usize;
    let extra = if is_user { row + 6.0 } else { 0.0 };
    let r = Rect::new(cx - 152.0, 52.0, 304.0, (shown.len() + headers) as f32 * row + 8.0 + extra);
    p.rrect(Rect::new(r.x + 4.0, r.y + 6.0, r.w, r.h), 8.0, rgba(0, 0, 0, 120));
    p.rrect(r, 8.0, rgb(27, 27, 30));
    p.rrect_stroke(r, 8.0, 1.0, rgb(71, 71, 74));
    app.hits.push((r, Hit::Block));
    let mut y = r.y + 4.0;
    if menu.scroll == 0 {
        p.text_in(Font::Bold, 8.0, "FACTORY", Rect::new(r.x + 12.0, y, r.w, row), 0.0, 0.5, ACCENT);
        y += row;
    }
    for (i, name) in shown {
        if i == user_from {
            p.fill(Rect::new(r.x + 8.0, y + 2.0, r.w - 16.0, 1.0), rgb(63, 63, 66));
            p.text_in(Font::Bold, 8.0, "USER", Rect::new(r.x + 12.0, y, r.w, row), 0.0, 0.5, ACCENT);
            y += row;
        }
        let ir = Rect::new(r.x + 4.0, y, r.w - 8.0, row);
        if hot(app, Hit::MenuItem(i)) {
            p.rrect(ir, 4.0, rgb(58, 58, 61));
        }
        if name == app.preset_name {
            p.text_in(Font::Bold, 9.5, "✓", Rect::new(ir.x + 6.0, y, 20.0, row), 0.0, 0.5, ACCENT);
        }
        p.text_in(Font::Regular, 9.5, &name, Rect::new(ir.x + 28.0, y, ir.w - 30.0, row), 0.0, 0.5, TEXT);
        app.hits.push((ir, Hit::MenuItem(i)));
        y += row;
    }
    if is_user {
        p.fill(Rect::new(r.x + 8.0, y + 3.0, r.w - 16.0, 1.0), rgb(63, 63, 66));
        let dr = Rect::new(r.x + 4.0, y + 6.0, r.w - 8.0, row);
        if hot(app, Hit::MenuDelete) {
            p.rrect(dr, 4.0, rgb(70, 40, 36));
        }
        let label = format!("Delete \"{}\"", app.preset_name);
        p.text_in(Font::Regular, 9.5, &label, Rect::new(dr.x + 28.0, dr.y, dr.w - 30.0, row), 0.0, 0.5, rgb(240, 140, 120));
        app.hits.push((dr, Hit::MenuDelete));
    }
}

fn dialog(app: &mut App, p: &mut Painter, w: f32, h: f32) {
    let Some(d) = &app.dialog else { return };
    let text = d.text.clone();
    let cursor = d.cursor.min(text.len());
    p.fill(Rect::new(0.0, 0.0, w, h), rgba(0, 0, 0, 140));
    app.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Block));
    let r = Rect::centered(w / 2.0, h / 2.0, 420.0, 170.0);
    p.rrect(r, 10.0, rgb(24, 21, 19));
    p.rrect_stroke(r, 10.0, 1.0, with_alpha(ACCENT, 140));
    p.text(Font::Bold, 12.0, "Save Preset", r.x + 22.0, r.y + 18.0, ACCENT);
    let field = Rect::new(r.x + 22.0, r.y + 56.0, r.w - 44.0, 34.0);
    p.rrect(field, 5.0, rgb(37, 37, 40));
    p.rrect_stroke(field, 5.0, 1.0, rgb(79, 79, 82));
    p.text_in(Font::Regular, 10.5, &text, Rect::new(field.x + 10.0, field.y, field.w - 20.0, field.h), 0.0, 0.5, TEXT);
    let blink_on = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 1000 < 500).unwrap_or(true);
    if blink_on {
        let lm = text::line_metrics(Font::Regular, 10.5);
        let cx = field.x + 10.0 + text::measure(Font::Regular, 10.5, &text[..cursor]);
        let ch = lm.height();
        p.fill(Rect::new(cx.round(), field.y + (field.h - ch) / 2.0, 1.0, ch), TEXT);
    }
    button(app, p, Rect::new(r.right() - 22.0 - 110.0, r.bottom() - 52.0, 110.0, 32.0), "SAVE", Hit::DialogOk, true, 9.0);
    button(app, p, Rect::new(r.right() - 22.0 - 230.0, r.bottom() - 52.0, 110.0, 32.0), "CANCEL", Hit::DialogCancel, false, 9.0);
}

// ===================================================================== audio settings (standalone)

/// A "◀ value ▶" selector row.
fn selector(app: &mut App, p: &mut Painter, label: &str, value: &str, y: f32, r: Rect, f: Field) {
    p.text_in(Font::Bold, 8.0, label, Rect::new(r.x + 24.0, y, 150.0, 32.0), 0.0, 0.5, DIM);
    let x0 = r.x + 170.0;
    let w = r.right() - 24.0 - x0;
    button(app, p, Rect::new(x0, y, 32.0, 32.0), "◀", Hit::Cycle(f, -1), false, 8.5);
    let vr = Rect::new(x0 + 38.0, y, w - 76.0, 32.0);
    p.rrect(vr, 5.0, rgb(27, 27, 30));
    p.rrect_stroke(vr, 5.0, 1.0, rgb(73, 73, 76));
    p.text_fit(Font::Semibold, 9.5, value, vr.inflate(-10.0, 0.0), 0.5, TEXT);
    button(app, p, Rect::new(x0 + w - 32.0, y, 32.0, 32.0), "▶", Hit::Cycle(f, 1), false, 8.5);
}

fn audio_settings(app: &mut App, p: &mut Painter, w: f32, h: f32) {
    use crate::standalone::Driver;
    let Some(a) = &app.audio else { return };
    let Some(pend) = a.pending.clone() else { return };
    let (devices, asio_inputs, running, status) = (a.devices.clone(), a.asio_inputs.clone(), a.host.running(), a.error.clone().unwrap_or_else(|| a.host.status()));

    p.fill(Rect::new(0.0, 0.0, w, h), rgba(0, 0, 0, 150));
    app.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Block));
    let r = Rect::centered(w / 2.0, h / 2.0, 600.0, 500.0);
    p.rrect(Rect::new(r.x + 6.0, r.y + 10.0, r.w, r.h), 12.0, rgba(0, 0, 0, 120));
    p.grad(r, 12.0, rgb(33, 33, 36), rgb(18, 18, 21));
    p.rrect_stroke(r, 12.0, 1.0, with_alpha(ACCENT, 140));
    p.text(Font::Bold, 14.0, "AUDIO SETTINGS", r.x + 24.0, r.y + 18.0, ACCENT);

    let mut y = r.y + 64.0;
    p.text_in(Font::Bold, 8.0, "DRIVER", Rect::new(r.x + 24.0, y, 150.0, 32.0), 0.0, 0.5, DIM);
    let drivers = Driver::AVAILABLE;
    let cur = drivers.iter().position(|d| *d == pend.driver);
    let n = drivers.len() as f32;
    let bw = (r.right() - 24.0 - (r.x + 170.0) - 8.0 * (n - 1.0)) / n;
    for (i, d) in drivers.iter().enumerate() {
        button(app, p, Rect::new(r.x + 170.0 + i as f32 * (bw + 8.0), y, bw, 32.0), d.label(), Hit::SetDriver(i as u8), cur == Some(i), 8.5);
    }
    y += 52.0;

    let hint;
    match pend.driver {
        Driver::Asio => {
            let drv = if devices.asio.is_empty() { "no ASIO drivers installed".to_string() } else { pend.asio_driver.clone() };
            selector(app, p, "ASIO DRIVER", &drv, y, r, Field::AsioDriver);
            y += 44.0;
            let ch = asio_inputs.get(pend.input_channel).cloned().unwrap_or_else(|| format!("Input {}", pend.input_channel + 1));
            selector(app, p, "INPUT CHANNEL", &ch, y, r, Field::AsioInput);
            y += 52.0;
            let can_panel = running && a_driver_is(app, Driver::Asio, &pend.asio_driver);
            let pr = Rect::new(r.x + 170.0, y, 200.0, 32.0);
            button(app, p, pr, "ASIO CONTROL PANEL…", if can_panel { Hit::AsioPanel } else { Hit::Block }, false, 8.5);
            if !can_panel {
                p.rrect(pr, 5.0, rgba(20, 18, 16, 170)); // disabled until this driver is running
            }
            hint = if can_panel {
                "Buffer size and sample rate are set in the driver's control panel; the rig restarts itself when they change."
            } else {
                "Apply to start this driver; its control panel (buffer size, sample rate) opens once it is running."
            };
        }
        Driver::Wasapi | Driver::CoreAudio | Driver::Alsa => {
            let inp = if pend.input_device.is_empty() { "Default input".to_string() } else { pend.input_device.clone() };
            selector(app, p, "INPUT DEVICE", &inp, y, r, Field::DeviceIn);
            y += 44.0;
            selector(app, p, "INPUT CHANNEL", &format!("Input {}", pend.input_channel + 1), y, r, Field::DeviceChannel);
            y += 44.0;
            let out = if pend.output_device.is_empty() { "Default output".to_string() } else { pend.output_device.clone() };
            selector(app, p, "OUTPUT DEVICE", &out, y, r, Field::DeviceOut);
            hint = match pend.driver {
                Driver::CoreAudio => "Set your interface's sample rate in Audio MIDI Setup: input and output must run at the same rate. Use the same interface for both for the lowest latency.",
                Driver::Alsa => "Pick your interface's own (hw) device for both for the lowest latency. JACK, or PipeWire's JACK support, shares the interface with other apps.",
                _ => "Windows shared mode: input and output must run at the same sample rate. ASIO gives much lower latency if your interface has a driver.",
            };
        }
        Driver::Jack => {
            selector(app, p, "INPUT CHANNEL", &format!("Input {}", pend.input_channel + 1), y, r, Field::DeviceChannel);
            hint = "A smaller buffer means less delay; go up a step if it crackles. The system has the last word: what it really runs at is shown at the top right.";
        }
        Driver::DiFile => {
            p.text_in(Font::Bold, 8.0, "DI RECORDING", Rect::new(r.x + 24.0, y, 150.0, 32.0), 0.0, 0.5, DIM);
            button(app, p, Rect::new(r.x + 170.0, y, 110.0, 32.0), "CHOOSE…", Hit::ChooseDi, false, 8.5);
            let name = if pend.di_file.is_empty() {
                "no file chosen".to_string()
            } else {
                std::path::Path::new(&pend.di_file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
            };
            p.text_fit(Font::Regular, 9.0, &name, Rect::new(r.x + 290.0, y, r.right() - 24.0 - (r.x + 290.0), 32.0), 0.0, TEXT);
            y += 44.0;
            let out = if pend.output_device.is_empty() { "Default output".to_string() } else { pend.output_device.clone() };
            selector(app, p, "OUTPUT DEVICE", &out, y, r, Field::DeviceOut);
            hint = "Plays a dry DI recording (.wav) through the rig in a loop: dial in tones without a guitar.";
        }
    }

    if matches!(pend.driver, Driver::Jack | Driver::Alsa) {
        y += 44.0;
        let ms = pend.buffer as f32 / pend.rate.max(1) as f32 * 1000.0;
        selector(app, p, "BUFFER SIZE", &format!("{} samples  ({ms:.1} ms)", pend.buffer), y, r, Field::Buffer);
        y += 44.0;
        selector(app, p, "SAMPLE RATE", &format!("{} kHz", pend.rate as f32 / 1000.0), y, r, Field::Rate);
        y += 44.0;
        let o = pend.rec_offset;
        let t = if o == 0 { "automatic".to_string() } else { format!("automatic, then {} ms {}", o.abs(), if o > 0 { "earlier" } else { "later" }) };
        selector(app, p, "RECORDED TAKES", &t, y, r, Field::RecOffset);
    }

    // hint, wrapped over two lines at a word boundary
    let hr = Rect::new(r.x + 24.0, r.bottom() - 122.0, r.w - 48.0, 34.0);
    let (a1, a2) = wrap2(hint, hr.w);
    p.text(Font::Regular, 8.5, &a1, hr.x, hr.y, DIM);
    p.text(Font::Regular, 8.5, &a2, hr.x, hr.y + 16.0, DIM);
    // credits, left of the buttons
    let cw = r.w - 48.0 - 280.0;
    p.text_fit(Font::Semibold, 8.5, concat!("Tube Foundry ", env!("CARGO_PKG_VERSION"), " by Ray-Ray Lalonde"), Rect::new(r.x + 24.0, r.bottom() - 60.0, cw, 16.0), 0.0, TEXT);
    p.text_fit(Font::Regular, 7.5, "artificialroots.com. A fork of Jwala by gvrocksnow", Rect::new(r.x + 24.0, r.bottom() - 43.0, cw, 14.0), 0.0, DIM);
    p.text_fit(Font::Regular, 7.5, "Thanks to the Jwala team; not affiliated. GPL-3.0", Rect::new(r.x + 24.0, r.bottom() - 28.0, cw, 14.0), 0.0, DIM);
    let col = if running { rgb(120, 220, 140) } else { rgb(230, 120, 90) };
    p.text_fit(Font::Semibold, 8.5, &status, Rect::new(r.x + 24.0, r.bottom() - 82.0, r.w - 48.0, 20.0), 0.0, col);
    button(app, p, Rect::new(r.right() - 24.0 - 150.0, r.bottom() - 52.0, 150.0, 34.0), "APPLY & START", Hit::ApplyAudio, true, 9.0);
    button(app, p, Rect::new(r.right() - 24.0 - 270.0, r.bottom() - 52.0, 110.0, 34.0), "CANCEL", Hit::CloseSettings, false, 9.0);
}

fn a_driver_is(app: &App, d: crate::standalone::Driver, asio: &str) -> bool {
    app.audio.as_ref().is_some_and(|a| a.settings.driver == d && a.settings.asio_driver == asio)
}

fn wrap2(s: &str, width: f32) -> (String, String) {
    let mut first = String::new();
    let mut words = s.split(' ').peekable();
    while let Some(w) = words.peek() {
        let trial = if first.is_empty() { w.to_string() } else { format!("{first} {w}") };
        if text::measure(Font::Regular, 8.5, &trial) > width {
            break;
        }
        first = trial;
        words.next();
    }
    (first, words.collect::<Vec<_>>().join(" "))
}
