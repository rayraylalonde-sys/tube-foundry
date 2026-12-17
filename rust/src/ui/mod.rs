//! GPU editor: a baseview window (parented by the host, or by nih-plug's standalone wrapper)
//! rendered with wgpu. Immediate mode: every frame draws the whole UI and records hit regions;
//! input is matched against the regions of the previous frame.

mod assets;
mod cpu;
mod dock;
mod gpu;
mod mic_art;
mod pages;
mod painter;
mod renderer;
mod text;

use crate::dsp::tuner::Tuner;
use crate::params::{Knob, TubeParams, EDITOR_MIN};
use crate::plugin::Shared;
use crate::presets;
use atomic_float::AtomicF32;
use baseview::{Event, EventStatus, MouseButton, MouseEvent, Window, WindowEvent, WindowHandler, WindowOpenOptions, WindowScalePolicy};
use nih_plug::prelude::*;
use painter::{Painter, Rect};
use raw_window_handle::{HasRawDisplayHandle, HasRawWindowHandle, RawWindowHandle};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub fn create_editor(params: Arc<TubeParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    Some(Box::new(TubeEditor { params, shared, scale: Arc::new(AtomicF32::new(0.0)) }))
}

struct TubeEditor {
    params: Arc<TubeParams>,
    shared: Arc<Shared>,
    /// Scale factor set by the host; 0 = ask the system.
    scale: Arc<AtomicF32>,
}

struct Handle(baseview::WindowHandle);
// SAFETY: the handle is only used to close the window, which baseview supports from any thread.
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        self.0.close();
    }
}

struct Parent(ParentWindowHandle);
unsafe impl HasRawWindowHandle for Parent {
    fn raw_window_handle(&self) -> RawWindowHandle {
        self.0.raw_window_handle()
    }
}

impl Editor for TubeEditor {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn std::any::Any + Send> {
        // decode the images while the renderer sets up the GPU (the renderer waits for them if they aren't done)
        std::thread::spawn(|| {
            assets::images();
        });
        let (w, h) = self.params.persisted.read().unwrap().editor_size;
        let host_scale = self.scale.load(Ordering::Relaxed);
        let (params, shared) = (self.params.clone(), self.shared.clone());
        let handle = Window::open_parented(
            &Parent(parent),
            WindowOpenOptions {
                title: "Tube Foundry".into(),
                size: baseview::Size::new(w as f64, h as f64),
                scale: if host_scale > 0.0 { WindowScalePolicy::ScaleFactor(host_scale as f64) } else { WindowScalePolicy::SystemScaleFactor },
                gl_config: None,
            },
            move |window: &mut Window| App::new(window, params, shared, context, (w, h), if host_scale > 0.0 { host_scale } else { 1.0 }),
        );
        Box::new(Handle(handle))
    }

    fn size(&self) -> (u32, u32) {
        self.params.persisted.read().unwrap().editor_size
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.scale.store(factor, Ordering::Relaxed);
        true
    }

    fn param_value_changed(&self, _id: &str, _normalized_value: f32) {}
    fn param_modulation_changed(&self, _id: &str, _modulation_offset: f32) {}
    fn param_values_changed(&self) {}
}

/// Something clickable, recorded while drawing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    /// The input meter: clicking it clears the overload light.
    MeterIn,
    /// The recorder's dock.
    Rec(dock::Rec),
    Knob(Knob),
    /// A graphic EQ slider (its track is in `App::fader_tracks`).
    Fader(Knob),
    EqOn,
    EqFlat,
    /// Bypass footswitch: (post page?, effect index).
    Stomp(bool, usize),
    Tap,
    Tab(usize),
    PresetPrev,
    PresetNext,
    PresetMenu,
    Save,
    Tuner,
    Channel(u8),
    /// A head in the amp page's HEAD dropdown (`spec::HEAD_*`).
    AmpModel(u8),
    /// Opens/closes the amp page's HEAD dropdown.
    HeadMenu,
    Bright,
    KBright,
    /// The KESTREL K-800's STANDBY toggle.
    Standby,
    /// The MYNA's BRIGHT (0) and CRUNCH (1) toggles.
    MynaSwitch(u8),
    /// The WREN (acoustic channel)'s DECAY switch.
    Decay,
    /// The wah's TAP switch.
    WahTap,
    CabOn,
    CabModel(u8),
    /// A speaker, for the panel's mic to go on; which mic the panel edits; that mic's type (0 = off, else type + 1); MIC 2's polarity.
    Speaker(u8),
    MicTab(u8),
    MicKind(u8),
    MicPhase,
    LoadIr,
    /// The mic itself, 0 or 1.
    Mic(u8),
    RefDown,
    RefUp,
    TunerMute,
    TunerClose,
    MenuItem(usize),
    MenuDelete,
    /// Swallows clicks (menu/dialog backgrounds).
    Block,
    DialogOk,
    DialogCancel,
    Resize,
    /// Standalone only: audio on/off, settings page and its controls.
    Power,
    Gear,
    SetDriver(u8),
    Cycle(Field, i8),
    AsioPanel,
    ChooseDi,
    ApplyAudio,
    CloseSettings,
    /// Standalone only: self-update (settings page row and the "new version" banner).
    ToggleAutoUpdate,
    CheckUpdate,
    InstallUpdate,
    SkipUpdate,
    LaterUpdate,
}

/// A cycling selector on the audio settings page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    AsioDriver,
    AsioInput,
    DeviceIn,
    DeviceChannel,
    DeviceOut,
    Buffer,
    Rate,
    RecOffset,
}

/// The standalone's audio host and its settings page state.
pub struct Audio {
    pub host: crate::standalone::AudioHost,
    pub settings: crate::standalone::AudioSettings,
    /// Edited copy while the settings page is open.
    pub pending: Option<crate::standalone::AudioSettings>,
    pub devices: crate::standalone::Devices,
    pub asio_inputs: Vec<String>,
    pub error: Option<String>,
    pub updater: crate::standalone::update::Updater,
    /// Check GitHub for a newer release at launch.
    pub auto_update: bool,
    /// A release the user chose to skip: the launch check doesn't offer it again.
    pub skipped_version: String,
    /// The banner was closed with "later" for this run.
    pub update_dismissed: bool,
    /// The running check was started by "check now", so its result is reported even if nothing is new.
    pub update_manual: bool,
    /// `updater.generation()` last acted on.
    pub update_gen: u32,
    /// The last check's outcome, shown in the settings page's update row ("up to date", "check failed").
    pub update_note: String,
}

enum Drag {
    Knob { knob: Knob, start: (f32, f32), value: f32 },
    Mic,
    /// `grab`: where on the thumb it was picked up, so it doesn't jump.
    Fader { knob: Knob, track: Rect, grab: f32 },
    Resize { start: (f32, f32), size: (u32, u32) },
    /// A slider in the dock, the tempo, or the timeline: where it was grabbed.
    RecSlider { hit: Hit, track: Rect },
    RecTempo { y: f32, bpm: f32 },
    RecRuler { from: f32, moved: bool },
    RecLane { track: u8, from: f32, moved: bool },
    Press,
}

pub struct Menu {
    pub items: Vec<String>,
    pub user_from: usize,
    pub scroll: usize,
}

pub struct Dialog {
    pub text: String,
    /// Caret position as a byte index into `text`, always on a char boundary.
    pub cursor: usize,
}

impl Dialog {
    pub fn new(text: String) -> Self {
        let cursor = text.len();
        Self { text, cursor }
    }

    fn prev(&self) -> usize {
        self.text[..self.cursor].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.cursor..].chars().next().map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }
}

pub struct App {
    pub params: Arc<TubeParams>,
    pub shared: Arc<Shared>,
    ctx: Arc<dyn GuiContext>,
    /// `None` if neither a GPU nor the software renderer could start: the window stays blank
    /// (the audio keeps running) instead of crashing the app or the host.
    renderer: Option<renderer::Renderer>,
    atlas: text::Atlas,
    pub page: usize,
    pub tuner_open: bool,
    /// The last channel used on each head, restored when the amp page switches back to it.
    k800_channel: i32,
    myna_channel: i32,
    pub tuner: Tuner,
    pub needle: f64,
    pub strobe_phase: f64,
    last_frame: Instant,
    /// How brightly the MYNA's tubes glow (0 cold, 1 lit; -1 before the first draw), and when it was last stepped:
    /// they warm up and cool down over a moment when the power goes on or off.
    pub tube_glow: f32,
    pub tube_at: Instant,
    pub mouse: (f32, f32),
    pub hits: Vec<(Rect, Hit)>,
    /// Travel of each EQ slider's thumb centre (top = max), recorded while drawing.
    pub fader_tracks: Vec<(Knob, Rect)>,
    pub hot: Option<Hit>,
    pub pressed: Option<Hit>,
    drag: Option<Drag>,
    last_click: Option<(Instant, Hit)>,
    pub menu: Option<Menu>,
    /// The amp page's HEAD dropdown is open.
    pub head_menu: bool,
    pub dialog: Option<Dialog>,
    pub preset_name: String,
    pub dirty: bool,
    pub message: Option<(String, Instant)>,
    last_tap: Option<Instant>,
    last_wah_tap: Option<Instant>,
    /// The recorder's tracks are up; how far up they have slid (0..1); the part of the timeline in view if it has been
    /// zoomed; the dock's sliders as drawn; taps on its TAP.
    pub dock_open: bool,
    pub dock: f32,
    dock_at: Instant,
    pub rec_view: Option<(f64, f64)>,
    pub rec_sliders: Vec<(Hit, Rect)>,
    rec_taps: Vec<Instant>,
    /// RENDER's menu is open.
    pub render_menu: bool,
    /// A track's menu: which track, and where it was right clicked.
    pub track_menu: Option<(u8, f32, f32)>,
    /// The track being slid, where it would start, and when it was let go (it is drawn there until it is).
    pub slide: Option<(usize, i64, Option<Instant>)>,
    /// The app's own settings while a track's are loaded in their place, and whether they had been changed; they come back
    /// when the track is let go.
    own: Option<(crate::standalone::recorder::Sound, bool)>,
    /// When the recorder was last told the settings.
    told: Instant,
    /// A tooltip to draw over the page.
    pub tip: Option<(Rect, [String; 2])>,
    /// The mic the cab page's controls are for: 0 or 1.
    pub mic_tab: u8,
    save_at: Option<Instant>,
    restored: bool,
    shift: bool,
    hwnd: isize,
    /// Standalone only.
    pub audio: Option<Audio>,
    /// Redraw on the next frame tick regardless of `last_sig` (input, resize).
    force_redraw: bool,
    /// The standalone window has been uncloaked after the first frame.
    revealed: bool,
    /// When the editor was opened (caps how long the window stays hidden).
    created: Instant,
    /// The window's DPI scale (physical / logical pixels).
    dpi: f32,
    last_sig: u64,
    last_meters: u64,
    /// When the resize grip last asked the host/standalone frame for a new size.
    resize_requested: Option<Instant>,
    /// The logical size last applied to our window.
    applied_size: (u32, u32),
    /// A file dialog open on its own thread, and where its answer arrives (see `pick_file`).
    picker: Option<(Pick, mpsc::Receiver<Option<String>>)>,
}

/// What an open file dialog is choosing.
#[derive(Clone, Copy)]
enum Pick {
    Track(u8),
    Ir,
    Di,
}

