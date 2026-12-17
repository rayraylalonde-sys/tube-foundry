//! The standalone app's own audio host: ASIO or WASAPI on Windows, Core Audio on macOS, ALSA or
//! JACK on Linux (all but ASIO through cpal), or a DI recording played through the rig. nih-plug's standalone wrapper still provides the window and parameters (on its
//! silent dummy backend); audio runs here, through the same `Engine` the plugin uses.

#[cfg(windows)]
pub mod asio;
pub mod recorder;
pub mod update;

use crate::params::TubeParams;
use crate::plugin::{Engine, Shared};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Every driver any build knows, so saved settings parse on all of them; `Driver::AVAILABLE` lists
/// the ones this OS offers.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Driver {
    #[cfg_attr(windows, default)]
    Asio,
    Wasapi,
    #[cfg_attr(target_os = "macos", default)]
    CoreAudio,
    #[cfg_attr(not(any(windows, target_os = "macos")), default)]
    Alsa,
    Jack,
    DiFile,
}

impl Driver {
    #[cfg(windows)]
    pub const AVAILABLE: &'static [Driver] = &[Driver::Asio, Driver::Wasapi, Driver::DiFile];
    #[cfg(target_os = "macos")]
    pub const AVAILABLE: &'static [Driver] = &[Driver::CoreAudio, Driver::DiFile];
    #[cfg(not(any(windows, target_os = "macos")))]
    pub const AVAILABLE: &'static [Driver] = &[Driver::Alsa, Driver::Jack, Driver::DiFile];

    pub fn label(self) -> &'static str {
        match self {
            Driver::Asio => "ASIO",
            Driver::Wasapi => "WASAPI",
            Driver::CoreAudio => "CORE AUDIO",
            Driver::Alsa => "ALSA",
            Driver::Jack => "JACK",
            Driver::DiFile => "DI FILE",
        }
    }

    /// The cpal host behind a live-input driver.
    fn cpal_host(self) -> Result<cpal::Host, String> {
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let id = if self == Driver::Jack { cpal::HostId::Jack } else { cpal::HostId::Alsa };
            cpal::host_from_id(id).map_err(|_| format!("{} isn't available on this system", self.label()))
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            let _ = self;
            Ok(cpal::default_host())
        }
    }
}

/// Audio device configuration, saved with the standalone's state.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub driver: Driver,
    pub asio_driver: String,
    pub input_device: String,
    pub output_device: String,
    pub input_channel: usize,
    pub di_file: String,
    /// Samples per block and samples per second asked for (JACK and ALSA).
    pub buffer: u32,
    pub rate: u32,
    /// How much earlier to put recorded takes, for an interface that is slower than it says, in ms.
    pub rec_offset: i32,
}

/// What ⚙ Settings offers.
pub const BUFFERS: [u32; 7] = [32, 64, 96, 128, 256, 512, 1024];
pub const RATES: [u32; 4] = [44100, 48000, 88200, 96000];

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            driver: Driver::default(),
            asio_driver: String::new(),
            input_device: String::new(),
            output_device: String::new(),
            input_channel: 1, // the guitar jack here; an interface with one input uses that
            di_file: String::new(),
            buffer: 128,
            rate: 48000,
            rec_offset: 0,
        }
    }
}

impl AudioSettings {
    /// Saved settings from another OS fall back to this OS's first-run choice (keeping the DI file).
    pub fn for_this_os(self) -> AudioSettings {
        if Driver::AVAILABLE.contains(&self.driver) {
            self
        } else {
            AudioSettings { di_file: self.di_file, ..AudioSettings::first_run() }
        }
    }

    /// First run on macOS / Linux: JACK if a server (or PipeWire in its place) answers, as it shares the interface with
    /// the other apps; otherwise the OS's standard driver (Core Audio / ALSA).
    #[cfg(not(windows))]
    pub fn first_run() -> AudioSettings {
        #[cfg(not(target_os = "macos"))]
        if jack::Client::new("Tube Foundry probe", jack::ClientOptions::NO_START_SERVER).is_ok() {
            return AudioSettings { driver: Driver::Jack, ..Default::default() };
        }
        AudioSettings::default()
    }

