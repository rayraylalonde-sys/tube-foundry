# Jwala: Guitar Amp & Effects Rig

Jwala is a guitar amp simulator with a full signal chain: pedals, a tube amp, a speaker cabinet, a graphic EQ and stereo effects. It runs as a **standalone app** (ASIO or WASAPI on Windows, Core Audio on macOS, ALSA or JACK on Linux) or as a **VST3 / CLAP plugin** in your DAW. It's written in Rust and draws its UI on the GPU.

> **Fully vibecoded:** every line of Jwala, from the DSP to the GPU UI, was written with Claude Opus 5.5 and Claude Fable 5.2.

![Jwala amp page with the MYNA head](docs/screenshots/myna.png)

## Features at a glance

- **Signal chain:** Pedals → Amp → Cab → EQ → Effects, one page per stage.
- **Amp:** six heads. **ONYX** has three tube channels (Clean, Crunch, Lead), an original design. The **KESTREL K-800** is a circuit-modelled single-channel British master-volume lead head with an EL34 power amp, based on the Marshall JCM800 2203. **WREN** is an original **acoustic-guitar simulator** for electric DI. The **ORIOLE-100** is a two-channel British head with spring reverb and a half-power switch, based on the Orange Rockerverb 100. The **MYNA** is a circuit-modelled two-channel high-gain lead head with tubes that glow behind its chrome bars, based on the Soldano SLO-100. The **NIGHTJAR** is a three-channel modern high-gain head with 6L6s, each channel with its own gain, EQ, volume and presence, based on the EVH 5150III 100W 6L6.
- **4 drive and dynamics pedals:** compressor, overdrive, distortion and fuzz.
- **Cabinet:** 3 built-in speaker models or your own impulse response, with a mic you drag across the speaker.
- **9-band graphic EQ** with analog-matched bands and a live response curve.
- **5 stereo effects:** doubler, chorus, phaser, tape echo and a shimmer reverb. Delay and reverb tails keep ringing when switched off.
- **Chromatic tuner** with strobe and adjustable A4 reference.
- **26 factory presets**, user presets, and the last state restored on launch.
- **In-app updates:** the standalone finds new releases and updates itself and your installed plugins.
- **Plugin parameters are host-automatable**, and the DSP runs at **4x oversampling** for the drive stages (8x on the K-800, the ORIOLE-100, the MYNA and the NIGHTJAR).
- Builds for **Windows, macOS and Linux** (the macOS and Linux builds compile in CI but haven't been tested).

## The rig

### Header and global controls

Along the top: the preset selector (◀ ▶ to step, **SAVE** to store your own), **TUNER**, the **INPUT** (±12 dB), noise **GATE** and **OUTPUT** knobs, in/out meters, the power button and **⚙ Settings**. The status readout at the top right shows the audio device, sample rate, buffer size and CPU load. Below it, the **signal chain** bar shows every stage at a glance: which pedals are on, the amp channel, the cab model, a mini EQ curve and the active effects. Click a stage to open its page.

### Pre-amp pedals

![Pedals page](docs/screenshots/pedals.png)

| Pedal | Type | Controls |
|---|---|---|
| **SQUEEZE** | Smooth sustainer with a soft knee and material-dependent release | Sustain, attack, level, parallel blend |
| **GREEN DRIVE** | Circuit-modelled mid-hump overdrive (diode feedback clipper, active tone) | Drive, tone, level |
| **RODENT** | Two-stage soft-clipping distortion | Distortion, filter, volume |
| **MUFFLER** | Circuit-modelled fuzz (two diode-feedback clipping stages, scooped passive tone stack) | Sustain, tone, volume |

Click a footswitch to engage a pedal.

### Amplifier

The **HEAD** dropdown at the top right of the amp page picks the head: **MYNA**, **NIGHTJAR**, **ONYX**, **KESTREL K-800**, **WREN** or **ORIOLE-100**. Each head's hint on the amp page names the amp it's based on (see [Trademarks](#trademarks-and-legal-notice)).

#### MYNA

![The MYNA head on the Myna Lead preset](docs/screenshots/myna.png)

Based on the **Soldano SLO-100**. A two-channel 100 W lead head: black tolex, tubes glowing behind polished chrome bars (they cool to grey glass when the power is off) and a clean silver panel.

- **NORMAL** (GAIN, VOLUME, with **BRIGHT** and **CRUNCH** toggles) and **OVERDRIVE** (GAIN, VOLUME), picked with a slot toggle; a shared **BASS, MIDDLE, TREBLE, PRESENCE, DEPTH** and **MASTER**; **STANDBY** and **POWER** toggles and a jewel lamp.
- **OVERDRIVE** models a high-gain preamp at circuit level: five cascaded 12AX7 stages in real volts, where blocking distortion and bias shift come from the capacitor states (this was ONYX's Lead II channel).
- **NORMAL** shares its input stage, then a 470 pF bright cap across the 1M gain pot (a treble lift that fades as the gain comes up) and one partly bypassed gain stage: clean low down, breaking up near the top. **CRUNCH** switches in a cold-biased stage behind it.
- The one **BRIGHT** toggle acts on the selected channel. Both channels feed the same tone stack and a 6L6 push-pull power amp with an output transformer, speaker load and a negative-feedback loop that **PRESENCE** and **DEPTH** act on, so the amp loosens and brightens when pushed. It runs at 8x oversampling.

#### NIGHTJAR

![The NIGHTJAR head on the Nightjar Lead preset](docs/screenshots/nightjar.png)

Based on the **EVH 5150III 100W 6L6**. A three-channel 100 W head with 6L6s: a red lacquer plate with pinstripes over a gloss black control panel, a red and white racing stripe running behind the knobs, and chrome-framed **SELECT** buttons that light green, blue or red for the selected channel.

- Each of the three channels is complete: its own **GAIN, LOW, MID, HIGH, VOLUME** and **PRESENCE**. There is no master; each channel's VOLUME is its own. A **STANDBY** rocker and a **POWER** switch with a pilot lamp.
- All three share the MYNA's circuit-level input stage. **CHANNEL 1** (clean) is a bright cap across its GAIN pot and one stage. **CHANNEL 2** (crunch) adds a cold clipper and a recovery stage, running from light crunch low down to high gain at the top. **CHANNEL 3** (lead) is the MYNA's high-gain stages with the bass cut ahead of them, so it stays tight, and restored after them.
- The selected channel's PRESENCE acts on a 6L6 push-pull power amp. At noon the three channels sit within about 2 dB of each other. It runs at 8x oversampling.

#### ONYX

![Amp on the Crunch channel](docs/screenshots/amp.png)

An original design, not based on one real amp, with a Marshall-style tone stack.

- **Clean / Crunch / Lead** channels with 2, 3 or 4 triode stages. Each stage has asymmetric grid-conduction clipping and dynamic bias shift, so the amp responds to how hard you pick.
- **GAIN, BASS, MID, TREBLE** (a Marshall-style tone stack), **PRESENCE, DEPTH, MASTER** (drives the push-pull power amp, with supply sag) and a **BRIGHT** switch.
- The **Lead** channel is voiced for a smooth, even high-gain sound: low notes stay tight and the treble comes from the harmonics rather than from fizz.
- Its old fourth channel, **Lead II**, is now the MYNA's **OVERDRIVE** channel: presets and sessions saved on it open there and sound the same.

#### KESTREL K-800

![The KESTREL K-800 head on the K-800 Crunch preset](docs/screenshots/k800.png)

Based on the **Marshall JCM800 2203**. A 100 W single-channel master-volume lead head with a polished gunmetal face plate cut with fine diagonal grooves. ONYX and the KESTREL each remember their own channel.

- **HIGH** and **LOW** input jacks are its channels: click one to plug in (LOW is 6 dB down). The **BRIGHT** mini toggle sits between them.
- **PRESENCE, BASS, MIDDLE, TREBLE, MASTER, PREAMP** and **VOLUME** (the rig's output level), then, continuing the knob row, a **STANDBY** toggle that mutes the head and a **POWER** toggle with the jewel lamp.
- The preamp is modelled at circuit level in real volts, like the MYNA's: a first 12AX7 stage, a treble peaker and a bright cap on the PREAMP pot (a big treble lift at low settings that fades as it comes up), a cold-clipper stage for its asymmetric crunch, a third gain stage, and a cathode follower that clips on one side into the tone stack.
- Its EL34 power amp breaks up earlier and more gradually than the MYNA's 6L6s, and runs only a few dB of feedback, so the 4x12's low thump and upper-mid bark come through. It runs at 8x oversampling.

#### WREN

![The WREN acoustic head on the Acoustic 1 preset](docs/screenshots/acoustic.png)

An original design, not based on a real amp. The acoustic channel's own head: it turns an electric DI into an acoustic guitar. It's a light ash wood head with a fine grey grille, on a matching cabinet with brass corners, cream piping and rubber feet.

- **BODY, BASS, MID, TREBLE, AIR, RESO** and **LEVEL** wood knobs, a brass **BRIGHT** toggle and a **POWER** lamp.
- The cab's speaker is bypassed, and the guitar is heard through a spaced stereo pair of room mics.
- The **DECAY** toggle and the **ATTACK** and **DYNAMIC** push buttons (clear when off, glowing white when on) shape the strings:
  - **DECAY**: shortens the electric's long sustain, the way a real acoustic top absorbs string energy.
  - **ATTACK**: reshapes the first 20 ms of each pick (less pickup spike, more string zing).
  - **DYNAMIC**: harder picking sounds brighter.

#### ORIOLE-100

![The ORIOLE-100 head on the Oriole-100 Crunch preset](docs/screenshots/oriole.png)

Based on the **Orange Rockerverb 100**. A two-channel 100 W British head with spring reverb: black tolex, a glossy black chevron face plate and a saffron panel, its knobs on one row with even printed scales.

- **CLEAN** (VOLUME, TREBLE, BASS) and **DIRTY** (GAIN, BASS, MIDDLE, TREBLE, VOLUME), picked with a slot toggle; each channel's VOLUME is its own master.
- A shared **REVERB** and **ATTENUATOR**, a three-way **HALF / STANDBY / FULL** bat toggle and a jewel **POWER** lamp.
- The preamp is modelled at circuit level in real volts. CLEAN is a Fender-style tone stack before a recovery stage that VOLUME drives, so it stays clean and dynamic low down and compresses a little near the top. DIRTY is a cascade of three 12AX7 stages into a cathode follower and a tone stack with its notch up at about 1.2 kHz, so the low mids stay full: thick, low-mid heavy saturation, smooth on top.
- The **REVERB** is a three-spring tank with the long chirp and drip of a real one. Four EL34s with light feedback follow; **HALF** drops their plate supply about 100 V, for less headroom, more sag and earlier power-amp breakup. It runs at 8x oversampling.

### Cabinet

![Cab page](docs/screenshots/cab.png)

- Speaker models: **4x12 V30**, **2x12 Alnico**, **1x12 Open**, or **USER IR** (load any `.wav` impulse response).
- **Drag the mic** across the speaker, from the dust cap to the cone edge, or use **MIC POS**.
- **DISTANCE** (proximity effect and room), **LOW CUT** and **HIGH CUT**.
- Built-in cabs blend two speakers and four mic positions with a ribbon mic, with cone breakup that depends on mic position, cabinet reflections and a diffuse tail. The mic position crossfades smoothly.
- Zero-latency partitioned convolution.

### Graphic EQ

![EQ page](docs/screenshots/eq.png)

9 octave bands from 63 Hz to 16 kHz (±12 dB each) plus **LEVEL**, in stereo after the cab. The band gains are solved so the curve follows the sliders to within a fraction of a dB, and slider moves are smoothed. The response curve updates live; **FLAT** resets every band. The EQ is off by default.

### Post effects (stereo)

![Effects page](docs/screenshots/effects.png)

| Effect | What it does |
|---|---|
| **DOUBLER** | Fakes a double-tracked part: two takes with drifting timing, pitch, level and tone, spread hard left/right |
| **TRI CHORUS** | Three voices a side on 120°-spaced slow and fast LFOs, with per-voice drift |
| **PHASE 6** | 6 staggered allpass stages, L/R in quadrature, with a soft-saturating resonance loop |
| **TAPE ECHO** | Delay with glide, wow & flutter, a tape head model that darkens and saturates the repeats, **DIFFUSE** to bloom them into a wash, ping-pong spread, ducking and **tap tempo** |
| **CATHEDRAL** | Lush stereo hall: 16-line feedback-delay-network reverb with pre-delay, size, damping and a steady octave-up **shimmer** |

### Tuner

![Tuner](docs/screenshots/tuner.png)

Shows the note, a cents needle, a strobe and the nearest standard-tuning string. The A4 reference goes from 425 to 455 Hz, and the output can be muted while you tune.

## Presets

26 factory presets: **Init, Glass Clean, Ambient Shimmer, Classic Crunch, Blues Lead, K-800 Crunch, K-800 Boosted Lead, Oriole-100 Clean, Oriole-100 Crunch, Oriole-100 Doom, Myna Clean, Myna Crunch, Myna Rhythm, Myna Lead, Myna Solo, Nightjar Clean, Nightjar Crunch, Nightjar Rhythm, Nightjar Lead, Aggro Lush, Fuzz Wall, Rodent Grunge, Acoustic 1, Acoustic 2, Acoustic 3, Acoustic Lake**.

**SAVE** stores your own presets as JSON in `%AppData%\Jwala\presets\`. **Ctrl+←/→** steps through presets.

## Controls

| Action | How |
|---|---|
| Turn a knob | Drag up/down (hold **Shift** for fine control) or use the mouse wheel |
| Reset a knob | Double-click |
| See a knob's value | Hover over it |
| Switch pages | Click the signal chain, or press **1–5** |
| Power on/off | **Space**, the **⏻** button, or the amp's jewel lamp |
| Tuner | **T** (Esc closes it) |
| Resize the window | Drag the bottom-right grip |

## Getting started (standalone)

1. Run `Jwala.exe` (macOS: `Jwala.app`, which you can drag to Applications; Linux: `jwala`, or run `./install-linux.sh` once to add it to your app menu with its icon). A splash screen shows while it loads. Audio starts automatically with your last device. On the first run that's ASIO if a driver is installed (otherwise WASAPI) on Windows, Core Audio on macOS and ALSA on Linux. The status at the top right says why if it can't start.
2. Open **⚙ Settings** to choose the driver, the input/output device and the input channel. For ASIO, buffer size and sample rate come from the driver's control panel, which you can open from Settings. With JACK (PipeWire's JACK support works too), the JACK server sets the buffer size, sample rate and routing, so only the input channel is chosen here. With WASAPI, Core Audio or ALSA, the input and output devices must run at the same sample rate.
3. No guitar handy? Choose **DI file** in Settings to loop a dry recording (`.wav`) through the rig.

If no usable GPU driver is found, the UI is drawn on the CPU instead and the status reads **CPU rendering (no GPU)**. Everything still works, but the window is drawn at 1x and scaled by Windows.

Settings and the last state are saved in `%AppData%\Jwala\jwala-rs.json`.

### Updates

The standalone checks the [releases page](https://github.com/gvrocksnow/jwala-amp-sim/releases/latest) for a newer version. When it finds one, a banner under the header offers **INSTALL**, **SKIP** or **LATER**, and shows a progress bar while the update downloads. The **UPDATES** row in **⚙ Settings** turns **AUTO-UPDATE** on or off and has a **CHECK NOW** button.

The update is checked against the release's `.sha256` file before anything is replaced. Jwala then saves its state, swaps in the new build and restarts. Any VST3/CLAP plugins you've installed are updated too. If they're in a folder that needs admin rights, you'll get a one-time admin prompt. A DAW that already has the plugin loaded keeps the old version until you restart it.

## Plugin

Copy `Jwala.vst3` and/or `Jwala.clap` to your plugin folders, then rescan in your DAW:

| OS | VST3 | CLAP |
|---|---|---|
| Windows | `C:\Program Files\Common Files\VST3` | `C:\Program Files\Common Files\CLAP` |
| macOS | `~/Library/Audio/Plug-Ins/VST3` | `~/Library/Audio/Plug-Ins/CLAP` |
| Linux | `~/.vst3` | `~/.clap` |

Every control is an automatable parameter whose ID is its preset key (`amp.GAIN`, `comp.ON`, `cab.MIC POS`, …), so presets saved in the standalone load in the plugin too.

### macOS: removing the download quarantine

The macOS build is a universal binary (Apple Silicon and Intel) but isn't signed with an Apple Developer ID or notarized, so macOS quarantines it when it's downloaded through a browser. The standalone then shows "can't be opened" or "is damaged", and some DAWs (Logic in particular) won't load or list the plugins. Clear the quarantine once after installing:

```bash
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/Jwala.vst3 ~/Library/Audio/Plug-Ins/CLAP/Jwala.clap
```

For the standalone, run `xattr -dr com.apple.quarantine` on the unzipped `Jwala.app` too, or right-click it and choose **Open** once.

## Building from source

Requires a recent stable [Rust](https://rustup.rs/) toolchain.

```bash
cd rust
cargo build --release
```

On Windows, `rust\build.ps1` builds and packages everything into `rust\dist\` (`Jwala.exe`, `Jwala.vst3`, `Jwala.clap`). On macOS and Linux, `bash rust/build.sh` packages the standalone with its app icon: `Jwala.app` on macOS, or the binary plus `install-linux.sh`, a `.desktop` entry and icons on Linux. The app icons in `assets/appicon/` are rebuilt from `icons/fire_icon_square_v2.svg` with `python tools/make_app_icons.py`. On Linux, install the ALSA/JACK and X11/Vulkan development packages first (see [`.github/workflows/build.yml`](.github/workflows/build.yml) for the exact list). The **Build** GitHub Actions workflow produces Windows, macOS and Linux packages.

> **Note:** The Windows build should work but still may have bugs. The macOS and Linux builds compile, but have not been tested.

### Offline rendering

The standalone can render a file through a preset without opening the UI:

```bash
Jwala.exe --render in.wav out.wav "Classic Crunch" amp.GAIN=0.7 ir=my_cab.wav
```

`key=value` pairs override preset parameters, and `ir=` sets the USER IR (used with `cab.MODEL=3`). Other dev flags: `--no-audio` (start without opening a device) and `--audio-test list | asio "<driver>" [input] | wasapi | coreaudio | alsa | jack [input]`.

## Under the hood

- **Framework:** [nih-plug](https://github.com/robbert-vdh/nih-plug) for VST3/CLAP. The DSP in `rust/src/dsp/` is independent of the plugin layer.
- **UI:** a custom **wgpu** renderer. One instanced shader draws every primitive (rounded rects, mipmapped images, glyph-atlas text, glows, lines); pedal and knob soft shadows are real GPU blur passes, cached until the layout changes.
- **Fonts:** embedded (in the C# version too), so the UI looks the same on every platform: Selawik (Segoe UI's open substitute) and Arimo Bold (for Arial Bold), both SIL OFL, with DejaVu Sans for symbols. Licences are in `assets/fonts/`. The "Jwala" title is a pre-rendered Segoe Script image (`assets/logo_*.png`); regenerate it on Windows with `cargo test --lib bake_logo -- --ignored --nocapture`.
- **Amp DSP:** 4x oversampled pedals, preamp, tone stack and power amp (8x for the K-800, the ORIOLE-100, the MYNA and the NIGHTJAR, whose triodes use the Koren plate-current model); the tone stack uses the Yeh & Smith circuit discretization. The circuit-level power amp takes its part values from a voicing: cold-biased beam tetrodes under heavy feedback for the MYNA and the NIGHTJAR, EL34s with light feedback for the K-800 and the ORIOLE-100 (with a lower plate supply at HALF power). The ORIOLE-100's spring reverb is three delay lines with dispersive all-pass chains in their loops, so each return is smeared into a chirp.
- **Reverb:** a 16-line Hadamard feedback delay network with allpass diffusers, slowly wandering line lengths and a phase-aligned octave-up grain shifter for the shimmer.
- **EQ:** the band gains are fitted with the Välimäki & Liski cascade graphic-EQ method.
- **Cab:** a zero-latency partitioned convolver (direct head plus FFT partitions sharing one input FFT).
- **Acoustic sim:** corrects the magnetic pickup's coil resonance, adds string sparkle with a level-independent 2nd-harmonic exciter, then convolves with a synthetic modal body IR plus air-cavity and top-plate resonators. Its tone was matched against a real acoustic recording.
- `legacy-csharp/` holds the original C# / .NET 8 / NAudio version of the app. It's kept in step with the Rust version (the KESTREL K-800, the ORIOLE-100, the MYNA, the NIGHTJAR, the high-quality pedals, EQ and cab), and offline renders from the two match to float rounding for every factory preset.
- See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

## License

Code: [GPL-3.0](LICENSE). Artwork in `assets/`: [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

## Trademarks and legal notice

Soldano and SLO-100 are trademarks or registered trademarks of their respective owners (e.g. Boutique Amps Distribution). Marshall and JCM800, Orange and Rockerverb, EVH and 5150III, Fender, Ibanez and every other reference to a real amplifier, guitar or company in this project and in the app are likewise trademarks or registered trademarks of their respective owners. They are named only to identify the amps whose sound and circuits were studied in building Jwala's own models; the heads have their own names, artwork and panels. Jwala is not affiliated with, sponsored by or endorsed by any of these companies. The app shows the same notice at the foot of the amp page's **HEAD** dropdown.