impl App {
    fn new(window: &mut Window, params: Arc<TubeParams>, shared: Arc<Shared>, ctx: Arc<dyn GuiContext>, size: (u32, u32), scale: f32) -> App {
        let hwnd = match window.raw_window_handle() {
            RawWindowHandle::Win32(h) => h.hwnd as isize,
            _ => 0,
        };
        // before the (slow) GPU setup: the taskbar reads the icon once, when it first sees the window,
        // and doesn't refresh its button for a later WM_SETICON
        if shared.standalone.load(Ordering::Relaxed) {
            // keep the window invisible until the first frame (the splash covers the load)
            crate::reveal::hide_window(window.raw_window_handle());
            set_window_icon(window.raw_window_handle());
        }
        let phys =((size.0 as f32 * scale) as u32, (size.1 as f32 * scale) as u32);
        let target = gpu::target(window.raw_window_handle(), window.raw_display_handle());
        let renderer = match target.and_then(|t| renderer::Renderer::new(t, phys, scale)) {
            Ok(r) => Some(r),
            Err(e) => {
                renderer_failed(&e);
                None
            }
        };
        let preset_name = params.persisted.read().unwrap().preset.clone();
        App {
            params,
            shared,
            ctx,
            renderer,
            atlas: text::Atlas::default(),
            page: 0,
            tuner_open: false,
            k800_channel: crate::spec::K800_HIGH,
            myna_channel: crate::spec::MYNA_OVERDRIVE,
            tuner: Tuner::default(),
            needle: 0.0,
            strobe_phase: 0.0,
            last_frame: Instant::now(),
            tube_glow: -1.0,
            tube_at: Instant::now(),
            mouse: (-1.0, -1.0),
            hits: Vec::new(),
            fader_tracks: Vec::new(),
            hot: None,
            pressed: None,
            drag: None,
            last_click: None,
            menu: None,
            head_menu: false,
            dialog: None,
            preset_name: if preset_name.is_empty() { "Blackiron Crunch".into() } else { preset_name },
            dirty: false,
            message: None,
            last_tap: None,
            last_wah_tap: None,
            dock_open: false,
            dock: 0.0,
            dock_at: Instant::now(),
            rec_view: None,
            rec_sliders: Vec::new(),
            rec_taps: Vec::new(),
            render_menu: false,
            track_menu: None,
            slide: None,
            own: None,
            told: Instant::now(),
            tip: None,
            mic_tab: 0,
            save_at: None,
            restored: false,
            shift: false,
            hwnd,
            audio: None,
            resize_requested: None,
            force_redraw: true,
            revealed: false,
            created: Instant::now(),
            dpi: scale,
            last_sig: 0,
            last_meters: 0,
            applied_size: size,
            picker: None,
        }
        .with_page()
    }

    fn with_page(mut self) -> Self {
        self.page = load_ui_state().page.min(4);
        self
    }