    /// First run on Windows: ASIO if a driver is installed (preferring one that matches the default
    /// recording device, e.g. "Focusrite"), otherwise WASAPI.
    #[cfg(windows)]
    pub fn first_run() -> AudioSettings {
        let drivers = asio::drivers();
        if drivers.is_empty() {
            return AudioSettings { driver: Driver::Wasapi, ..Default::default() };
        }
        // score each driver by the words it shares with the default input's name
        // ("Focusrite USB ASIO" vs "Analogue 1 + 2 (Focusrite Usb Audio)" → 2)
        let input = cpal::default_host().default_input_device().and_then(|d| d.name().ok()).unwrap_or_default().to_lowercase();
        let words = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1 && *w != "asio" && *w != "audio").map(String::from).collect::<Vec<_>>();
        let inw = words(&input);
        let score = |d: &asio::DriverEntry| words(&d.name).iter().filter(|w| inw.contains(w)).count();
        let pick = drivers
            .iter()
            .filter(|d| score(d) > 0)
            .max_by_key(|d| score(d))
            .or_else(|| drivers.iter().find(|d| d.name.contains("ASIO4ALL")))
            .unwrap_or(&drivers[0]);
        AudioSettings { driver: Driver::Asio, asio_driver: pick.name.clone(), ..Default::default() }
    }
}

/// Device lists for the settings page.
#[derive(Default, Clone)]
pub struct Devices {
    pub asio: Vec<String>,
    /// Inputs of the OS's standard cpal host (WASAPI / Core Audio / ALSA) with their channel counts.
    pub inputs: Vec<(String, usize)>,
    pub outputs: Vec<String>,
}

pub fn devices() -> Devices {
    let host = cpal::default_host();
    let inputs = host
        .input_devices()
        .map(|it| it.filter_map(|d| Some((d.name().ok()?, d.default_input_config().map(|c| c.channels() as usize).unwrap_or(2)))).collect())
        .unwrap_or_default();
    let outputs = host.output_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    #[cfg(windows)]
    let asio = asio::drivers().into_iter().map(|d| d.name).collect();
    #[cfg(not(windows))]
    let asio = Vec::new();
    Devices { asio, inputs, outputs }
}

enum Cmd {
    Stop,
    Panel,
}

pub struct AudioHost {
    tx: Option<Sender<Cmd>>,
    join: Option<JoinHandle<()>>,
    status: Arc<Mutex<String>>,
    running: Arc<AtomicBool>,
    /// Input channel names of the ASIO driver that is running, if any.
    asio_inputs: Arc<Mutex<(String, Vec<String>)>>,
}

impl Default for AudioHost {
    fn default() -> Self {
        AudioHost {
            tx: None,
            join: None,
            status: Arc::new(Mutex::new("audio stopped".into())),
            running: Arc::new(AtomicBool::new(false)),
            asio_inputs: Arc::new(Mutex::new((String::new(), Vec::new()))),
        }
    }
}

const MAX_BLOCK: usize = 8192;

impl AudioHost {
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn status(&self) -> String {
        self.status.lock().unwrap().clone()
    }

    /// Starts audio with `s`; blocks until the device is running or has failed.
    pub fn start(&mut self, s: &AudioSettings, params: Arc<TubeParams>, shared: Arc<Shared>) -> Result<(), String> {
        self.stop();
        let (tx, rx) = channel();
        let (done_tx, done_rx) = channel::<Result<String, String>>();
        let (s, running, asio_inputs) = (s.clone(), self.running.clone(), self.asio_inputs.clone());
        let join = std::thread::Builder::new()
            .name("foundry audio".into())
            .spawn(move || {
                #[cfg(not(windows))]
                let _ = &asio_inputs;
                let r = match s.driver {
                    #[cfg(windows)]
                    Driver::Asio => run_asio(&s, params, shared, rx, &done_tx, &running, &asio_inputs),
                    Driver::DiFile => run_file(&s, params, shared, rx, &done_tx, &running),
                    #[cfg(not(any(windows, target_os = "macos")))]
                    Driver::Jack => run_jack(&s, params, shared, rx, &done_tx, &running),
                    d if Driver::AVAILABLE.contains(&d) => run_cpal(&s, params, shared, rx, &done_tx, &running),
                    d => Err(format!("{} isn't available on this OS — open ⚙ Settings", d.label())),
                };
                running.store(false, Ordering::Relaxed);
                if let Err(e) = r {
                    let _ = done_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        self.tx = Some(tx);
        self.join = Some(join);
        match done_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(status)) => {
                *self.status.lock().unwrap() = status;
                Ok(())
            }
            Ok(Err(e)) => {
                self.stop();
                *self.status.lock().unwrap() = e.clone();
                Err(e)
            }
            Err(_) => {
                self.stop();
                let e = "the audio device didn't respond".to_string();
                *self.status.lock().unwrap() = e.clone();
                Err(e)
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Cmd::Stop);
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        self.running.store(false, Ordering::Relaxed);
        *self.status.lock().unwrap() = "audio stopped".into();
    }

    /// Opens the running ASIO driver's control panel.
    pub fn control_panel(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Panel);
        }
    }