    /// Everything (besides input, which forces a redraw) that can change what is on screen.
    fn meter_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for m in [&self.shared.meter_in, &self.shared.meter_l, &self.shared.meter_r] {
            ((20.0 * (m.load(Ordering::Relaxed) + 1e-6).log10() / 3.75).floor() as i32).hash(&mut h);
        }
        self.shared.block_size.load(Ordering::Relaxed).hash(&mut h);
        (self.shared.in_clips.load(Ordering::Relaxed), self.shared.in_over.load(Ordering::Relaxed), (self.shared.in_peak.load(Ordering::Relaxed) * 200.0) as i32).hash(&mut h);
        ((self.shared.cpu.load(Ordering::Relaxed) * 100.0).round() as i32).hash(&mut h);
        h.finish()
    }

    /// `with_meters`: include the level meters and CPU readout.
    fn visual_signature(&self, with_meters: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let st = self.params.snapshot();
        for v in [st.input, st.gate, st.output, st.amp.gain, st.amp.bass, st.amp.middle, st.amp.treble, st.amp.presence, st.amp.depth, st.amp.master] {
            v.to_bits().hash(&mut h);
        }
        (st.amp.channel, st.amp.bright, st.amp.k800_bright, st.cab.enabled, st.cab.setup.model).hash(&mut h);
        (self.params.mic1.value(), self.params.mic2.value(), self.params.mic_phase.value(), self.params.cab_speaker[0].value(), self.params.cab_speaker[1].value(), self.mic_tab).hash(&mut h);
        for k in &self.params.cab {
            k.value().to_bits().hash(&mut h);
        }
        for v in st.amp.myna.iter() {
            v.to_bits().hash(&mut h);
        }
        (st.amp.standby, st.amp.decay, st.amp.myna_bright, st.amp.myna_crunch, st.amp.myna_od_bright).hash(&mut h);
        for v in [st.cab.mic_pos, st.cab.distance, st.cab.low_cut, st.cab.high_cut].iter().chain(st.eq.p.iter()) {
            v.to_bits().hash(&mut h);
        }
        st.eq.on.hash(&mut h);
        for fx in st.pre.iter().chain(st.post.iter()) {
            fx.on.hash(&mut h);
            for v in fx.p {
                v.to_bits().hash(&mut h);
            }
        }
        // meters and CPU quantised to what the display can show
        if with_meters {
            self.meter_signature().hash(&mut h);
        }
        if let Some(a) = &self.audio {
            (a.host.running(), a.host.status(), a.error.clone(), a.pending.as_ref().map(|p| format!("{p:?}")), a.asio_inputs.len()).hash(&mut h);
        }
        (self.page, self.tuner_open, self.preset_name.as_str(), self.dirty, self.render_menu, self.slide.map(|s| s.1)).hash(&mut h);
        self.track_menu.map(|(t, x, y)| (t, x.to_bits(), y.to_bits())).hash(&mut h);
        (format!("{:?}{:?}", self.hot, self.pressed), self.menu.as_ref().map(|m| (m.items.len(), m.scroll)), self.head_menu).hash(&mut h);
        (self.dialog.as_ref().map(|d| d.text.clone()), self.message.as_ref().map(|m| m.0.clone())).hash(&mut h);
        if let Some(r) = self.recorder() {
            (r.changes.load(Ordering::Relaxed), r.pos(), self.dock_open, self.dock.to_bits(), r.undo_left.load(Ordering::Relaxed), r.loading.load(Ordering::Relaxed)).hash(&mut h);
        }
        self.params.persisted.read().unwrap().editor_size.hash(&mut h);
        h.finish()
    }

    /// Something on screen moves by itself: the tuner, the tap-tempo LED, the dialog's caret.
    fn animating(&self) -> bool {
        use crate::standalone::recorder::State;
        let rolling = self.recorder().is_some_and(|r| r.state() != State::Stopped);
        rolling || self.dock != self.dock_open as i32 as f32 || self.tuner_open || self.dialog.is_some() || (self.page == 4 && self.params.post[3].on.value()) || (self.page == 0 && self.params.pre.iter().any(|f| f.spec.id == "wah" && f.on.value())) || self.tubes_changing()
    }

    /// Whether the power is on (always, in a plugin, where the host runs audio).
    pub fn power_on(&self) -> bool {
        self.audio.is_none() || self.audio_running()
    }

    /// The MYNA is on screen and its tubes are still warming up or cooling down.
    fn tubes_changing(&self) -> bool {
        let shown = self.page == 1 && crate::spec::head_of(self.params.channel.value()) == crate::spec::HEAD_MYNA;
        shown && self.tube_glow >= 0.0 && self.tube_glow != if self.power_on() { 1.0 } else { 0.0 }
    }

    /// Drawing without a GPU (a software adapter or the CPU renderer).
    pub fn software_render(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.software())
    }

    pub fn recorder(&self) -> Option<&Arc<crate::standalone::recorder::Recorder>> {
        self.shared.recorder.get()
    }

    /// Pixel size of an image asset (1x1 if missing).
    pub fn tex_size(&self, name: &str) -> (f32, f32) {
        let t = self.tex(name);
        self.renderer.as_ref().and_then(|r| r.tex_sizes().get(t.0).copied()).map(|(w, h)| (w as f32, h as f32)).unwrap_or((1.0, 1.0))
    }

    pub fn tex(&self, name: &str) -> painter::TexId {
        self.renderer.as_ref().map(|r| r.tex(name)).unwrap_or(painter::TexId::WHITE)
    }

    /// The layout size: the window's, or while the resize grip is dragged, the size being dragged to
    /// (the window is then temporarily larger, see `follow_size`).
    pub fn size(&self) -> (f32, f32) {
        let (w, h) = self.renderer.as_ref().map(|r| r.logical_size()).unwrap_or((1.0, 1.0));
        let want = self.params.persisted.read().unwrap().editor_size;
        (w.min(want.0 as f32), h.min(want.1 as f32))
    }

    pub fn flash(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), Instant::now()));
    }

    // ------------------------------------------------------------------ parameters

    fn setter(&self) -> ParamSetter<'_> {
        ParamSetter::new(self.ctx.as_ref())
    }

    pub fn set_bool(&self, p: &BoolParam, v: bool) {
        let s = self.setter();
        s.begin_set_parameter(p);
        s.set_parameter(p, v);
        s.end_set_parameter(p);
    }

    pub fn set_int(&self, p: &IntParam, v: i32) {
        let s = self.setter();
        s.begin_set_parameter(p);
        s.set_parameter(p, v);
        s.end_set_parameter(p);
    }

    fn set_knob(&mut self, k: Knob, v: f32) {
        let p = self.params.knob(k);
        self.setter().set_parameter(p, v.clamp(0.0, 1.0));
        self.changed();
    }

    fn knob_once(&mut self, k: Knob, v: f32) {
        let p = self.params.knob(k);
        let s = self.setter();
        s.begin_set_parameter(p);
        s.set_parameter(p, v.clamp(0.0, 1.0));
        s.end_set_parameter(p);
        self.changed();
    }

    /// Sets a parameter by preset key to a plain value.
    fn set_key(&self, key: &str, plain: f32) {
        if let Some(ptr) = self.params.ptr(key) {
            unsafe {
                let norm = ptr.preview_normalized(plain);
                self.ctx.raw_begin_set_parameter(ptr);
                self.ctx.raw_set_parameter_normalized(ptr, norm);
                self.ctx.raw_end_set_parameter(ptr);
            }
        }
    }

    /// Something the user changed: mark the preset as edited and schedule a save (standalone).
    /// Switches the cab on when one of its controls is used (not on the acoustic, which has no speaker).
    fn hear_cab(&mut self) {
        let p = self.params.clone();
        if !p.cab_on.value() && p.channel.value() != crate::spec::ACOUSTIC {
            self.set_bool(&p.cab_on, true);
        }
    }

    pub fn changed(&mut self) {
        self.dirty = true;
        self.save_at = Some(Instant::now() + Duration::from_millis(600));
    }

    /// Applies a full state: everything missing goes to its default (effects off).
    /// Presets leave the global input/gate/output alone unless `globals` is set.
    fn apply_state(&mut self, st: &presets::State, globals: bool) {
        let mut st = st.clone();
        crate::spec::update_state(&mut st);
        let st = &st;
        let mut full = TubeParams::default().to_map();
        if !globals {
            full.retain(|k, _| !k.starts_with("global."));
        }
        for (k, v) in st {
            if globals || !k.starts_with("global.") {
                full.insert(k.clone(), *v);
            }
        }
        if full.get("cab.MODEL").copied() == Some(3.0) && self.shared.user_ir.lock().unwrap().is_none() {
            full.insert("cab.MODEL".into(), 0.0);
        }
        for (k, v) in &full {
            self.set_key(k, *v);
        }
    }

    pub fn apply_preset(&mut self, name: &str) {
        if let Some(st) = presets::get(name) {
            self.apply_state(&st, false);
            self.preset_name = name.to_string();
            self.dirty = false;
            self.params.persisted.write().unwrap().preset = name.to_string();
            self.save_at = Some(Instant::now() + Duration::from_millis(600));
        }
    }

    pub fn step_preset(&mut self, dir: i32) {
        let all = presets::all_names();
        let i = all.iter().position(|n| *n == self.preset_name).map(|i| i as i32 + dir).unwrap_or(0);
        let n = all.len() as i32;
        let name = all[(((i % n) + n) % n) as usize].clone();
        self.apply_preset(&name);
    }

    pub fn tap(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.last_tap {
            let dt = now.duration_since(prev).as_secs_f64() * 1000.0;
            if dt > 60.0 && dt < 1800.0 {
                // inverse of spec::delay_time_ms
                let v = ((dt / 30.0).ln() / (1800.0f64 / 30.0).ln()) as f32;
                self.knob_once(Knob::Post(3, 0), v);
            }
        }
        self.last_tap = Some(now);
    }

    /// Tap tempo on the wah: one sweep per tap, with the pedal set to AUTO.
    pub fn wah_tap(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.last_wah_tap {
            let dt = now.duration_since(prev).as_secs_f64();
            let (lo, hi) = crate::spec::WAH_RATE;
            if dt > 0.9 / hi && dt < 1.1 / lo {
                if let Some(i) = crate::spec::PRE.iter().position(|e| e.id == "wah") {
                    self.knob_once(Knob::Pre(i, 2), ((1.0 / dt / lo).ln() / (hi / lo).ln()) as f32);
                    self.knob_once(Knob::Pre(i, 1), 1.0);
                }
            }
        }
        self.last_wah_tap = Some(now);
    }

    /// Opens a .wav file dialog on its own thread; `poll_picker` handles the answer. A dialog run
    /// from inside an event handler would pump this window's messages in its modal loop, and
    /// baseview's re-entered handler panics (the "already borrowed" abort that took hosts down).
    fn pick_file(&mut self, kind: Pick, title: &'static str, filter: &'static str) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new().set_title(title).add_filter(filter, if matches!(kind, Pick::Track(_)) { &["wav", "mp3", "flac", "WAV", "MP3", "FLAC"][..] } else { &["wav", "WAV"][..] }).pick_file();
            let _ = tx.send(path.map(|p| p.to_string_lossy().into_owned()));
        });
        self.picker = Some((kind, rx));
    }

    fn poll_picker(&mut self) {
        let Some((kind, rx)) = &self.picker else {
            return;
        };
        let kind = *kind;
        let path = match rx.try_recv() {
            Ok(p) => p,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.picker = None;
        self.force_redraw = true;
        let Some(path) = path else {
            return;
        };
        match kind {
            Pick::Ir => self.load_ir(path),
            Pick::Track(t) => {
                if self.recorder().and_then(|r| r.selected()) == Some(t as usize) {
                    self.let_go(false);
                }
                if let Some(r) = self.recorder() {
                    r.load(t as usize, path.into());
                }
            }
            Pick::Di => {
                if let Some(p) = self.audio.as_mut().and_then(|a| a.pending.as_mut()) {
                    p.di_file = path;
                }
            }
        }
    }

    fn load_ir(&mut self, path: String) {
        match self.shared.load_user_ir(&path) {
            Ok(()) => {
                self.params.persisted.write().unwrap().ir_path = path;
                self.set_int(&self.params.cab_model, 3);
                self.changed();
            }
            Err(e) => self.flash(format!("Couldn't load IR: {e}")),
        }
    }

    // ------------------------------------------------------------------ standalone persistence

    fn restore_standalone(&mut self) {
        self.restored = true;
        // a plugin session saved on LEAD II: move its knobs to the MYNA (the DSP already plays it there)
        if self.params.channel.value() == crate::spec::HIGAIN {
            let mut m = self.params.to_map();
            crate::spec::retire_lead_ii(&mut m);
            for k in crate::spec::MYNA_KNOBS.iter().map(|s| format!("myna.{}", s.name)).chain(["myna.OD BRIGHT".to_string(), "amp.CHANNEL".to_string()]) {
                if let Some(v) = m.get(&k) {
                    self.set_key(&k, *v);
                }
            }
        }
        if !self.shared.standalone.load(Ordering::Relaxed) {
            return;
        }
        let saved = load_ui_state();
        if !saved.ir_path.is_empty() && self.shared.user_ir.lock().unwrap().is_none() && self.shared.load_user_ir(&saved.ir_path).is_ok() {
            self.params.persisted.write().unwrap().ir_path = saved.ir_path.clone();
        }
        if let Some(mut st) = saved.state {
            presets::upgrade(&mut st);
            self.apply_state(&st, true);
        } else if let Some(st) = presets::get(&self.preset_name) {
            self.apply_state(&st, false);
        }
        if !saved.preset.is_empty() {
            self.preset_name = presets::current_name(&saved.preset).to_string();
        }
        self.dirty = false;
        // the recorder, before the audio that plays it
        let dir = presets::music_dir().join("Tube Foundry Recordings");
        let _ = self.shared.recorder.set(crate::standalone::recorder::Recorder::start(dir, presets::app_dir().join("recorder.json")));
        self.dock_open = saved.dock_open;
        self.dock = saved.dock_open as i32 as f32;
        // power is on by default: start audio with the last device
        let settings = saved.audio.map(crate::standalone::AudioSettings::for_this_os).unwrap_or_else(crate::standalone::AudioSettings::first_run);
        self.audio = Some(Audio {
            host: Default::default(),
            settings,
            pending: None,
            devices: Default::default(),
            asio_inputs: Vec::new(),
            error: None,
            updater: Default::default(),
            auto_update: saved.auto_update,
            skipped_version: saved.skipped_version,
            update_dismissed: false,
            update_manual: false,
            update_gen: 0,
            update_note: String::new(),
        });
        if !crate::NO_AUDIO.load(Ordering::Relaxed) {
            self.start_audio();
        }
        // (no update check: the releases page has the original Jwala, which would replace this build)
    }

    // ------------------------------------------------------------------ self-update (standalone)

    fn check_update(&mut self) {
        let Some(a) = self.audio.as_mut() else { return };
        a.update_manual = true;
        a.update_dismissed = false;
        a.updater.check();
    }

    /// Reacts to the update threads' results; called every frame.
    fn poll_update(&mut self) {
        use crate::standalone::update::Status;
        let Some(a) = self.audio.as_mut() else { return };
        let gen = a.updater.generation();
        if gen == a.update_gen {
            return;
        }
        a.update_gen = gen;
        self.force_redraw = true;
        let manual = a.update_manual;
        match a.updater.status() {
            Status::UpToDate => {
                a.update_note = "up to date".into();
                if manual {
                    a.update_manual = false;
                    self.flash(format!("Tube Foundry v{} is up to date", crate::standalone::update::VERSION));
                }
            }
            Status::Checking => a.update_note.clear(),
            Status::Failed(e) => {
                // a failed background check at launch stays quiet; anything the user asked for is reported
                a.update_note = "check failed".into();
                a.update_manual = false;
                a.updater.reset();
                if manual {
                    self.flash(format!("Update failed: {e}"));
                }
            }
            Status::Ready(_, dir, note) => {
                self.save_now();
                if let Some(a) = self.audio.as_mut() {
                    a.host.stop();
                }
                match crate::standalone::update::install(&dir, &note) {
                    Ok(()) => std::process::exit(0),
                    Err(e) => {
                        self.flash(e);
                        if let Some(a) = self.audio.as_mut() {
                            a.updater.reset();
                        }
                        if !crate::NO_AUDIO.load(Ordering::Relaxed) {
                            self.start_audio();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn audio_running(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.host.running())
    }

    fn start_audio(&mut self) {
        let (params, shared) = (self.params.clone(), self.shared.clone());
        let Some(a) = self.audio.as_mut() else { return };
        a.error = a.host.start(&a.settings, params, shared).err();
        if let Some(e) = a.error.clone() {
            self.flash(e);
        }
    }

    fn toggle_power(&mut self) {
        if self.audio_running() {
            if let Some(a) = self.audio.as_mut() {
                a.host.stop();
            }
        } else {
            self.start_audio();
        }
    }

    fn open_settings(&mut self) {
        let Some(a) = self.audio.as_mut() else { return };
        a.devices = crate::standalone::devices();
        let mut p = a.settings.clone();
        if p.asio_driver.is_empty() {
            p.asio_driver = a.devices.asio.first().cloned().unwrap_or_default();
        }
        a.asio_inputs = if p.asio_driver.is_empty() { Vec::new() } else { a.host.asio_inputs(&p.asio_driver) };
        a.pending = Some(p);
    }

    fn cycle(&mut self, f: Field, dir: i8) {
        let Some(a) = self.audio.as_mut() else { return };
        let Some(p) = a.pending.as_mut() else { return };
        fn step(list: &[String], cur: &str, dir: i8) -> Option<String> {
            if list.is_empty() {
                return None;
            }
            let n = list.len() as i32;
            let i = list.iter().position(|x| x == cur).map(|i| i as i32 + dir as i32).unwrap_or(0);
            Some(list[(((i % n) + n) % n) as usize].clone())
        }
        match f {
            Field::AsioDriver => {
                if let Some(n) = step(&a.devices.asio, &p.asio_driver, dir) {
                    p.asio_driver = n;
                    p.input_channel = 0;
                    a.asio_inputs = a.host.asio_inputs(&p.asio_driver);
                }
            }
            Field::AsioInput | Field::DeviceChannel => {
                let count = if f == Field::AsioInput {
                    a.asio_inputs.len()
                } else if p.driver == crate::standalone::Driver::Jack {
                    2 // the interface's first two inputs
                } else {
                    a.devices.inputs.iter().find(|(n, _)| *n == p.input_device).or(a.devices.inputs.first()).map(|(_, c)| *c).unwrap_or(2)
                };
                if count > 0 {
                    p.input_channel = (p.input_channel as i32 + dir as i32).rem_euclid(count as i32) as usize;
                }
            }
            Field::DeviceIn => {
                let names: Vec<String> = a.devices.inputs.iter().map(|(n, _)| n.clone()).collect();
                if let Some(n) = step(&names, &p.input_device, dir) {
                    p.input_device = n;
                    p.input_channel = 0;
                }
            }
            Field::Buffer | Field::Rate => {
                let (list, v): (&[u32], &mut u32) = if f == Field::Buffer { (&crate::standalone::BUFFERS, &mut p.buffer) } else { (&crate::standalone::RATES, &mut p.rate) };
                let i = list.iter().position(|x| x == v).unwrap_or(0) as i32 + dir as i32;
                *v = list[i.clamp(0, list.len() as i32 - 1) as usize];
            }
            Field::RecOffset => p.rec_offset = (p.rec_offset + dir as i32).clamp(-100, 100),
            Field::DeviceOut => {
                if let Some(n) = step(&a.devices.outputs, &p.output_device, dir) {
                    p.output_device = n;
                }
            }
        }
    }

    fn apply_audio(&mut self) {
        let Some(a) = self.audio.as_mut() else { return };
        let Some(p) = a.pending.clone() else { return };
        if p.input_channel != a.settings.input_channel {
            // another input chosen here goes for all the tracks
            if let Some(r) = self.shared.recorder.get() {
                r.tracks.iter().for_each(|t| t.input.store(crate::standalone::recorder::DEFAULT_INPUT, Ordering::Relaxed));
            }
        }
        a.settings = p;
        self.start_audio();
        let ok = self.audio_running();
        if let Some(a) = self.audio.as_mut() {
            if ok {
                a.pending = None;
            }
        }
        self.save_at = Some(Instant::now());
    }

    fn save_now(&mut self) {
        self.save_at = None;
        if let Some(r) = self.recorder() {
            r.save();
        }
        // (a track's settings are kept with the track)
        let own = self.own.as_ref().map(|(s, _)| s.clone()).unwrap_or_else(|| self.sound_now());
        save_ui_state(&UiState {
            state: self.shared.standalone.load(Ordering::Relaxed).then_some(own.state),
            preset: own.preset,
            ir_path: own.ir_path,
            page: self.page,
            dock_open: self.dock_open,
            audio: self.audio.as_ref().map(|a| a.settings.clone()),
            auto_update: self.audio.as_ref().is_some_and(|a| a.auto_update),
            skipped_version: self.audio.as_ref().map(|a| a.skipped_version.clone()).unwrap_or_default(),
        });
    }

    // ------------------------------------------------------------------ input

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
    }

    fn mouse_down(&mut self) {
        let (x, y) = self.mouse;
        let hit = self.hit_at(x, y);
        if self.menu.is_some() && !matches!(hit, Some(Hit::MenuItem(_) | Hit::MenuDelete | Hit::Block)) {
            self.menu = None;
            return;
        }
        if self.head_menu && !matches!(hit, Some(Hit::AmpModel(_) | Hit::HeadMenu | Hit::Block)) {
            self.head_menu = false;
            return;
        }
        if self.render_menu && !matches!(hit, Some(Hit::Rec(dock::Rec::RenderAs(_) | dock::Rec::Render) | Hit::Block)) {
            self.render_menu = false;
            return;
        }
        if self.track_menu.is_some() && !matches!(hit, Some(Hit::Rec(dock::Rec::Act(_)) | Hit::Block)) {
            self.track_menu = None;
            return;
        }
        let Some(hit) = hit else { return };
        let now = Instant::now();
        let double = matches!(self.last_click, Some((t, h)) if h == hit && now.duration_since(t) < Duration::from_millis(400));
        self.last_click = Some((now, hit));
        self.pressed = Some(hit);
        let p = self.params.clone();
        match hit {
            Hit::Rec(r) => self.rec_down(r, x, y, double),
            Hit::MeterIn => {
                self.shared.in_clips.store(0, Ordering::Relaxed);
                self.shared.in_peak.store(0.0, Ordering::Relaxed);
            }
            Hit::Knob(k) => {
                if double {
                    self.knob_once(k, p.knob_spec(k).default);
                    self.last_click = None;
                    return;
                }
                let param = p.knob(k);
                self.setter().begin_set_parameter(param);
                self.drag = Some(Drag::Knob { knob: k, start: (x, y), value: param.value() });
            }
            Hit::Fader(k) => {
                if double {
                    self.knob_once(k, p.knob_spec(k).default);
                    self.last_click = None;
                    return;
                }
                let Some(track) = self.fader_tracks.iter().find(|(f, _)| *f == k).map(|(_, r)| *r) else { return };
                let param = p.knob(k);
                let thumb_y = track.bottom() - param.value() * track.h;
                // grabbed by the thumb: move relative to it; anywhere else on the slot: jump there
                let grab = if (y - thumb_y).abs() <= pages::FADER_THUMB_H / 2.0 + 2.0 { y - thumb_y } else { 0.0 };
                self.setter().begin_set_parameter(param);
                self.drag = Some(Drag::Fader { knob: k, track, grab });
                self.mouse_move(x, y);
            }
            Hit::EqOn => {
                self.set_bool(&p.eq_on, !p.eq_on.value());
                self.changed();
            }
            Hit::EqFlat => {
                for i in 0..crate::spec::EQ_BANDS {
                    self.knob_once(Knob::Eq(i), 0.5);
                }
            }
            Hit::Stomp(post, i) => {
                let fx = if post { &p.post[i] } else { &p.pre[i] };
                self.set_bool(&fx.on, !fx.on.value());
                self.changed();
                self.drag = Some(Drag::Press);
            }
            Hit::WahTap => {
                self.wah_tap();
                self.drag = Some(Drag::Press);
            }
            Hit::Tap => {
                self.tap();
                self.drag = Some(Drag::Press);
            }
            Hit::Tab(i) => {
                self.page = i;
                self.set_tuner(false);
                self.save_at = Some(Instant::now() + Duration::from_millis(600));
            }
            Hit::PresetPrev => self.step_preset(-1),
            Hit::PresetNext => self.step_preset(1),
            Hit::PresetMenu => {
                let mut items: Vec<String> = presets::FACTORY.iter().map(|(n, _)| n.to_string()).collect();
                let user_from = items.len();
                items.extend(presets::user_names());
                self.menu = Some(Menu { items, user_from, scroll: 0 });
            }
            Hit::Save => {
                let n = if presets::is_factory(&self.preset_name) { format!("{} (mine)", self.preset_name) } else { self.preset_name.clone() };
                self.dialog = Some(Dialog::new(n));
            }
            Hit::Tuner => self.set_tuner(!self.tuner_open),
            Hit::Channel(c) => {
                self.set_int(&p.channel, c as i32);
                self.changed();
            }
            Hit::HeadMenu => self.head_menu = !self.head_menu,
            Hit::AmpModel(m) => {
                self.head_menu = false;
                use crate::spec::{head_of, ACOUSTIC, HEAD_K800, HEAD_MYNA};
                let cur = p.channel.value();
                let head = head_of(cur);
                if m as usize != head {
                    match head {
                        HEAD_K800 => self.k800_channel = cur,
                        HEAD_MYNA => self.myna_channel = cur,
                        _ => {}
                    }
                    let to = match m as usize {
                        HEAD_K800 => self.k800_channel,
                        HEAD_MYNA => self.myna_channel,
                        _ => ACOUSTIC,
                    };
                    self.set_int(&p.channel, to);
                    // the acoustic presets play without the cab; an electric amp is all fizz that way
                    if cur == crate::spec::ACOUSTIC && to != cur {
                        self.set_bool(&p.cab_on, true);
                    }
                    self.changed();
                }
            }
            Hit::Bright => {
                self.set_bool(&p.bright, !p.bright.value());
                self.changed();
            }
            Hit::Standby => {
                self.set_bool(&p.standby, !p.standby.value());
                self.changed();
            }
            Hit::MynaSwitch(i) => {
                // the one BRIGHT toggle acts on the selected channel
                let od = p.channel.value() == crate::spec::MYNA_OVERDRIVE;
                let sw = [if od { &p.myna_od_bright } else { &p.myna_bright }, &p.myna_crunch][i as usize];
                self.set_bool(sw, !sw.value());
                self.changed();
            }
            Hit::Decay => {
                self.set_bool(&p.decay, !p.decay.value());
                self.changed();
            }
            Hit::KBright => {
                self.set_bool(&p.k800_bright, !p.k800_bright.value());
                self.changed();
            }
            Hit::Speaker(i) => {
                self.hear_cab();
                self.set_int(&p.cab_speaker[self.mic_tab as usize & 1], i as i32);
                self.changed();
            }
            Hit::MicTab(i) => self.mic_tab = i,
            Hit::MicKind(k) => {
                self.hear_cab();
                if self.mic_tab == 1 {
                    self.set_int(&p.mic2, k as i32);
                } else {
                    self.set_int(&p.mic1, (k as i32 - 1).max(0));
                }
                self.changed();
            }
            Hit::MicPhase => {
                self.set_bool(&p.mic_phase, !p.mic_phase.value());
                self.changed();
            }
            Hit::CabOn => {
                self.set_bool(&p.cab_on, !p.cab_on.value());
                self.changed();
            }
            Hit::CabModel(m) => {
                if m == 3 && self.shared.user_ir.lock().unwrap().is_none() {
                    self.pick_file(Pick::Ir, "Load a cabinet impulse response", "Impulse responses");
                } else {
                    self.hear_cab();
                    self.set_int(&p.cab_model, m as i32);
                    self.changed();
                }
            }
            // with an IR loaded and another cab on, it goes back to the IR; on it, it loads another
            Hit::LoadIr if self.shared.user_ir.lock().unwrap().is_some() && p.cab_model.value() != 3 => {
                self.hear_cab();
                self.set_int(&p.cab_model, 3);
                self.changed();
            }
            Hit::LoadIr => self.pick_file(Pick::Ir, "Load a cabinet impulse response", "Impulse responses"),
            Hit::Mic(t) => {
                self.hear_cab();
                self.mic_tab = t;
                self.setter().begin_set_parameter(&p.cab[pages::mic_knobs(self.mic_tab)[0]]);
                self.drag = Some(Drag::Mic);
                self.mouse_move(x, y);
            }
            Hit::RefDown => self.tuner.reference_a = (self.tuner.reference_a - 1.0).max(425.0),
            Hit::RefUp => self.tuner.reference_a = (self.tuner.reference_a + 1.0).min(455.0),
            Hit::TunerMute => {
                let m = &self.shared.tuner.mute_output;
                m.store(!m.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            Hit::TunerClose => self.set_tuner(false),
            Hit::MenuItem(i) => {
                if let Some(menu) = self.menu.take() {
                    if let Some(name) = menu.items.get(i) {
                        self.apply_preset(&name.clone());
                    }
                }
            }
            Hit::MenuDelete => {
                self.menu = None;
                presets::delete_user(&self.preset_name);
                self.dirty = true;
                self.flash(format!("Deleted preset \"{}\"", self.preset_name));
            }
            Hit::Block => {}
            Hit::DialogOk => self.commit_dialog(),
            Hit::DialogCancel => self.dialog = None,
            Hit::Power => self.toggle_power(),
            Hit::Gear => self.open_settings(),
            Hit::SetDriver(d) => {
                if let Some(p) = self.audio.as_mut().and_then(|a| a.pending.as_mut()) {
                    p.driver = crate::standalone::Driver::AVAILABLE[d as usize];
                    p.input_channel = 0;
                }
            }
            Hit::Cycle(f, dir) => self.cycle(f, dir),
            Hit::AsioPanel => {
                if let Some(a) = &self.audio {
                    a.host.control_panel();
                }
            }
            Hit::ChooseDi => self.pick_file(Pick::Di, "Load a dry DI guitar recording", "WAV audio"),
            Hit::ApplyAudio => self.apply_audio(),
            Hit::CloseSettings => {
                if let Some(a) = self.audio.as_mut() {
                    a.pending = None;
                }
            }
            Hit::ToggleAutoUpdate => {
                if let Some(a) = self.audio.as_mut() {
                    a.auto_update = !a.auto_update;
                    // turning it on checks right away rather than waiting for the next launch
                    if a.auto_update {
                        a.updater.check();
                    }
                }
                self.save_at = Some(Instant::now());
            }
            Hit::CheckUpdate => self.check_update(),
            Hit::InstallUpdate => {
                if let Some(a) = self.audio.as_mut() {
                    a.update_manual = true;
                    a.updater.download();
                }
            }
            Hit::SkipUpdate => {
                if let Some(a) = self.audio.as_mut() {
                    if let crate::standalone::update::Status::Available(rel) = a.updater.status() {
                        a.skipped_version = rel.version;
                    }
                }
                self.save_at = Some(Instant::now());
            }
            Hit::LaterUpdate => {
                if let Some(a) = self.audio.as_mut() {
                    a.update_dismissed = true;
                }
            }
            Hit::Resize => {
                let size = self.params.persisted.read().unwrap().editor_size;
                self.drag = Some(Drag::Resize { start: (x, y), size });
            }
        }
    }

    fn mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        match self.drag {
            Some(Drag::Knob { knob, start, value }) => {
                let sens = if self.shift { 0.0012 } else { 0.005 };
                self.set_knob(knob, value + ((start.1 - y) + (x - start.0) * 0.5) * sens);
            }
            Some(Drag::Fader { knob, track, grab }) => {
                let v = (track.bottom() - (y - grab)) / track.h.max(1.0);
                self.set_knob(knob, v);
            }
            Some(Drag::Mic) => {
                if let Some(v) = pages::mic_value(self, x) {
                    let p = self.params.clone();
                    self.setter().set_parameter(&p.cab[pages::mic_knobs(self.mic_tab)[0]], v);
                    self.changed();
                }
            }
            Some(Drag::Resize { start, size }) => {
                let w = ((size.0 as f32 + x - start.0) as u32).max(EDITOR_MIN.0);
                let h = ((size.1 as f32 + y - start.1) as u32).max(EDITOR_MIN.1);
                let cur = self.params.persisted.read().unwrap().editor_size;
                if (w, h) != cur {
                    self.params.persisted.write().unwrap().editor_size = (w, h);
                    self.ctx.request_resize();
                    self.resize_requested = Some(Instant::now());
                }
            }
            Some(Drag::RecSlider { .. } | Drag::RecTempo { .. } | Drag::RecRuler { .. } | Drag::RecLane { .. }) => self.rec_drag(x, y),
            _ => self.hot = self.hit_at(x, y),
        }
    }

    /// On a track: its menu. On the ruler: the box goes.
    fn right_down(&mut self) {
        let (x, y) = self.mouse;
        if self.drag.is_some() || self.menu.is_some() || self.head_menu {
            return;
        }
        self.render_menu = false;
        self.track_menu = None;
        let hit = self.hit_at(x, y);
        let Some(r) = self.recorder().cloned() else { return };
        if hit == Some(Hit::Rec(dock::Rec::Ruler)) {
            r.unmark();
            self.save_at = Some(Instant::now() + Duration::from_millis(600));
        } else if let (Some(Hit::Rec(_)), Some(t)) = (hit, dock::track_at(self, y)) {
            self.track_menu = Some((t as u8, x, y));
        }
        self.hot = None;
    }

    fn mouse_up(&mut self) {
        let p = self.params.clone();
        match self.drag.take() {
            Some(Drag::Knob { knob, .. } | Drag::Fader { knob, .. }) => self.setter().end_set_parameter(p.knob(knob)),
            Some(Drag::Mic) => self.setter().end_set_parameter(&p.cab[pages::mic_knobs(self.mic_tab)[0]]),
            Some(Drag::RecRuler { from, moved: false }) => {
                // a click: the playhead goes there
                if let Some(r) = self.recorder() {
                    r.seek(dock::time_at(self, r, from, r.grid()));
                }
            }
            Some(Drag::RecLane { track, moved: false, .. }) => self.select_track(track as usize),
            Some(Drag::RecLane { .. }) => {
                if let (Some((t, to, None)), Some(r)) = (self.slide, self.recorder()) {
                    r.edit(t, crate::standalone::recorder::Edit::Move(to));
                    self.slide = Some((t, to, Some(Instant::now())));
                }
            }
            _ => {}
        }
        self.pressed = None;
        self.hot = self.hit_at(self.mouse.0, self.mouse.1);
    }

    fn wheel(&mut self, dy: f32) {
        if let Some(menu) = &mut self.menu {
            menu.scroll = if dy < 0.0 { (menu.scroll + 1).min(menu.items.len().saturating_sub(1)) } else { menu.scroll.saturating_sub(1) };
            return;
        }
        let at = self.hit_at(self.mouse.0, self.mouse.1);
        if let Some(Hit::Rec(r)) = at {
            return self.rec_wheel(r, dy);
        }
        if let Some(Hit::Knob(k) | Hit::Fader(k)) = at {
            let step = if self.shift { 0.005 } else { 0.02 };
            let v = self.params.knob(k).value() + dy.signum() * step;
            self.knob_once(k, v);
        }
    }

    pub fn set_tuner(&mut self, on: bool) {
        self.tuner_open = on;
        self.shared.tuner.active.store(on, Ordering::Relaxed);
    }

    fn commit_dialog(&mut self) {
        let Some(d) = self.dialog.take() else { return };
        let name = presets::safe_name(&d.text);
        if name.is_empty() {
            return;
        }
        if presets::is_factory(&name) {
            self.flash("That name belongs to a factory preset — pick another.");
            return;
        }
        match presets::save_user(&name, &self.params.to_map()) {
            Ok(()) => {
                self.preset_name = name.clone();
                self.params.persisted.write().unwrap().preset = name;
                self.dirty = false;
            }
            Err(e) => self.flash(format!("Couldn't save: {e}")),
        }
    }

    fn key(&mut self, ev: &keyboard_types::KeyboardEvent) -> bool {
        use keyboard_types::{Key, KeyState, Modifiers};
        self.shift = ev.modifiers.contains(Modifiers::SHIFT);
        if ev.state != KeyState::Down {
            return false;
        }
        if let Some(d) = &mut self.dialog {
            match &ev.key {
                Key::Character(c) => {
                    d.text.insert_str(d.cursor, c);
                    d.cursor += c.len();
                }
                Key::Backspace => {
                    let p = d.prev();
                    d.text.replace_range(p..d.cursor, "");
                    d.cursor = p;
                }
                Key::Delete => {
                    let n = d.next();
                    d.text.replace_range(d.cursor..n, "");
                }
                Key::ArrowLeft => d.cursor = d.prev(),
                Key::ArrowRight => d.cursor = d.next(),
                Key::Home => d.cursor = 0,
                Key::End => d.cursor = d.text.len(),
                Key::Enter => self.commit_dialog(),
                Key::Escape => self.dialog = None,
                _ => return false,
            }
            return true;
        }
        let ctrl = ev.modifiers.contains(Modifiers::CONTROL);
        let settings_open = self.audio.as_ref().is_some_and(|a| a.pending.is_some());
        match &ev.key {
            Key::Escape if settings_open => {
                if let Some(a) = self.audio.as_mut() {
                    a.pending = None;
                }
            }
            Key::Character(c) if c == " " && self.recorder().is_some() => self.rec_down(dock::Rec::Play, 0.0, 0.0, false),
            Key::Character(c) if c.eq_ignore_ascii_case("r") && self.recorder().is_some() => self.rec_down(dock::Rec::Record, 0.0, 0.0, false),
            Key::Home if self.recorder().is_some() => self.rec_down(dock::Rec::Home, 0.0, 0.0, false),
            Key::Escape if self.menu.is_some() => self.menu = None,
            Key::Escape if self.head_menu => self.head_menu = false,
            Key::Escape if self.render_menu => self.render_menu = false,
            Key::Escape if self.track_menu.is_some() => self.track_menu = None,
            Key::Escape if self.tuner_open => self.set_tuner(false),
            Key::ArrowLeft if ctrl => self.step_preset(-1),
            Key::ArrowRight if ctrl => self.step_preset(1),
            Key::Character(c) if c.eq_ignore_ascii_case("t") => self.set_tuner(!self.tuner_open),
            Key::Character(c) if ["1", "2", "3", "4", "5"].contains(&c.as_str()) => {
                self.page = c.parse::<usize>().unwrap() - 1;
                self.set_tuner(false);
            }
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------------ the recorder's dock

    fn rec_down(&mut self, c: dock::Rec, x: f32, y: f32, double: bool) {
        use crate::standalone::recorder::{State, LEVEL_UNITY};
        use dock::Rec;
        use Ordering::Relaxed;
        let Some(r) = self.recorder().cloned() else { return };
        let flip = |a: &std::sync::atomic::AtomicBool| a.fetch_xor(true, Relaxed);
        let state = r.state();
        if matches!(c, Rec::Play | Rec::Record) {
            // a take gets the settings it starts with, and knows if they were others by the end
            self.tell_recorder();
        }
        match c {
            Rec::Toggle => {
                self.dock_open = !self.dock_open;
                self.render_menu = false;
                self.track_menu = None;
            }
            Rec::Home => r.seek(if r.loop_on.load(Relaxed) && r.pos() > r.loop_a.load(Relaxed) { r.loop_a.load(Relaxed) as f64 } else { 0.0 }),
            Rec::Play | Rec::Record if !self.audio_running() => self.flash("The audio is off: press the power button at the top right"),
            Rec::Play if state != State::Stopped => r.stop(),
            Rec::Play => r.play(),
            Rec::Record => match state {
                State::Recording => r.stop_recording(),
                State::CountIn => r.stop(),
                _ if r.armed().is_none() => {
                    self.dock_open = true;
                    self.flash("Arm a track first: the red dot beside its number");
                }
                _ if r.armed().is_some_and(|t| r.tracks[t].rendering.load(Relaxed) > 0) => self.flash("That track is still being saved with its new sound: try again in a moment"),
                _ => r.record(),
            },
            Rec::Loop => {
                let on = !flip(&r.loop_on);
                if on && r.loop_b.load(Relaxed) <= r.loop_a.load(Relaxed) {
                    // four bars from the one the playhead is in
                    let a = (r.pos() as f64 / r.bar() + 1e-6).floor() * r.bar();
                    r.loop_a.store(a.round() as i64, Relaxed);
                    r.loop_b.store((a + 4.0 * r.bar()).round() as i64, Relaxed);
                }
            }
            Rec::Click => {
                flip(&r.metronome);
            }
            Rec::CountIn => {
                flip(&r.count_in);
            }
            Rec::SyncFx => {
                flip(&r.sync_fx);
                self.sync_fx();
            }
            Rec::BpmDown | Rec::BpmUp => self.set_bpm((r.bpm.load(Relaxed) + if c == Rec::BpmUp { 1.0 } else { -1.0 }).round()),
            Rec::Bpm if double => self.set_bpm(120.0),
            Rec::Bpm => self.drag = Some(Drag::RecTempo { y, bpm: r.bpm.load(Relaxed) }),
            Rec::Tap => {
                let now = Instant::now();
                if self.rec_taps.last().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2)) {
                    self.rec_taps.clear();
                }
                self.rec_taps.push(now);
                let n = self.rec_taps.len();
                if n > 8 {
                    self.rec_taps.remove(0);
                }
                let n = self.rec_taps.len();
                if n >= 2 {
                    let s = now.duration_since(self.rec_taps[0]).as_secs_f32() / (n - 1) as f32;
                    self.set_bpm((60.0 / s).round());
                }
            }
            Rec::Signature => {
                let n = crate::standalone::recorder::SIGNATURES.len() as u32;
                r.signature.store((r.signature.load(Relaxed) + 1) % n, Relaxed);
            }
            Rec::Undo if state == State::Recording => {}
            Rec::Undo => {
                // (letting go first makes the changes to a selected track a step, so this takes those back)
                self.let_go(true);
                r.undo();
            }
            Rec::Render => self.render_menu = !self.render_menu,
            Rec::RenderAs(f) => {
                self.render_menu = false;
                if state == State::Recording || state == State::CountIn {
                    self.flash("Stop recording first, then render the mix");
                } else if !r.mixing.load(Relaxed) {
                    self.let_go(true);
                    r.mix(f);
                }
            }
            Rec::Input(t) => {
                if state != State::Recording {
                    r.tracks[t as usize].input.store(1 - r.input_of(t as usize), Relaxed);
                }
            }
            Rec::Folder => {
                let _ = std::fs::create_dir_all(r.dir());
                let open = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                if std::process::Command::new(open).arg(r.dir()).spawn().is_err() {
                    self.flash(format!("Your takes are in {}", r.dir().display()));
                }
            }
            Rec::Arm(t) => {
                if state == State::Recording || (state == State::CountIn && r.wants_recording()) {
                    return;
                }
                // one guitar, one armed track
                for (i, k) in r.tracks.iter().enumerate() {
                    k.armed.store(i == t as usize && !k.armed.load(Relaxed), Relaxed);
                }
            }
            Rec::Mute(t) => {
                flip(&r.tracks[t as usize].mute);
            }
            Rec::Solo(t) => {
                flip(&r.tracks[t as usize].solo);
            }
            Rec::Mono(t) => {
                flip(&r.tracks[t as usize].mono);
            }
            Rec::Level(t) if double => r.tracks[t as usize].level.store(LEVEL_UNITY, Relaxed),
            Rec::Pan(t) if double => r.tracks[t as usize].pan.store(0.5, Relaxed),
            Rec::Level(_) | Rec::Pan(_) | Rec::ClickLevel => {
                if let Some((hit, track)) = self.rec_sliders.iter().find(|(h, _)| *h == Hit::Rec(c)).copied() {
                    self.drag = Some(Drag::RecSlider { hit, track });
                    self.rec_drag(x, y);
                }
            }
            Rec::Load(t) => self.pick_file(Pick::Track(t), "Load a WAV, MP3 or FLAC file onto the track", "Audio files"),
            Rec::Snap => {
                flip(&r.snap);
            }
            Rec::Act(act) => {
                if let Some((t, ..)) = self.track_menu.take() {
                    self.track_act(t as usize, act);
                }
            }
            Rec::Ruler if double => self.rec_view = None,
            Rec::Ruler => self.drag = Some(Drag::RecRuler { from: x, moved: false }),
            Rec::Lane(track) => self.drag = Some(Drag::RecLane { track, from: x, moved: false }),
        }
        r.touched();
        self.save_at = Some(Instant::now() + Duration::from_millis(600));
    }

    fn rec_drag(&mut self, x: f32, y: f32) {
        use crate::standalone::recorder::State;
        use dock::Rec;
        use Ordering::Relaxed;
        let Some(r) = self.recorder().cloned() else { return };
        match &self.drag {
            Some(Drag::RecSlider { hit: Hit::Rec(c), track }) => {
                let v = ((x - track.x) / track.w).clamp(0.0, 1.0);
                // the notches hold a little
                let stick = |v: f32, at: f32| if (v - at).abs() < 0.025 { at } else { v };
                match *c {
                    Rec::Level(t) => r.tracks[t as usize].level.store(stick(v, crate::standalone::recorder::LEVEL_UNITY), Relaxed),
                    Rec::Pan(t) => r.tracks[t as usize].pan.store(stick(v, 0.5), Relaxed),
                    _ => r.metro_level.store(v, Relaxed),
                }
            }
            Some(Drag::RecTempo { y: y0, bpm }) => {
                let k = if self.shift { 0.1 } else { 0.5 };
                let v = bpm + (y0 - y) * k;
                self.set_bpm(if self.shift { (v * 10.0).round() / 10.0 } else { v.round() });
            }
            Some(Drag::RecRuler { from, moved }) => {
                let from = *from;
                if *moved || (x - from).abs() > 4.0 {
                    // from where the button went down to where the mouse is, each to the nearest beat with SNAP on
                    let s = r.grid();
                    let (a, b) = (dock::time_at(self, &r, from.min(x), s), dock::time_at(self, &r, from.max(x), s));
                    r.mark(a, b.max(a + if s > 0.0 { s } else { r.rate.load(Relaxed) as f64 * 0.05 }));
                    r.loop_on.store(true, Relaxed);
                    self.drag = Some(Drag::RecRuler { from, moved: true });
                }
            }
            Some(Drag::RecLane { track, from, moved }) => {
                let (track, from) = (*track, *from);
                if *moved || (x - from).abs() > 5.0 {
                    let first = !*moved;
                    self.drag = Some(Drag::RecLane { track, from, moved: true });
                    if from < dock::STRIP {
                        return;
                    }
                    let t = track as usize;
                    if first && (matches!(r.state(), State::Recording | State::CountIn) || r.tracks[t].rendering.load(Relaxed) > 0) {
                        self.flash(format!("Track {} can't be moved just now: wait until it is done", t + 1));
                    } else if let Some(c) = r.clip(t).filter(|_| first || self.slide.is_some()) {
                        let (_, len) = dock::view(self, &r);
                        let to = c.start as f64 + ((x - from) / dock::lanes(self).w) as f64 * len;
                        let s = r.grid();
                        let to = if s > 0.0 { (to / s).round() * s } else { to };
                        self.slide = Some((t, to.round().max(0.0) as i64, None));
                    }
                }
            }
            _ => {}
        }
        r.touched();
        self.save_at = Some(Instant::now() + Duration::from_millis(600));
    }

    /// A line of a track's menu.
    fn track_act(&mut self, t: usize, act: dock::Act) {
        use crate::standalone::recorder::{Edit, State};
        use dock::Act;
        let Some(r) = self.recorder().cloned() else { return };
        if matches!(r.state(), State::Recording | State::CountIn) && act != Act::Copy {
            return self.flash("Stop recording first");
        }
        let marked = r.marked();
        match (act, marked) {
            (Act::Copy, _) => r.copy(t),
            (Act::Paste, _) => r.paste(t, self.sound_now()),
            (Act::Trim, Some((a, b))) => r.edit(t, Edit::Trim(a, b)),
            (Act::Loop(n), Some((a, b))) => r.edit(t, Edit::Loop(a, b, n as i64)),
            (Act::Cut | Act::Delete, _) => {
                if act == Act::Cut {
                    r.copy(t);
                }
                match marked {
                    Some((a, b)) => r.edit(t, Edit::Delete(a, b)),
                    None => {
                        if r.selected() == Some(t) {
                            self.let_go(false);
                        }
                        r.clear(t);
                        self.flash(format!("Track {} {}: UNDO brings it back", t + 1, if act == Act::Cut { "cut, ready to paste" } else { "deleted" }));
                    }
                }
            }
            (Act::Trim | Act::Loop(_), None) => {}
        }
    }

    // ---- a track's amp and effects

    /// Every setting as it is, as a track keeps it.
    fn sound_now(&self) -> crate::standalone::recorder::Sound {
        crate::standalone::recorder::Sound { state: self.params.to_map(), preset: self.preset_name.clone(), ir_path: self.params.persisted.read().unwrap().ir_path.clone() }
    }

    /// The amp in use, as the tracks call it.
    pub fn amp_name(&self) -> &'static str {
        self.sound_now().amp()
    }

    fn tell_recorder(&mut self) {
        self.told = Instant::now();
        if let Some(r) = self.recorder() {
            r.set_current(self.sound_now());
        }
    }

    fn load_sound(&mut self, s: &crate::standalone::recorder::Sound) {
        if s.ir_path != self.params.persisted.read().unwrap().ir_path && !s.ir_path.is_empty() {
            match self.shared.load_user_ir(&s.ir_path) {
                Ok(()) => self.params.persisted.write().unwrap().ir_path = s.ir_path.clone(),
                Err(e) => self.flash(format!("Couldn't load the track's cab file: {e}")),
            }
        }
        self.apply_state(&s.state, true);
        self.preset_name = presets::current_name(&s.preset).to_string();
        self.params.persisted.write().unwrap().preset = self.preset_name.clone();
        self.dirty = false;
    }

    /// A click on a track: its settings go into the app, as from a preset; a click on it when they are there saves them with
    /// the track, and the app's own come back.
    fn select_track(&mut self, t: usize) {
        use crate::standalone::recorder::State;
        let Some(r) = self.recorder().cloned() else { return };
        if matches!(r.state(), State::Recording | State::CountIn) {
            return self.flash("Stop recording first, then click the track");
        }
        if r.selected() == Some(t) {
            let changed = self.let_go(true);
            return self.flash(if changed { format!("Track {}: new settings saved. Your own amp settings are back", t + 1) } else { format!("Track {} is as it was. Your own amp settings are back", t + 1) });
        }
        let Some(c) = r.clip(t) else {
            return self.flash(format!("Track {} is empty: record something on it first", t + 1));
        };
        if c.dry.is_none() {
            return self.flash(format!("Track {} is a file you loaded: it plays as it is, without the amp", t + 1));
        }
        if r.selected().is_some() {
            self.tell_recorder();
            r.deselect(true);
        } else {
            self.own = Some((self.sound_now(), self.dirty));
        }
        let s = match &c.sound {
            Some(s) => {
                self.flash(format!("Track {} loaded: {}. Press play and change what you like, then click the track again to save", t + 1, s.amp()));
                (**s).clone()
            }
            None => {
                self.flash(format!("Track {} is from before settings were kept, so it starts with the amp you have now", t + 1));
                self.sound_now()
            }
        };
        self.load_sound(&s);
        r.select(t, s);
        self.told = Instant::now();
    }

    /// Lets go of the selected track, if there is one: with `keep`, its settings are saved with it. Returns whether they
    /// were changed.
    fn let_go(&mut self, keep: bool) -> bool {
        let Some(r) = self.recorder().filter(|r| r.selected().is_some()).cloned() else { return false };
        self.tell_recorder();
        let changed = r.deselect(keep);
        if let Some((own, dirty)) = self.own.take() {
            self.load_sound(&own);
            self.dirty = dirty;
        }
        self.save_at = Some(Instant::now() + Duration::from_millis(600));
        changed
    }

    /// The wheel turns sliders and the tempo, and zooms the timeline about the pointer.
    fn rec_wheel(&mut self, c: dock::Rec, dy: f32) {
        use dock::Rec;
        use Ordering::Relaxed;
        let Some(r) = self.recorder().cloned() else { return };
        let up = dy.signum();
        let nudge = |v: &atomic_float::AtomicF32| v.store((v.load(Relaxed) + up * 0.02).clamp(0.0, 1.0), Relaxed);
        match c {
            Rec::Level(t) => nudge(&r.tracks[t as usize].level),
            Rec::Pan(t) => nudge(&r.tracks[t as usize].pan),
            Rec::ClickLevel => nudge(&r.metro_level),
            Rec::Bpm => self.set_bpm(r.bpm.load(Relaxed).round() + up),
            Rec::Lane(_) | Rec::Ruler => {
                let (a, len) = dock::view(self, &r);
                let at = dock::time_at(self, &r, self.mouse.0, 0.0);
                self.rec_view = None;
                let whole = dock::view(self, &r).1;
                let new = (len * if up > 0.0 { 0.8 } else { 1.25 }).max(r.beat() * 2.0);
                if new < whole {
                    self.rec_view = Some(((at - (at - a) * new / len).clamp(0.0, whole - new), new));
                }
            }
            _ => return,
        }
        r.touched();
        self.save_at = Some(Instant::now() + Duration::from_millis(600));
    }

    fn set_bpm(&mut self, bpm: f32) {
        if let Some(r) = self.recorder() {
            r.set_bpm(bpm);
        }
        self.sync_fx();
    }

    /// With SYNC FX on, the delay repeats on the beat and the auto wah sweeps once a beat.
    fn sync_fx(&mut self) {
        let Some(r) = self.recorder().filter(|r| r.sync_fx.load(Ordering::Relaxed)) else { return };
        let beat = 60.0 / r.bpm.load(Ordering::Relaxed) as f64;
        // inverse of spec::delay_time_ms
        self.knob_once(Knob::Post(3, 0), ((beat * 1000.0 / 30.0).ln() / (1800.0f64 / 30.0).ln()) as f32);
        let (lo, hi) = crate::spec::WAH_RATE;
        if let Some(i) = crate::spec::PRE.iter().position(|e| e.id == "wah") {
            self.knob_once(Knob::Pre(i, 2), (((1.0 / beat) / lo).ln() / (hi / lo).ln()) as f32);
        }
    }

    // ------------------------------------------------------------------ frame

    fn frame(&mut self) {
        if !self.restored {
            self.restore_standalone();
        }
        if self.save_at.is_some_and(|t| Instant::now() >= t) {
            self.save_now();
        }
        self.poll_update();
        let follow = self.recorder().is_some_and(|r| r.selected().is_some() || r.state() != crate::standalone::recorder::State::Stopped);
        if follow && self.told.elapsed() > Duration::from_millis(120) {
            self.tell_recorder();
        }
        // a track that was slid is there, or can't be
        if let Some((t, to, Some(at))) = self.slide {
            if at.elapsed() > Duration::from_millis(400) || self.recorder().and_then(|r| r.clip(t)).is_none_or(|c| c.start == to) {
                self.slide = None;
            }
        }
        if let Some(m) = self.recorder().and_then(|r| r.take_message()) {
            self.flash(m);
        }
        let (want, dt) = (self.dock_open as i32 as f32, self.dock_at.elapsed().as_secs_f32().min(0.05));
        self.dock_at = Instant::now();
        if self.dock != want {
            // (a frame of the software renderer is too slow to slide)
            let step = if self.software_render() { 1.0 } else { dt / 0.17 };
            self.dock = if want > self.dock { (self.dock + step).min(want) } else { (self.dock - step).max(want) };
        }
        if self.message.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4)) {
            self.message = None;
        }
        if self.tuner_open {
            let fs = self.shared.sample_rate.load(Ordering::Relaxed) as f64;
            if fs > 0.0 {
                self.tuner.analyze(&self.shared.tuner, fs);
            }
        }
        // redraw only when something visible changed (or something is animating); the software
        // renderer additionally caps the frame rate, since every frame costs real CPU time
        let software = self.software_render();
        let sig = self.visual_signature(!software);
        let meters = self.meter_signature();
        let animating = self.animating();
        let since = self.last_frame.elapsed();
        let min_interval = if software { Duration::from_millis(50) } else { Duration::ZERO };
        // on the software renderer meter movement alone redraws at most 5x a second, and the periodic
        // refresh is slower (each frame is real CPU work). It still needs one: on X11 baseview drops
        // Expose events, so a window the window manager maps or reframes after our frame stays blank
        let meters_due = software && meters != self.last_meters && since > Duration::from_millis(200);
        let refresh = if software { Duration::from_secs(2) } else { Duration::from_secs(1) };
        let due = self.force_redraw || sig != self.last_sig || meters_due || animating || since > refresh;
        if !due || (since < min_interval && !self.force_redraw) {
            return;
        }
        self.force_redraw = false;
        self.last_sig = sig;
        self.last_meters = meters;
        let dt = since.as_secs_f64();
        self.last_frame = Instant::now();

        self.atlas.maintain();
        let Some(r) = self.renderer.as_mut() else { return };
        let size = r.logical_size();
        let scale = r.scale();
        let tex_sizes = r.tex_sizes().to_vec();
        let mut keys = std::mem::take(r.shadow_keys_mut());
        let mut atlas = std::mem::take(&mut self.atlas);
        let (layer, jobs) = {
            let mut p = Painter::new(size, scale, &mut atlas, &tex_sizes, &mut keys);
            self.hits.clear();
            self.fader_tracks.clear();
            self.rec_sliders.clear();
            pages::draw(self, &mut p, dt);
            (p.layer, p.shadow_jobs)
        };
        if let Some(r) = self.renderer.as_mut() {
            *r.shadow_keys_mut() = keys;
            // a frame the surface refused must be retried next tick, or (with no periodic refresh on
            // the software renderer) the window stays blank, and hidden until the first frame
            if !r.render(&layer, &jobs, &mut atlas) {
                self.force_redraw = true;
            }
        }
        self.atlas = atlas;
    }
}

impl App {
    /// Keeps our window a margin larger than the layout size. The host's or standalone's frame clips
    /// it to the requested size and is resized around us (`request_resize`) a little later than we
    /// can redraw, so when it grows it only ever uncovers area that is already painted. While the
    /// resize grip is dragged the margin grows ahead of the cursor.
    fn follow_size(&mut self, window: &mut Window) {
        // spare painted area around the layout; every extra pixel costs CPU on the software renderer
        let margin: u32 = if self.software_render() { 64 } else { 320 };
        // standalone: the window can also be resized by its border or maximised, which nobody reports
        // to us, so adopt the frame's actual size as the layout size
        if crate::STANDALONE.load(Ordering::Relaxed) && !matches!(self.drag, Some(Drag::Resize { .. })) {
            if let Some((pw, ph)) = parent_client_size(self.hwnd) {
                // the window's DPI scale, not the render scale (the software renderer draws at 1x)
                let s = self.dpi.max(0.5);
                let frame = (((pw as f32 / s).round() as u32).max(EDITOR_MIN.0), ((ph as f32 / s).round() as u32).max(EDITOR_MIN.1));
                let want = self.params.persisted.read().unwrap().editor_size;
                let close = |a: u32, b: u32| (a as i64 - b as i64).abs() <= 1;
                let caught_up = close(frame.0, want.0) && close(frame.1, want.1);
                // after a grip resize the frame follows a little later; don't mistake its old size for a new one
                if caught_up || self.resize_requested.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
                    self.resize_requested = None;
                }
                if pw > 0 && ph > 0 && !caught_up && self.resize_requested.is_none() {
                    self.params.persisted.write().unwrap().editor_size = frame;
                }
            }
        }
        let want = self.params.persisted.read().unwrap().editor_size;
        let (cur_w, cur_h) = self.applied_size;
        let target = if matches!(self.drag, Some(Drag::Resize { .. })) {
            if want.0 + 150 > cur_w || want.1 + 150 > cur_h { (want.0 + 600, want.1 + 400) } else { (cur_w, cur_h) }
        } else {
            (want.0 + margin, want.1 + margin)
        };
        if target != self.applied_size {
            self.applied_size = target;
            window.resize(baseview::Size::new(target.0 as f64, target.1 as f64));
        }
    }
}

impl WindowHandler for App {
    fn on_frame(&mut self, window: &mut Window) {
        self.poll_picker();
        self.follow_size(window);
        self.frame();
        crate::splash::editor_frame();
        // the standalone's window stays hidden until its first frame is up (see reveal.rs)
        // never leave the window invisible: show it after a few seconds even if no frame made it
        if !self.revealed && (crate::UI_READY.load(Ordering::Relaxed) || self.created.elapsed() > Duration::from_secs(3)) {
            self.revealed = true;
            self.force_redraw = true;
            crate::reveal::reveal();
        }
    }

    fn on_event(&mut self, window: &mut Window, event: Event) -> EventStatus {
        self.force_redraw = true;
        match event {
            Event::Mouse(e) => {
                // take keyboard focus on click so the shortcuts work inside hosts and the standalone
                // (not on X11: baseview's has_focus/focus there are unimplemented!() and would panic)
                #[cfg(not(target_os = "linux"))]
                if matches!(e, MouseEvent::ButtonPressed { .. }) && !window.has_focus() {
                    window.focus();
                }
                // keep receiving moves while dragging outside the window (knobs, resize grip)
                match e {
                    MouseEvent::ButtonPressed { button: MouseButton::Left, .. } => capture(self.hwnd, true),
                    MouseEvent::ButtonReleased { button: MouseButton::Left, .. } => capture(self.hwnd, false),
                    _ => {}
                }
                match e {
                    MouseEvent::CursorMoved { position, modifiers } => {
                        self.shift = modifiers.contains(keyboard_types::Modifiers::SHIFT);
                        self.mouse_move(position.x as f32, position.y as f32);
                        // while dragging the grip, grow our own window right away (before the host's
                        // frame catches up) so no unpainted frame background shows through
                        self.follow_size(window);
                    }
                    MouseEvent::ButtonPressed { button: MouseButton::Left, .. } => {
                        self.mouse_down();
                        self.follow_size(window);
                    }
                    MouseEvent::ButtonPressed { button: MouseButton::Right, .. } => self.right_down(),
                    MouseEvent::ButtonReleased { button: MouseButton::Left, .. } => {
                        self.mouse_up();
                        self.follow_size(window);
                    }
                    MouseEvent::WheelScrolled { delta, .. } => {
                        let dy = match delta {
                            baseview::ScrollDelta::Lines { y, .. } => y,
                            baseview::ScrollDelta::Pixels { y, .. } => y / 40.0,
                        };
                        if dy != 0.0 {
                            self.wheel(dy);
                        }
                    }
                    MouseEvent::CursorLeft => {
                        if self.drag.is_none() {
                            self.hot = None;
                        }
                    }
                    _ => {}
                }
                EventStatus::Captured
            }
            Event::Keyboard(k) => {
                if self.key(&k) {
                    EventStatus::Captured
                } else {
                    EventStatus::Ignored
                }
            }
            Event::Window(WindowEvent::Resized(info)) => {
                let ph = info.physical_size();
                self.dpi = info.scale() as f32;
                if let Some(r) = self.renderer.as_mut() {
                    r.resize((ph.width, ph.height), info.scale() as f32);
                }
                let l = info.logical_size();
                let size = (l.width.round() as u32, l.height.round() as u32);
                let ours = (size.0 as i64 - self.applied_size.0 as i64).abs() <= 1 && (size.1 as i64 - self.applied_size.1 as i64).abs() <= 1;
                if !ours && self.drag.is_none() {
                    // the host resized us: that is the new layout size
                    self.params.persisted.write().unwrap().editor_size = size;
                    self.applied_size = size;
                }
                // redraw at the new size immediately, not on the next frame tick, so the newly
                // exposed area never shows unrendered
                self.frame();
                EventStatus::Captured
            }
            Event::Window(WindowEvent::WillClose) => {
                self.save_now();
                if self.shared.standalone.load(Ordering::Relaxed) {
                    crate::reveal::save_position();
                }
                if let Some(a) = self.audio.as_mut() {
                    a.host.stop();
                }
                if let Some(r) = self.recorder() {
                    r.quit();
                }
                EventStatus::Captured
            }
            _ => EventStatus::Ignored,
        }
    }
}

// ------------------------------------------------------------------ UI state file

/// Saved by the standalone app (the plugin's host saves the plugin state instead).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct UiState {
    #[serde(default)]
    state: Option<presets::State>,
    #[serde(default)]
    preset: String,
    #[serde(default)]
    ir_path: String,
    #[serde(default)]
    page: usize,
    #[serde(default)]
    dock_open: bool,
    #[serde(default)]
    audio: Option<crate::standalone::AudioSettings>,
    #[serde(default)]
    auto_update: bool,
    #[serde(default)]
    skipped_version: String,
}

fn ui_state_path() -> std::path::PathBuf {
    presets::app_dir().join("tube-foundry.json")
}

fn load_ui_state() -> UiState {
    if let Ok(t) = std::fs::read_to_string(ui_state_path()) {
        if let Ok(s) = serde_json::from_str(&t) {
            return s;
        }
    }
    // first run: pick up the C# app's last state
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct CsSettings {
        state: Option<presets::State>,
        preset: Option<String>,
        ir_file: Option<String>,
        page: Option<usize>,
    }
    std::fs::read_to_string(presets::app_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<CsSettings>(&t).ok())
        .map(|c| UiState { state: c.state, preset: c.preset.unwrap_or_default(), ir_path: c.ir_file.unwrap_or_default(), page: c.page.unwrap_or(0), ..Default::default() })
        .unwrap_or_default()
}

fn save_ui_state(s: &UiState) {
    let _ = std::fs::create_dir_all(presets::app_dir());
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(ui_state_path(), t);
    }
}

/// Win32 mouse capture, so drags keep tracking outside the window.
#[cfg(windows)]
fn capture(hwnd: isize, on: bool) {
    #[link(name = "user32")]
    extern "system" {
        fn SetCapture(hwnd: isize) -> isize;
        fn ReleaseCapture() -> i32;
    }
    unsafe {
        if on {
            SetCapture(hwnd);
        } else {
            ReleaseCapture();
        }
    }
}