    #[cfg(not(windows))]
    pub fn asio_inputs(&self, _name: &str) -> Vec<String> {
        Vec::new()
    }

    /// Input channel names for an ASIO driver (from the running driver, or by loading it briefly).
    #[cfg(windows)]
    pub fn asio_inputs(&self, name: &str) -> Vec<String> {
        {
            let cached = self.asio_inputs.lock().unwrap();
            if self.running() && cached.0 == name {
                return cached.1.clone();
            }
        }
        let Some(entry) = asio::drivers().into_iter().find(|d| d.name == name) else { return Vec::new() };
        std::thread::spawn(move || asio::Driver::load(&entry).map(|d| d.input_names()).unwrap_or_default()).join().unwrap_or_default()
    }
}

impl Drop for AudioHost {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Waits for commands, building cab IRs when the audio thread asks. Returns on Stop.
fn control_loop(rx: &Receiver<Cmd>, shared: &Shared, mut on_tick: impl FnMut() -> bool, mut panel: impl FnMut()) {
    loop {
        match rx.recv_timeout(Duration::from_millis(15)) {
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Cmd::Panel) => panel(),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if shared.cab_request.swap(false, Ordering::Relaxed) {
            shared.build_cab();
        }
        if !on_tick() {
            return;
        }
    }
}

/// Tells the recorder which two inputs of the interface its tracks can choose from, and the one to use when they haven't.
fn set_inputs(s: &AudioSettings, shared: &Shared) {
    if let Some(r) = shared.recorder.get() {
        r.default_input.store((s.input_channel & 1) as u32, Ordering::Relaxed);
        r.first_input.store((s.input_channel & !1) as u32, Ordering::Relaxed);
    }
}

/// The rig and the recorder: `l` (and `r`, with `two` inputs) hold the interface's inputs on entry, the sound on return.
fn engine_fn(params: &Arc<TubeParams>, shared: &Arc<Shared>, fs: f64, two: bool) -> impl FnMut(&mut [f32], &mut [f32]) + Send + 'static {
    let mut engine = Engine::new(params.clone(), shared.clone(), fs, MAX_BLOCK);
    let sh = shared.clone();
    let mut deck = shared.recorder.get().map(|r| recorder::Deck::new(r.clone(), fs));
    let mut dry = vec![0.0f32; MAX_BLOCK];
    // which input is heard: 0 the first, 1 the second, going from one to the other without a click
    let mut which = shared.recorder.get().map_or(0.0, |r| r.live_input() as f32);
    move |l: &mut [f32], r: &mut [f32]| {
        let sh = &sh;
        sh.block_size.store(l.len() as u32, Ordering::Relaxed);
        let n = l.len().min(dry.len());
        if two {
            let to = sh.recorder.get().map_or(0.0, |r| r.live_input() as f32);
            for (a, b) in l.iter_mut().zip(r.iter()) {
                which += (to - which).clamp(-1.0 / 128.0, 1.0 / 128.0);
                *a = *a * (1.0 - which) + b * which;
            }
        }
        dry[..n].copy_from_slice(&l[..n]);
        if let Some(d) = &mut deck {
            d.before(&mut l[..n]);
            sh.reamping.store(d.reamping(), Ordering::Relaxed);
        }
        engine.process(l, r, &mut || sh.cab_request.store(true, Ordering::Relaxed));
        if let Some(d) = &mut deck {
            d.process(&dry[..n], &mut l[..n], &mut r[..n]);
        }
    }
}