#[cfg(not(windows))]
fn capture(_hwnd: isize, _on: bool) {}

/// Client size (physical pixels) of the window our view is embedded in.
#[cfg(windows)]
fn parent_client_size(hwnd: isize) -> Option<(u32, u32)> {
    #[repr(C)]
    struct R {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetParent(hwnd: isize) -> isize;
        fn GetClientRect(hwnd: isize, r: *mut R) -> i32;
    }
    unsafe {
        let parent = GetParent(hwnd);
        if parent == 0 {
            return None;
        }
        let mut r = R { l: 0, t: 0, r: 0, b: 0 };
        (GetClientRect(parent, &mut r) != 0).then(|| ((r.r - r.l).max(0) as u32, (r.b - r.t).max(0) as u32))
    }
}

#[cfg(not(windows))]
fn parent_client_size(_hwnd: isize) -> Option<(u32, u32)> {
    None
}

/// Neither a GPU nor the software renderer could start. Tell the user once; the window stays
/// blank but the app (or the host) keeps running.
fn renderer_failed(err: &str) {
    eprintln!("Tube Foundry: no renderer available: {err}");
    crate::UI_READY.store(true, std::sync::atomic::Ordering::Relaxed);
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        }
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let text = w(&format!(
            "Tube Foundry couldn't start its display: no DirectX 12 / Vulkan graphics, and the Windows software renderer (WARP) wasn't available either.\n\nThe audio keeps working; updating the graphics driver usually fixes the display.\n\nDetails: {err}"
        ));
        unsafe { MessageBoxW(0, text.as_ptr(), w("Tube Foundry").as_ptr(), 0x30 /* MB_ICONWARNING */) };
    }
}

/// Gives the standalone's top-level window the app icon embedded by build.rs (resource id 1), for its
/// title bar and taskbar button; nih-plug's window doesn't set one.
#[cfg(windows)]
fn set_window_icon(handle: RawWindowHandle) {
    let RawWindowHandle::Win32(h) = handle else { return };
    let hwnd = h.hwnd as isize;
    #[link(name = "user32")]
    extern "system" {
        fn GetAncestor(hwnd: isize, flags: u32) -> isize;
        fn LoadImageW(inst: isize, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> isize;
        fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }
    const GA_ROOT: u32 = 2;
    const IMAGE_ICON: u32 = 1;
    const WM_SETICON: u32 = 0x0080;
    unsafe {
        let top = GetAncestor(hwnd, GA_ROOT);
        let module = GetModuleHandleW(std::ptr::null());
        if top == 0 || module == 0 {
            return;
        }
        // MAKEINTRESOURCE(1)
        let id = 1usize as *const u16;
        for (which, cx, cy) in [(1usize, GetSystemMetrics(11), GetSystemMetrics(12)), (0usize, GetSystemMetrics(49), GetSystemMetrics(50))] {
            // ICON_BIG = 1 (SM_CXICON/SM_CYICON), ICON_SMALL = 0 (SM_CXSMICON/SM_CYSMICON)
            let icon = LoadImageW(module, id, IMAGE_ICON, cx, cy, 0);
            if icon != 0 {
                SendMessageW(top, WM_SETICON, which, icon);
            }
        }
        refresh_taskbar_button(top);
    }
}

/// The taskbar takes a window's icon when it first sees the window (before we set ours, so it shows the
/// generic one) and ignores a later WM_SETICON; removing and re-adding the button (ITaskbarList) makes
/// it read the icon again, without hiding the window.
#[cfg(windows)]
unsafe fn refresh_taskbar_button(top: isize) {
    use std::ffi::c_void;
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
        fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> i32;
    }
    const TAIL: [u8; 8] = [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90];
    const CLSID_TASKBAR_LIST: Guid = Guid(0x56FD_F344, 0xFD6D, 0x11D0, TAIL);
    const IID_ITASKBAR_LIST: Guid = Guid(0x56FD_F342, 0xFD6D, 0x11D0, TAIL);
    const COINIT_APARTMENTTHREADED: u32 = 2;
    const CLSCTX_INPROC_SERVER: u32 = 1;
    // fails harmlessly (RPC_E_CHANGED_MODE) if this thread already joined another apartment
    CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
    let mut list: *mut c_void = std::ptr::null_mut();
    if CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBAR_LIST, &mut list) < 0 || list.is_null() {
        return;
    }
    // vtable: QueryInterface, AddRef, Release, HrInit, AddTab, DeleteTab, ...
    let vtbl = *(list as *const *const usize);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
    let hr_init: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(*vtbl.add(3));
    let add_tab: unsafe extern "system" fn(*mut c_void, isize) -> i32 = std::mem::transmute(*vtbl.add(4));
    let delete_tab: unsafe extern "system" fn(*mut c_void, isize) -> i32 = std::mem::transmute(*vtbl.add(5));
    if hr_init(list) >= 0 {
        delete_tab(list, top);
        add_tab(list, top);
    }
    release(list);
}