// ------------------------------------------------------------------ ASIO

#[cfg(windows)]
fn run_asio(
    s: &AudioSettings,
    params: Arc<TubeParams>,
    shared: Arc<Shared>,
    rx: Receiver<Cmd>,
    done: &Sender<Result<String, String>>,
    running: &AtomicBool,
    inputs: &Mutex<(String, Vec<String>)>,
) -> Result<(), String> {
    let entry = asio::drivers().into_iter().find(|d| d.name == s.asio_driver).ok_or_else(|| {
        if s.asio_driver.is_empty() { "no ASIO driver chosen — open ⚙ Settings".to_string() } else { format!("ASIO driver \"{}\" not found", s.asio_driver) }
    })?;
    let mut drv = asio::Driver::load(&entry)?;
    *inputs.lock().unwrap() = (entry.name.clone(), drv.input_names());
    let start = |drv: &mut asio::Driver| -> Result<String, String> {
        let (fs, frames) = (drv.sample_rate(), drv.preferred_buffer());
        let rt = asio::Runtime::new(Box::new(engine_fn(&params, &shared, fs, false)), frames.max(MAX_BLOCK));
        drv.start(s.input_channel, frames, rt)?;
        Ok(format!("ASIO · {} · {:.1} kHz · {} smp", entry.name, fs / 1000.0, frames))
    };
    let status = start(&mut drv)?;
    running.store(true, Ordering::Relaxed);
    let _ = done.send(Ok(status));
    asio::RESET_REQUEST.store(false, Ordering::Relaxed);
    let drv = std::cell::RefCell::new(drv);
    control_loop(
        &rx,
        &shared,
        || {
            // the driver's buffer size or rate changed (usually in its control panel): restart it
            if asio::RESET_REQUEST.swap(false, Ordering::Relaxed) {
                let mut d = drv.borrow_mut();
                d.stop();
                return start(&mut d).is_ok();
            }
            true
        },
        || drv.borrow().control_panel(),
    );
    drv.borrow_mut().stop();
    Ok(())
}

// ------------------------------------------------------------------ WASAPI / Core Audio / ALSA / JACK (cpal)

/// Single-producer single-consumer sample FIFO between the input and output callbacks.
struct Fifo {
    buf: Vec<AtomicU32>,
    w: AtomicUsize,
    r: AtomicUsize,
}

impl Fifo {
    fn new(n: usize) -> Fifo {
        Fifo { buf: (0..n).map(|_| AtomicU32::new(0)).collect(), w: AtomicUsize::new(0), r: AtomicUsize::new(0) }
    }
    fn push(&self, v: f32) {
        let w = self.w.load(Ordering::Relaxed);
        self.buf[w % self.buf.len()].store(v.to_bits(), Ordering::Relaxed);
        self.w.store(w + 1, Ordering::Release);
    }
    fn len(&self) -> usize {
        self.w.load(Ordering::Acquire).saturating_sub(self.r.load(Ordering::Relaxed))
    }
    fn pop(&self) -> f32 {
        let r = self.r.load(Ordering::Relaxed);
        let v = f32::from_bits(self.buf[r % self.buf.len()].load(Ordering::Relaxed));
        self.r.store(r + 1, Ordering::Release);
        v
    }
    fn skip(&self, n: usize) {
        self.r.fetch_add(n, Ordering::AcqRel);
    }
}

fn find_device(host: &cpal::Host, name: &str, input: bool) -> Option<cpal::Device> {
    let found = if input { host.input_devices().ok()?.find(|d| d.name().ok().as_deref() == Some(name)) } else { host.output_devices().ok()?.find(|d| d.name().ok().as_deref() == Some(name)) };
    found.or_else(|| if input { host.default_input_device() } else { host.default_output_device() })
}

/// The device's stereo output at `rate` if it can run there, otherwise its own default.
fn output_config(dev: &cpal::Device, rate: u32) -> Result<cpal::SupportedStreamConfig, String> {
    let def = dev.default_output_config().map_err(|e| e.to_string())?;
    if !cfg!(all(unix, not(target_os = "macos"))) || def.sample_rate().0 == rate {
        return Ok(def); // elsewhere the OS's own settings decide
    }
    let at = dev.supported_output_configs().ok().and_then(|it| {
        it.filter(|c| c.min_sample_rate().0 <= rate && c.max_sample_rate().0 >= rate && matches!(c.sample_format(), cpal::SampleFormat::F32 | cpal::SampleFormat::I32 | cpal::SampleFormat::I16))
            .min_by_key(|c| ((c.channels() as i32 - 2).abs(), c.sample_format() != def.sample_format()))
    });
    Ok(at.map(|c| c.with_sample_rate(cpal::SampleRate(rate))).unwrap_or(def))
}

/// Block size to ask ALSA for; the other systems set their own.
fn buffer_size(n: u32) -> cpal::BufferSize {
    if cfg!(all(unix, not(target_os = "macos"))) && n > 0 { cpal::BufferSize::Fixed(n) } else { cpal::BufferSize::Default }
}