/// Gives the standalone the app icon in the Dock and the app switcher. A packaged `Jwala.app` already
/// shows `Jwala.icns` (see `rust/packaging/macos`); this also covers running the bare binary.
#[cfg(target_os = "macos")]
fn set_window_icon(_handle: RawWindowHandle) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    const PNG: &[u8] = include_bytes!("../../../assets/appicon/foundry_512.png");
    unsafe {
        let data: *mut Object = msg_send![class!(NSData), dataWithBytes: PNG.as_ptr() length: PNG.len()];
        if data.is_null() {
            return;
        }
        let image: *mut Object = msg_send![class!(NSImage), alloc];
        let image: *mut Object = msg_send![image, initWithData: data];
        if image.is_null() {
            return;
        }
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, setApplicationIconImage: image];
        let _: () = msg_send![image, release];
    }
}

/// Gives the standalone's top-level X11 window the app icon (`_NET_WM_ICON`, for the title bar,
/// taskbar and Alt+Tab) and a `WM_CLASS` of `tube-foundry`/`TubeFoundry`, so desktops that match windows to
/// `.desktop` files (GNOME) pick up the installed `tube-foundry.desktop` icon. nih-plug's window sets neither.
#[cfg(all(unix, not(target_os = "macos")))]
fn set_window_icon(handle: RawWindowHandle) {
    use std::ffi::{c_char, c_int, c_uchar, c_uint, c_ulong, c_void};
    #[link(name = "X11")]
    extern "C" {
        fn XOpenDisplay(name: *const c_char) -> *mut c_void;
        fn XCloseDisplay(dpy: *mut c_void) -> c_int;
        fn XInternAtom(dpy: *mut c_void, name: *const c_char, only_if_exists: c_int) -> c_ulong;
        fn XQueryTree(dpy: *mut c_void, w: c_ulong, root: *mut c_ulong, parent: *mut c_ulong, children: *mut *mut c_ulong, n: *mut c_uint) -> c_int;
        fn XFree(data: *mut c_void) -> c_int;
        fn XChangeProperty(dpy: *mut c_void, w: c_ulong, property: c_ulong, kind: c_ulong, format: c_int, mode: c_int, data: *const c_uchar, n: c_int) -> c_int;
        fn XFlush(dpy: *mut c_void) -> c_int;
    }
    const XA_CARDINAL: c_ulong = 6;
    const XA_STRING: c_ulong = 31;
    const XA_WM_CLASS: c_ulong = 67;
    const PROP_MODE_REPLACE: c_int = 0;
    const PNGS: [&[u8]; 6] = [
        include_bytes!("../../../assets/appicon/foundry_16.png"),
        include_bytes!("../../../assets/appicon/foundry_32.png"),
        include_bytes!("../../../assets/appicon/foundry_48.png"),
        include_bytes!("../../../assets/appicon/foundry_64.png"),
        include_bytes!("../../../assets/appicon/foundry_128.png"),
        include_bytes!("../../../assets/appicon/foundry_256.png"),
    ];

    let view: c_ulong = match handle {
        RawWindowHandle::Xlib(h) => h.window,
        RawWindowHandle::Xcb(h) => h.window as c_ulong,
        _ => return,
    };
    if view == 0 {
        return;
    }
    // _NET_WM_ICON: for each size, width, height, then ARGB pixels; format-32 data is passed to Xlib
    // as C longs, whatever their width
    let mut icon: Vec<c_ulong> = Vec::new();
    for png in PNGS {
        let Ok(img) = image::load_from_memory(png) else { continue };
        let img = img.to_rgba8();
        icon.extend([img.width() as c_ulong, img.height() as c_ulong]);
        icon.extend(img.pixels().map(|p| {
            let [r, g, b, a] = p.0;
            ((a as c_ulong) << 24) | ((r as c_ulong) << 16) | ((g as c_ulong) << 8) | b as c_ulong
        }));
    }
    let class = b"tube-foundry\0TubeFoundry\0";
    unsafe {
        // our own connection: baseview's is busy on its event thread
        let dpy = XOpenDisplay(std::ptr::null());
        if dpy.is_null() {
            return;
        }
        // our view is a child of the standalone's top-level window (which a window manager may
        // already have reparented into its frame, so don't walk further up than that)
        let (mut root, mut parent, mut children, mut n) = (0, 0, std::ptr::null_mut(), 0);
        if XQueryTree(dpy, view, &mut root, &mut parent, &mut children, &mut n) != 0 {
            if !children.is_null() {
                XFree(children as *mut c_void);
            }
            if parent != 0 && parent != root {
                let net_wm_icon = XInternAtom(dpy, c"_NET_WM_ICON".as_ptr(), 0);
                if !icon.is_empty() {
                    XChangeProperty(dpy, parent, net_wm_icon, XA_CARDINAL, 32, PROP_MODE_REPLACE, icon.as_ptr() as *const c_uchar, icon.len() as c_int);
                }
                XChangeProperty(dpy, parent, XA_WM_CLASS, XA_STRING, 8, PROP_MODE_REPLACE, class.as_ptr(), class.len() as c_int);
                XFlush(dpy);
            }
        }
        XCloseDisplay(dpy);
    }
}

#[cfg(not(any(windows, unix)))]
fn set_window_icon(_handle: RawWindowHandle) {}