/// Builds an output stream; `fill(l, r)` renders `l.len()` frames of stereo.
fn output_stream(dev: &cpal::Device, rate: u32, buffer: u32, mut fill: impl FnMut(&mut [f32], &mut [f32]) + Send + 'static) -> Result<(cpal::Stream, u32, usize), String> {
    let cfg = output_config(dev, rate)?;
    let fmt = cfg.sample_format();
    let mut config: cpal::StreamConfig = cfg.into();
    config.buffer_size = buffer_size(buffer);
    let ch = config.channels as usize;
    let fs = config.sample_rate.0;
    let mut l = vec![0.0f32; MAX_BLOCK];
    let mut r = vec![0.0f32; MAX_BLOCK];
    fn build<T: SizedSample + FromSample<f32>>(
        dev: &cpal::Device,
        config: &cpal::StreamConfig,
        ch: usize,
        mut render: impl FnMut(usize, &mut dyn FnMut(usize, f32, f32)) + Send + 'static,
    ) -> Result<cpal::Stream, String> {
        dev.build_output_stream(
            config,
            move |data: &mut [T], _| {
                let frames = data.len() / ch;
                render(frames, &mut |i, a, b| {
                    let f = &mut data[i * ch..i * ch + ch];
                    if ch == 1 {
                        f[0] = T::from_sample(0.5 * (a + b));
                    } else {
                        f[0] = T::from_sample(a);
                        f[1] = T::from_sample(b);
                        for x in &mut f[2..] {
                            *x = T::from_sample(0.0);
                        }
                    }
                });
            },
            |e| eprintln!("audio output error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
    }
    let render = move |frames: usize, put: &mut dyn FnMut(usize, f32, f32)| {
        let mut off = 0;
        while off < frames {
            let n = (frames - off).min(MAX_BLOCK);
            fill(&mut l[..n], &mut r[..n]);
            for i in 0..n {
                put(off + i, l[i], r[i]);
            }
            off += n;
        }
    };
    let stream = match fmt {
        cpal::SampleFormat::F32 => build::<f32>(dev, &config, ch, render),
        cpal::SampleFormat::I16 => build::<i16>(dev, &config, ch, render),
        cpal::SampleFormat::I32 => build::<i32>(dev, &config, ch, render),
        cpal::SampleFormat::U16 => build::<u16>(dev, &config, ch, render),
        f => return Err(format!("unsupported output format {f:?}")),
    }?;
    Ok((stream, fs, ch))
}

/// Where the user sets device sample rates.
#[cfg(windows)]
const RATE_SETTINGS: &str = "Windows sound settings";
#[cfg(target_os = "macos")]
const RATE_SETTINGS: &str = "Audio MIDI Setup";
#[cfg(not(any(windows, target_os = "macos")))]
const RATE_SETTINGS: &str = "your sound server's settings (or pick JACK)";

/// Puts input `first` and the one after it in the FIFO, by turns (the same one twice if it is the last).
fn input_stream(dev: &cpal::Device, rate: u32, buffer: u32, first: usize, fifo: Arc<Fifo>) -> Result<cpal::Stream, String> {
    // the input must run at the output's rate (WASAPI shared mode, Core Audio and ALSA hw devices
    // don't resample for us)
    let cfg = dev
        .supported_input_configs()
        .map_err(|e| e.to_string())?
        .filter(|c| c.min_sample_rate().0 <= rate && c.max_sample_rate().0 >= rate)
        .max_by_key(|c| (c.sample_format() == cpal::SampleFormat::F32, c.channels()))
        .map(|c| c.with_sample_rate(cpal::SampleRate(rate)))
        .ok_or_else(|| format!("the input device can't run at {} kHz like the output — set both to the same rate in {RATE_SETTINGS}", rate as f32 / 1000.0))?;
    let fmt = cfg.sample_format();
    let mut config: cpal::StreamConfig = cfg.into();
    config.buffer_size = buffer_size(buffer);
    let ch = config.channels as usize;
    let pick = [first.min(ch - 1), (first + 1).min(ch - 1)];
    fn build<T: SizedSample>(dev: &cpal::Device, config: &cpal::StreamConfig, ch: usize, pick: [usize; 2], fifo: Arc<Fifo>) -> Result<cpal::Stream, String>
    where
        f32: FromSample<T>,
    {
        dev.build_input_stream(
            config,
            move |data: &[T], _| {
                for f in data.chunks(ch) {
                    for p in pick {
                        fifo.push(<f32 as FromSample<T>>::from_sample_(f[p]));
                    }
                }
            },
            |e| eprintln!("audio input error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
    }
    match fmt {
        cpal::SampleFormat::F32 => build::<f32>(dev, &config, ch, pick, fifo),
        cpal::SampleFormat::I16 => build::<i16>(dev, &config, ch, pick, fifo),
        cpal::SampleFormat::I32 => build::<i32>(dev, &config, ch, pick, fifo),
        cpal::SampleFormat::U16 => build::<u16>(dev, &config, ch, pick, fifo),
        f => Err(format!("unsupported input format {f:?}")),
    }
}

/// Live input through cpal: separate input and output streams joined by a FIFO.
fn run_cpal(s: &AudioSettings, params: Arc<TubeParams>, shared: Arc<Shared>, rx: Receiver<Cmd>, done: &Sender<Result<String, String>>, running: &AtomicBool) -> Result<(), String> {
    let host = s.driver.cpal_host()?;
    let out_dev = find_device(&host, &s.output_device, false).ok_or("no output device")?;
    let in_dev = find_device(&host, &s.input_device, true).ok_or("no input device")?;
    let fs = output_config(&out_dev, s.rate)?.sample_rate().0;
    set_inputs(s, &shared);
    let fifo = Arc::new(Fifo::new(1 << 16));
    let mut process = engine_fn(&params, &shared, fs as f64, true);
    let f2 = fifo.clone();
    let (out, fs, _) = output_stream(&out_dev, s.rate, s.buffer, move |l, r| {
        let n = l.len();
        // Keep the input→output latency bounded. Every output block missed leaves one more block of input waiting, and
        // what waits is heard as delay for as long as audio runs: more than two blocks is never needed, so drop it.
        let have = f2.len() / 2;
        if have > n * 3 {
            f2.skip((have - n * 2) * 2);
        }
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            (*a, *b) = if f2.len() > 1 { (f2.pop(), f2.pop()) } else { (0.0, 0.0) };
        }
        process(l, r);
    })?;
    let inp = input_stream(&in_dev, fs, s.buffer, s.input_channel & !1, fifo)?;
    inp.play().map_err(|e| e.to_string())?;
    out.play().map_err(|e| e.to_string())?;
    running.store(true, Ordering::Relaxed);
    let names = (in_dev.name().unwrap_or_default(), out_dev.name().unwrap_or_default());
    let _ = done.send(Ok(format!("{} · {} → {} · {:.1} kHz", s.driver.label(), names.0, names.1, fs as f32 / 1000.0)));
    if let Some(r) = shared.recorder.get() {
        // a block in, up to two waiting between the streams, a block out
        r.latency.store(3 * s.buffer.max(64), Ordering::Relaxed);
        r.offset.store(s.rec_offset as i64 * fs as i64 / 1000, Ordering::Relaxed);
    }
    control_loop(&rx, &shared, || true, || {});
    drop(inp);
    drop(out);
    Ok(())
}

// ------------------------------------------------------------------ JACK

/// What the JACK server tells its clients: it has gone, or it dropped a block.
#[cfg(not(any(windows, target_os = "macos")))]
struct JackNotes {
    gone: Arc<AtomicBool>,
    xruns: Arc<AtomicU32>,
}

#[cfg(not(any(windows, target_os = "macos")))]
impl jack::NotificationHandler for JackNotes {
    fn shutdown(&mut self, _status: jack::ClientStatus, _reason: &str) {
        self.gone.store(true, Ordering::Relaxed);
    }
    fn xrun(&mut self, _: &jack::Client) -> jack::Control {
        self.xruns.fetch_add(1, Ordering::Relaxed);
        jack::Control::Continue
    }
}

/// Live input through JACK, or PipeWire in its place: one client with the input and the outputs, so every block goes in,
/// through the rig and out in the same cycle. (cpal makes a client for each direction, and what it takes to hand samples
/// from one to the other is delay, which grows with every dropped block.)
#[cfg(not(any(windows, target_os = "macos")))]
fn run_jack(s: &AudioSettings, params: Arc<TubeParams>, shared: Arc<Shared>, rx: Receiver<Cmd>, done: &Sender<Result<String, String>>, running: &AtomicBool) -> Result<(), String> {
    // PipeWire reads the block size and rate a client wants from here when it connects
    std::env::set_var("PIPEWIRE_QUANTUM", format!("{}/{}", s.buffer.max(16), s.rate.max(8000)));
    let (client, _) = jack::Client::new("Tube Foundry", jack::ClientOptions::NO_START_SERVER)
        .map_err(|_| "JACK isn't answering — install pipewire-jack (and start Tube Foundry from its menu entry), or pick ALSA in ⚙ Settings".to_string())?;
    let err = |e: jack::Error| e.to_string();
    let input = client.register_port("input_1", jack::AudioIn::default()).map_err(err)?;
    let second = client.register_port("input_2", jack::AudioIn::default()).map_err(err)?;
    let mut left = client.register_port("out_left", jack::AudioOut::default()).map_err(err)?;
    let mut right = client.register_port("out_right", jack::AudioOut::default()).map_err(err)?;
    let names = [input.name().map_err(err)?, second.name().map_err(err)?, left.name().map_err(err)?, right.name().map_err(err)?];
    let fs = client.sample_rate();
    set_inputs(s, &shared);
    let mut process = engine_fn(&params, &shared, fs as f64, true);
    let (mut work_l, mut work_r) = (vec![0.0f32; 8192], vec![0.0f32; 8192]);
    let handler = jack::ClosureProcessHandler::new(move |_: &jack::Client, ps: &jack::ProcessScope| {
        // Work in buffers of our own and hand over finished sound only: when a block runs late the card plays whatever is
        // in the port's buffer, and the levels between the stages are far above the output's.
        let (out_l, out_r) = (left.as_mut_slice(ps), right.as_mut_slice(ps));
        let n = out_l.len().min(work_l.len());
        let (l, r) = (&mut work_l[..n], &mut work_r[..n]);
        l.copy_from_slice(&input.as_slice(ps)[..n]);
        r.copy_from_slice(&second.as_slice(ps)[..n]);
        process(l, r);
        out_l[..n].copy_from_slice(l);
        out_r[..n].copy_from_slice(r);
        out_l[n..].fill(0.0);
        out_r[n..].fill(0.0);
        jack::Control::Continue
    });
    let (gone, xruns) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let active = client.activate_async(JackNotes { gone: gone.clone(), xruns: xruns.clone() }, handler).map_err(err)?;

    // the default interface's ports: the server lists it as "system"
    let c = active.as_client();
    let find = |pat: &str, flags: jack::PortFlags| {
        let named = c.ports(Some(pat), Some("audio"), jack::PortFlags::empty());
        if !named.is_empty() {
            return named;
        }
        let physical = c.ports(None, Some("audio"), flags | jack::PortFlags::IS_PHYSICAL);
        if !physical.is_empty() {
            return physical;
        }
        // virtual devices only: anything but our own ports and the copies of what is being played
        c.ports(None, Some("audio"), flags).into_iter().filter(|p| !names.contains(p) && !p.contains("monitor")).collect()
    };
    let mut capture = find("^system:capture_.*", jack::PortFlags::IS_OUTPUT);
    let mut playback = find("^system:playback_.*", jack::PortFlags::IS_INPUT);
    // the list of ports can still be arriving just after connecting
    for _ in 0..30 {
        if !capture.is_empty() && !playback.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        capture = find("^system:capture_.*", jack::PortFlags::IS_OUTPUT);
        playback = find("^system:playback_.*", jack::PortFlags::IS_INPUT);
    }
    // both of a pair, so every track can choose its own
    for (i, name) in names[..2].iter().enumerate() {
        let from = capture.get((s.input_channel & !1) + i).or(capture.last()).ok_or("JACK has no audio input")?;
        c.connect_ports_by_name(from, name).map_err(err)?;
    }
    if playback.is_empty() {
        return Err("JACK has no audio output".into());
    }
    for (i, name) in names[2..].iter().enumerate() {
        let to = playback.get(i).unwrap_or(&playback[0]);
        c.connect_ports_by_name(name, to).map_err(err)?;
    }

    running.store(true, Ordering::Relaxed);
    let _ = done.send(Ok(format!("JACK · {:.1} kHz", fs as f32 / 1000.0)));
    if let Some(r) = shared.recorder.get() {
        r.offset.store(s.rec_offset as i64 * fs as i64 / 1000, Ordering::Relaxed);
    }
    // the interface's round trip, for lining up takes: the server knows it once the cards run, and it follows the block size
    let round_trip = || {
        let way = |port: &str, t: jack::LatencyType| c.port_by_name(port).map_or(0, |p| p.get_latency_range(t).1);
        let n = way(&names[0], jack::LatencyType::Capture) + way(&names[2], jack::LatencyType::Playback);
        // (one that says nothing has at least its own block each way)
        if n == 0 { 2 * shared.block_size.load(Ordering::Relaxed) } else { n }
    };
    let tick = || {
        if let Some(r) = shared.recorder.get() {
            r.latency.store(round_trip(), Ordering::Relaxed);
        }
        !gone.load(Ordering::Relaxed)
    };
    control_loop(&rx, &shared, tick, || {});
    let n = xruns.load(Ordering::Relaxed);
    if n > 0 {
        eprintln!("JACK: {n} dropped blocks this session");
    }
    let _ = active.deactivate();
    Ok(())
}

// ------------------------------------------------------------------ DI file

fn run_file(s: &AudioSettings, params: Arc<TubeParams>, shared: Arc<Shared>, rx: Receiver<Cmd>, done: &Sender<Result<String, String>>, running: &AtomicBool) -> Result<(), String> {
    if s.di_file.is_empty() {
        return Err("no DI file chosen — open ⚙ Settings".into());
    }
    let mut reader = hound::WavReader::open(&s.di_file).map_err(|e| format!("couldn't open the DI file: {e}"))?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|v| v.unwrap_or(0.0)).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|v| v.unwrap_or(0) as f32 * scale).collect()
        }
    };
    let mono: Vec<f32> = samples.chunks(ch).map(|f| f[0]).collect();
    if mono.is_empty() {
        return Err("the DI file is empty".into());
    }
    let host = cpal::default_host();
    let out_dev = find_device(&host, &s.output_device, false).ok_or("no output device")?;
    let fs = output_config(&out_dev, s.rate)?.sample_rate().0;
    let di = crate::dsp::convolver::resample(&mono, spec.sample_rate, fs);
    let mut process = engine_fn(&params, &shared, fs as f64, false);
    let mut pos = 0usize;
    let (out, _, _) = output_stream(&out_dev, s.rate, s.buffer, move |l, r| {
        for v in l.iter_mut() {
            *v = di[pos];
            pos = (pos + 1) % di.len();
        }
        process(l, r);
    })?;
    out.play().map_err(|e| e.to_string())?;
    running.store(true, Ordering::Relaxed);
    let name = std::path::Path::new(&s.di_file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = done.send(Ok(format!("DI FILE · {name} (looping) · {:.1} kHz", fs as f32 / 1000.0)));
    control_loop(&rx, &shared, || true, || {});
    drop(out);
    Ok(())
}
