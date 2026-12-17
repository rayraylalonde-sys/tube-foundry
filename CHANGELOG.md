# Changelog

All notable changes are recorded here, newest first. Tube Foundry is a fork of Jwala 0.8.0; Jwala's own history is
below the Tube Foundry releases.

## Tube Foundry [1.4.0] - 2026-12-17

### Changed
- **MOLTEN and BLACKIRON tuned against captures of the real amps** (a Soldano SLO-100 on its overdrive channel, and six
  captures of a Marshall JCM800 2203), played with the same guitar. The captures were only used as references, offline.
  - MOLTEN's OVERDRIVE GAIN turns like the real pot: at 5 it saturates where the real amp does. Its tone is within about
    1 dB of the capture at the same settings.
  - BLACKIRON's PREAMP turns like the real pot: about 3.5 is the edge of breakup, 5 crunch, 7 heavy and 10 flat out. It has
    the real amp's 1 nF bright cap, and its tone is within 1.5 to 2 dB of five of the six captures.
  - Saved sounds keep their loudness. **Blackiron Clean**'s PREAMP is now 1.5, so it stays clean.

## Tube Foundry [1.3.0] - 2026-12-17

### Changed
- **Every built-in cabinet is a real recording:** 4x12 V30 (Mesa Oversized), 4x12 OPEN (Hiwatt Maxwatt, replacing
  4x12 CLOSED), 2x12 ALNICO (Vox Alnico Blue), 2x12 V30 (Orange, on the button that was USER IR) and 1x12 OPEN (Marshall
  ST20C, G12M-65). The mic, its place on the cone and its distance still change the sound. **LOAD IR…** loads your own.
- **Credits:** the README names the cabinets and links to Tone3000 for more free IRs.

## Tube Foundry [1.2.0] - 2026-12-17

### Added
- **Eight-track recorder** (was four).
- **Linux installers:** .deb packages for the app and the plugin, a Flatpak, and the zip with `install.sh`.

### Changed
- **INPUT** is a plain input level and **OUTPUT** a plain output level.
- A bigger **HEAD** menu, and FLUX says plainly that it skips the cabinet.
- The README credits Jwala and gvrocksnow, and names Ray-Ray Lalonde and artificialroots.com.

## Tube Foundry [1.1.0] - 2026-12-17

### Changed
- Jwala 0.8.0 becomes Tube Foundry, with its own name, artwork and amp nameplates (BLACKIRON, MOLTEN, FLUX).

---


## [0.8.0] - 2026-12-14

### Added
- **NIGHTJAR amp head (Rust and C#):** a sixth head in the **HEAD** dropdown, listed after the MYNA: a three-channel 100 W head with 6L6s, based on the EVH 5150III 100W 6L6, at 8x oversampling. Each channel is complete: its own GAIN, LOW, MID, HIGH, VOLUME and PRESENCE. There is no master and no resonance.
  - All three channels share LEAD II's input stage.
  - **CHANNEL 1 (clean):** a 470 pF bright cap across its GAIN pot, then one stage.
  - **CHANNEL 2 (crunch):** a stage, then a cold clipper behind a 1M / 47k pad, then a recovery stage. It runs from a light crunch at 2 to high gain at 10.
  - **CHANNEL 3 (lead):** LEAD II's gain stages, with the bass cut ahead of them at about 160 Hz to keep it tight and a shelf after them to restore the lows.
  - Each channel has its own tone stack and its VOLUME is its master. The selected channel's PRESENCE goes into LEAD II's 6L6 power amp with a fixed depth. At noon the three channels sit within about 2 dB of each other.
- **NIGHTJAR panel:** a red lacquer plate with pinstripes over a gloss black 100 W-layout control panel, with a red and white racing stripe running behind the knobs and chrome-framed SELECT buttons.
  - The knobs turn a red pointer over an even printed scale of 11 ticks, all on one row.
  - The **SELECT** buttons light green, blue or red for the selected channel. **STANDBY** rocks down for standby, and **POWER** has a pilot lamp.
- **New parameters:** `amp.CHANNEL` 11, 12 and 13 (NIGHTJAR CLEAN, CRUNCH and LEAD), and `nightjar.CH<n> GAIN / LOW / MID / HIGH / VOLUME / PRESENCE` for n = 1–3. Factory presets **Nightjar Clean**, **Nightjar Crunch**, **Nightjar Rhythm** and **Nightjar Lead** (26 in all).

### Changed
- **Amp page hints and the HEAD dropdown (Rust and C#)** name the amp each head is based on: the KESTREL K-800 the Marshall JCM800 2203, the ORIOLE-100 the Orange Rockerverb 100, the MYNA the Soldano SLO-100 and the NIGHTJAR the EVH 5150III 100W 6L6; ONYX and WREN are marked as original designs.
- **Trademark notice:** the HEAD dropdown has a footer under the list of heads, and the README ends with a trademarks and legal notice section: Soldano and SLO-100 and the other real amps named are trademarks or registered trademarks of their respective owners (e.g. Boutique Amps Distribution), named only to identify the amps studied, and Jwala is not affiliated with or endorsed by them.
- The README describes each head as based on its real amp.
- **README screenshots:** retaken at 0.8.0, with a new one of the NIGHTJAR on the Nightjar Lead preset.

### Version
- Bumped to 0.8.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.7.0] - 2026-12-11

### Added
- **MYNA amp head (Rust and C#):** a fifth head in the **HEAD** dropdown: a two-channel 100 W lead head in the classic high-gain American style, at 8x oversampling.
  - **OVERDRIVE:** the LEAD II channel's circuit-level preamp, unchanged (its input stage is now shared, so the two channels can use the same first valve).
  - **NORMAL:** off the shared input stage, a 470 pF **BRIGHT** cap across the top of the 1M GAIN pot (a treble lift that fades as the pot comes up, about +21 dB at 5 kHz low down), then one gain stage with a partly bypassed cathode: clean low down, breaking up near the top. **CRUNCH** switches in a cold-biased stage (10k unbypassed cathode) behind it.
  - Both channels share LEAD II's tone stack (BASS, MIDDLE, TREBLE) and 6L6 power amp, with PRESENCE and DEPTH in its loop. Each channel's VOLUME is its own master; **MASTER** sets both. **STANDBY** mutes the head with a short fade.
- **MYNA panel:** black tolex, glowing tubes behind polished chrome bars, a clean silver panel with the MYNA logo; only the handle shows above the box. The ten knobs turn a white pointer over printed 0–10 scales; each channel's GAIN and VOLUME sit on one row with the NORMAL / OVERDRIVE slot toggle centred between the pairs; BRIGHT, CRUNCH, STANDBY and POWER toggles and a jewel lamp.
- **New parameters:** `amp.CHANNEL` 9 (MYNA NORMAL) and 10 (MYNA OVERDRIVE), `myna.NORMAL GAIN`, `myna.NORMAL VOLUME`, `myna.OVERDRIVE GAIN`, `myna.OVERDRIVE VOLUME`, `myna.BASS`, `myna.MIDDLE`, `myna.TREBLE`, `myna.PRESENCE`, `myna.DEPTH`, `myna.MASTER`, `myna.BRIGHT` and `myna.CRUNCH`. Factory presets **Myna Clean**, **Myna Crunch** and **Myna Lead** (22 in all).

### Changed
- **KESTREL K-800 face plate:** the grille cloth above the panel is now a polished gunmetal plate cut with fine diagonal grooves, under soft overhead light; the KESTREL badge, panel and controls are unchanged.
- **ORIOLE-100 face plate:** the grille band above the saffron panel is now a glossy black plate with a chevron pattern, and a saffron rail runs under the panel.
- **README screenshots:** the amp pages (ONYX, KESTREL K-800, WREN, ORIOLE-100 and the new MYNA) are retaken at 0.7.0 with the power on, so the lamps are lit and the MYNA's tubes glow.
- **LEAD II retired into the MYNA:** the ONYX's fourth channel was the same circuit as the MYNA's OVERDRIVE channel, so the ONYX now has three channels (CLEAN, CRUNCH, LEAD). Anything saved on LEAD II (`amp.CHANNEL` 4: factory and user presets, the last session, a plugin session in a DAW, host automation) opens on MYNA OVERDRIVE with its knobs carried over: GAIN, BASS, MIDDLE, TREBLE, PRESENCE and DEPTH as they were, MASTER as OVERDRIVE VOLUME with the MYNA's MASTER at 7.5, BRIGHT as the overdrive BRIGHT. Renders of the old LEAD II presets are bit-identical to before. Channel number 4 stays reserved.
- **Presets:** Lead II Rhythm and Lead II Solo are now **Myna Rhythm** and **Myna Solo** (a session saved under the old names finds them); they and **Aggro Lush** use the MYNA's own keys.
- **MYNA BRIGHT** acts on the selected channel: on NORMAL the cap across its gain pot, on OVERDRIVE LEAD II's bright shelf (new parameter `myna.OD BRIGHT`). The MYNA's VOLUME and MASTER now ramp as one, as LEAD II's MASTER did.
- **MYNA tubes follow the power:** they glow while audio runs and go cold when it is switched off, warming up (about 0.8 s) and cooling down (about 0.5 s) over a moment. In a plugin the power is always on, so they stay lit.
- The header's BRIGHT tag shows the selected head's own BRIGHT (the MYNA's selected channel's; none on the ORIOLE-100).

### Fixed
- Switching from the ORIOLE-100 straight to the K-800 now resets the K-800's preamp state.

### Version
- Bumped to 0.7.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.6.0] - 2026-12-07

### Added
- **ORIOLE-100 amp head (Rust and C#):** a fourth head in the **HEAD** dropdown: a two-channel 100 W British head with spring reverb, modelled at circuit level at 8x oversampling. One 12AX7 input stage (1.5k cathode, fully bypassed, so the lows come through at full gain) feeds both channels.
  - **CLEAN:** a Fender-style passive TREBLE / BASS stack (its mid fixed), then the VOLUME pot into a recovery stage, so VOLUME sets both level and how hard that stage is hit: it stays clean and dynamic low down and compresses a little near the top.
  - **DIRTY:** a 470k + 330 pF treble peaker into the 1M GAIN pot (a steep log taper, so the first third of the turn covers the edge of breakup), then a cascade of three 12AX7 stages (a fat 1.8k / 2.2 µF stage, a warm clipper with an unbypassed 6.8k cathode, a last stage with a plate cap taking the fizz off above about 6.5 kHz) into a cathode follower and a BASS / MIDDLE / TREBLE stack whose small mid cap moves its notch up to about 1.2 kHz, so the low mids stay full (thick, low-mid heavy saturation, smooth on top). VOLUME is the channel's master.
  - **REVERB:** a three-spring tank (dispersive all-pass chains in feedback delays: the chirp and drip of a long spring tank, about 3 s of decay) driven by an overdrivable driver stage, shared by both channels.
  - **ATTENUATOR:** a second master for both channels, before four EL34s with light feedback and a fixed presence.
  - **FULL / STANDBY / HALF:** a three-way bat toggle. HALF power drops the plate supply about 100 V: less headroom, more sag, softer and earlier power-amp breakup (`power_amp::EL34_HALF` / `Voicing.EL34Half`). STANDBY mutes the head with a short fade.
- **ORIOLE-100 panel:** black tolex with a saffron control panel; only the handle shows above the box, and it has no feet, so it sits straight on the cab. Its logo reads **ORIOLE-100** in bold slanted lettering. The ten knobs show their full chrome skirts, plain black faces that turn with a clean white pointer, soft shadows on the panel, and an even printed scale of eleven ticks centred on each knob's base, 0 to 10, with 0, 5 and 10 longer. A slot toggle picks **CLEAN** / **DIRTY**, and a bat toggle shows left (HALF), right (FULL) or end-on (STANDBY); both sit on the knob row. A jewel **POWER** lamp (audio on/off) shows lit or unlit. The labels are printed by the page.
- **New parameters:** `amp.CHANNEL` 7 (ORIOLE-100 CLEAN) and 8 (ORIOLE-100 DIRTY), the head's own knobs `oriole.CLEAN VOLUME`, `oriole.CLEAN TREBLE`, `oriole.CLEAN BASS`, `oriole.GAIN`, `oriole.BASS`, `oriole.MIDDLE`, `oriole.TREBLE`, `oriole.VOLUME`, `oriole.ATTENUATOR`, `oriole.REVERB`, and `oriole.HALF`. Existing presets keep their channel numbers.
- **Factory presets:** **Oriole-100 Clean**, **Oriole-100 Crunch** and **Oriole-100 Doom** (DIRTY at half power).
- **C# dev aid:** `Jwala.exe --screenshot out.png oriole` shows the amp page with the ORIOLE-100 head.

### Version
- Bumped to 0.6.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.5.1] - 2026-12-06

### Changed
- **K-800 STANDBY and POWER toggles (Rust and C#):** moved onto the knob row, continuing the knobs' spacing, with their labels on the knob labels' row. Both are now one rounded, tapered chrome lever that comes out of the centre of its bezel in either position.
- **K-800 BRIGHT toggle and input jacks (Rust and C#):** the HIGH and LOW jacks and the BRIGHT toggle now sit on one line, BRIGHT midway between the jacks. BRIGHT is a smaller version of the POWER toggle, shown from the head's art in both positions instead of a drawn lever.
- **K-800 knob scales (Rust and C#):** the uneven print round the seven knobs is replaced by an even scale: eleven ticks, 0 to 10, 30° apart over the knobs' 300° turn, with 0, 5 and 10 longer. Each pointer now turns about its knob's own centre, which is also the scale's.
- **WREN knob scales (Rust and C#):** the uneven ticks and the black index line above each knob are replaced by the same even eleven-tick scale, centred on the whole knob (cap and the skirt showing above it) so it sits evenly round it.
- **ONYX head art (Rust and C#):** the grey strip left between the handle's strap and the top of the box is cut away, so the background shows under the strap.

### Version
- Bumped to 0.5.1 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.5.0] - 2026-11-29

### Added
- **WREN acoustic head (Rust and C#):** the ACOUSTIC channel now has a head of its own, the third entry in the **HEAD** dropdown. It has a light ash wood cabinet (only the leather handle shows above the front edge), a fine grey mesh grille and a chrome script logo, with seven wood knobs (BODY, BASS, MID, TREBLE, AIR, RESO, LEVEL), each with its own grain, ridged skirt and printed ticks, its cap turning with a white mark; small push buttons for **ATTACK** and **DYNAMIC** (a clear pearl button, glowing white when on); brass mini toggles for **DECAY** and **BRIGHT**; and a bright blue **POWER** lamp with a halo. The sound is unchanged: it is still channel 3, so saved presets load as before.
- **WREN cabinet (Rust and C#):** the WREN head stands on a matching cabinet instead of the black one: light ash wood, brass corners, cream piping, rubber feet and the head's own grille cloth.
- **C# dev aid:** `Jwala.exe --screenshot out.png wren` shows the amp page with the WREN head.

### Changed
- **ONYX (Rust and C#):** the original amp head, until now called JWALA in the **HEAD** dropdown, is now **ONYX**; Jwala remains the app's name.
- **ONYX head (Rust and C#):** the ACOUSTIC LED and the DECAY / ATTACK / DYNAMIC switches have moved to the WREN; the panel now has four channel LEDs, and the knobs are spread out over the freed space.
- **HEAD dropdown (Rust and C#):** the amp page's head switch is now a dropdown at the top right, showing the current head's thumbnail and name and opening into a list of every head with a larger thumbnail and a one-line description. A click outside it or **Esc** closes it.
- **K-800 head art (Rust and C#):** the top of the box no longer shows above the front edge; only the handle stands on it, like the ONYX head's.
- **C# dev aid:** `Jwala.exe --screenshot out.png headmenu` shows the amp page with the HEAD dropdown open.

### Version
- Bumped to 0.5.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.4.0] - 2026-11-28

### Added
- **KESTREL K-800 amp head (Rust and C#):** a second head on the amp page, chosen with the new **HEAD** switch at the top right (JWALA / KESTREL K-800; each head remembers its own channel). A 100 W single-channel master-volume lead head in the 2203 circuit family, modelled at circuit level at 8x oversampling: a 2.7k / 0.68 µF first 12AX7 stage, the 470k + 470 pF treble peaker and 1 nF bright cap on the 1M PREAMP pot (a big treble lift at low PREAMP that fades as it comes up), a cold-clipper stage (unbypassed 10k cathode) for the asymmetric, 2nd-harmonic crunch, an 820R third stage, a DC-coupled cathode follower that cuts off on one side, and the JCM800 tone stack.
- **K-800 controls:** **HIGH** and **LOW** input jacks (its channels: click one to plug in; LOW is 6 dB down), a **BRIGHT** mini toggle, PRESENCE, BASS, MIDDLE, TREBLE, MASTER, PREAMP and VOLUME (the rig's OUTPUT), a **STANDBY** toggle that mutes the head with a short fade (new parameter `amp.STANDBY`, saved with presets and host-automatable), and a **POWER** toggle and jewel lamp (audio on/off). Its channels are `amp.CHANNEL` 5 and 6, so existing presets keep their channel numbers.
- **EL34 power amp voicing (K-800):** warmer-biased pentodes with a short grid base, so it breaks up about 3 dB earlier than LEAD II's power amp and more gradually (a softer plate knee); only a few dB of feedback, so the 4x12's low resonance and upper-mid rise come through (+3.7 dB at 90 Hz and +5.2 dB at 3 kHz over 500 Hz, against +1.0 and +3.5 for LEAD II); a transformer that rolls off from 8 kHz; a stiff solid-state supply; PRESENCE in the feedback loop.
- **K-800 faceplate:** the concept render itself (every knob, jack, toggle and the jewel as drawn), with pointers on the knobs, a plug in the selected jack, the BRIGHT lever, and the toggles' down positions and the unlit jewel cut from the same art.
- **Factory presets:** **K-800 Crunch** and **K-800 Boosted Lead** (GREEN DRIVE as a clean boost).
- **C# dev aid:** `Jwala.exe --screenshot out.png kestrel` shows the amp page with the K-800 selected.

### Changed
- **Power amp (Rust and C#):** its part values now come from a voicing (`power_amp::LEAD_II` / `EL34`, C# `Voicing.LeadII` / `EL34`). LEAD II's values are unchanged, so it sounds exactly as before.
- **Cab page art (Rust and C#):** the 4x12, 2x12 and 1x12 baffles are smooth black plastic instead of woven grille cloth, and the speaker frames no longer have chrome screws. The plastic is done in the image with smooth, even light, so the speaker frames sit almost flush with only a thin contact shade, and the cabinet's outer frame casts a soft shadow onto it; the frames are then cleaned with Qwen Image 2.1 edits of each speaker, of which only the frame ring is pasted back, so the cones, surrounds, piping and tolex are the original pixels.

### Version
- Bumped to 0.4.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.3.4] - 2026-11-20

### Added
- **Audio drivers on macOS and Linux (Rust standalone):** ⚙ Settings now offers the drivers each system has. Windows keeps ASIO, WASAPI and DI file; macOS gets Core Audio and DI file; Linux gets ALSA, JACK (PipeWire's JACK support works too) and DI file. Core Audio is the default on macOS and ALSA on Linux. With JACK, the server sets the buffer size, the sample rate and the routing, so its page only shows the input channel. `--audio-test` also accepts `coreaudio`, `alsa` and `jack`.
- **Download progress (Rust standalone):** while an update downloads, the update button and banner show a percentage and a progress bar.

### Changed
- **ASIO is Windows-only (Rust):** the ASIO host is no longer compiled on macOS or Linux. Audio settings saved with a driver this system doesn't have fall back to its default driver and keep the DI file.
- **First start (Rust standalone):** with no saved position, the window opens centred on the primary monitor (Windows and Linux X11).

### Version
- Bumped to 0.3.4 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.3.3] - 2026-11-19

### Added
- **Window position (Rust and C#):** the standalone reopens where it was last closed. If any part of it would be off screen (a monitor unplugged, a lower resolution), it's pulled fully inside the nearest screen's usable area, clear of the taskbar, menu bar, Dock or panels. Windows, macOS and Linux (X11).

### Changed
- **Fonts (Rust and C#):** the UI's fonts are now built into the app, so text looks the same on Windows, macOS and Linux instead of depending on what each system has installed. Segoe UI is replaced by Selawik (its open, same-width substitute), Arial Bold by Arimo Bold, and the symbol font by DejaVu Sans. Pedal names and other text sized to the line height match the old Segoe UI layout.
- **Logo (Rust and C#):** the "Jwala" title in the header and on the splash is now an image rendered from Segoe Script Bold, so it keeps its original look everywhere.

### Version
- Bumped to 0.3.3 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.

## [0.3.2] - 2026-11-18

### Added
- **Startup splash screen:** the standalone shows the fire splash while it loads, then reveals the main window only once it has drawn, so there's no blank or half-painted window at launch. Native on Windows (Rust and C#), macOS (an `NSWindow`) and Linux (an X11 window).

### Changed
- **Tuner page:** new LED dot-matrix display behind a glass screen, on a plain black background. The layout is unchanged (Rust and C#).
- **Knobs:** new chrome knob graphics for the amp and the cab.
- **EQ faders:** chrome fader caps with soft drop shadows, replacing the flat drawn thumbs (Rust and C#).

### Fixed
- **Text on macOS and Linux:** the UI now loads the closest system equivalents of the Windows fonts (picking faces inside macOS `.ttc` collections), so labels no longer go missing off Windows.
- **Updater:** installed VST3/CLAP plugins are now updated on the background download thread instead of during install. Waiting on the admin (UAC) prompt from the UI thread could abort the app.
- **EQ page (C#):** turning EQ ON/OFF now repaints every fader cap and slot glow, not just the switch.

### Version
- Bumped to 0.3.2 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.


## [0.3.1] - 2026-11-16

### Added
- **In-app updater (standalone, Rust):** the standalone checks the GitHub releases page for a newer version. If it finds one, a banner under the header offers **INSTALL**, **SKIP** or **LATER**. ⚙ Settings has a new **UPDATES** row with an **AUTO-UPDATE** on/off toggle and a **CHECK NOW** button. The update zip for your platform is verified against the release's `.sha256` file before anything is replaced. The app then saves its state, swaps itself for the new build and restarts. The old copy is cleaned up on the next launch.
- **Plugin updates:** the in-app updater also updates any VST3/CLAP plugins you already have installed. Plugins in folders that need admin rights are updated through a one-time elevated prompt. A host that has the plugin loaded keeps using the old one until it restarts. After the restart, a note shows the new version and which plugins were updated.
- **App icon on macOS and Linux:** the standalone sets the fire icon at runtime (the Dock on macOS, the window icon on Linux/X11). `rust/build.sh` now packages `Jwala.app` (with `Info.plist` and `.icns`) on macOS, and the binary with `jwala.desktop`, icons and `install-linux.sh` on Linux. The icon set lives in `assets/appicon/`, generated by `tools/make_app_icons.py`.

### Changed
- **Amp cab graphic:** new grille cloth and minor touch-ups to the cab artwork.

### Version
- Bumped to 0.3.1 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.


## [0.3.0] - 2026-11-15

### Added
- **LEAD II channel, phase 4:** two new factory presets, *Lead II Rhythm* and *Lead II Solo*.
- New factory presets: *Aggro Lush* (LEAD II with shimmer reverb and EQ) and *Acoustic Lake* (acoustic channel with shimmer reverb and EQ).
- **TAPE ECHO:** new **DIFFUSE** knob, which blooms the repeats into a wash. Wide pedals can now have up to 8 knobs, laid out 4 per row.
- **SAVE dialog:** the preset name field now has a movable caret. Left/Right, Home/End and Delete work, and you can type or backspace anywhere in the name (Rust).
- Before/after comparison renders in `samples/reverb_compare/` and `samples/cab_compare/`.

### Changed: UI and presets
- **UI is now grayscale:** the knob, header, dialogs, cab, EQ and tuner pages use a neutral gray theme instead of the gold accents (Rust and C#).
- **Factory presets reworked** (Rust and C#). *Modern Metal* and *Soaring Solo* are gone; the 14 factory presets are now Init, Glass Clean, Ambient Shimmer, Classic Crunch, Blues Lead, Lead II Rhythm, Lead II Solo, Aggro Lush, Fuzz Wall, Rodent Grunge, Acoustic 1–3 and Acoustic Lake. *Init* now sets a clean neutral starting point, *Ambient Shimmer* is retuned on the clean channel, and *Glass Clean* adds shimmer.
- **New app icon** (fire icon, `assets/app.ico`, sources in `icons/`). The C# version now uses the same shared icon file, and the old `legacy-csharp/src/app.ico` is deleted.

### Changed: high-quality DSP pass (Rust)
- **CATHEDRAL reverb / shimmer:** rebuilt as a lush stereo hall. It has per-channel pre-delay and input diffusion, and a 16-line Hadamard FDN with allpass diffusers, high damping and a separate low-band decay per line. Line lengths wander slowly. Shimmer is now a phase-aligned octave-up grain shifter fed back into the tank, so it holds a steady octave without warble, and the send scales with decay.
- **TAPE ECHO:** glide, wow, flutter and random speed drift. Repeats run through a tape head model, so they darken and saturate from the first repeat on.
- **RODENT distortion:** now two-stage soft clipping.
- **DOUBLER:** two synthetic takes (one a few cents sharp, one flat) that get retimed note by note, each with its own wandering level and tone. Each take is phase-scrambled so the mono sum doesn't comb, and the image stays centred.
- **SQUEEZE compressor:** smooth sustainer that reads levels from a held peak of a low-cut sidechain, with timing done in dB, so held low notes no longer distort. Release depends on the material (fast after a pick transient, slow after held passages). It has a 12 dB soft knee and keeps a little more of the top end.
- **GREEN DRIVE overdrive:** circuit-modelled mid-hump with a diode feedback clipper and an active tone control.
- **MUFFLER fuzz:** circuit-modelled, with two diode-feedback clipping stages and a scooped passive tone stack.
- **TRI CHORUS:** three voices per side on LFOs spaced 120° apart (one slow, one fast), with per-voice drift, rate-compensated detune and a band-limited wet path.
- **PHASE 6 phaser:** six slightly staggered allpass stages with an exponential sweep that glides per sample. L/R run in quadrature with a slow wander, the resonance loop is band-limited and soft-saturating, and the level stays matched at any mix.
- **Graphic EQ:** nine analog-matched bells (63 Hz–16 kHz). Band gains are solved from the sliders (Välimäki & Liski cascade EQ fit), so the curve follows the sliders to within a fraction of a dB. Slider moves are smoothed and on/off crossfades. The UI curve uses the same response.
- **Cab sim:** zero-latency partitioned convolver (direct head + FFT partitions, one shared input FFT). Built-in cabs are redesigned in the frequency domain with mic-position-dependent cone breakup and a minimum-phase response, plus cabinet reflections and a diffuse tail. Each cab is two speakers × four mic positions blended with a ribbon mic, and the mic position crossfades smoothly.

### Changed: C# version
- Renamed `old-csharp-legacy/` to `legacy-csharp/`.
- Synced the C# version with the Rust version: LEAD II channel, power amp, the high-quality pedals (split into `PedalsPre.cs` / `PedalsPost.cs`), EQ and cab convolver. Renders from the two versions match to float rounding.

### Fixed
- Blurry graphics in the Rust UI. Downscaled assets now use a Lanczos mip chain, sampled as a 2×2 supersample from the next-finer mip, which matches the C# version's GDI+ HighQualityBicubic look without aliasing.
- The taskbar showed the generic icon for the standalone app. The icon is now set before GPU setup and the taskbar button is refreshed, so the taskbar picks it up (Rust).

### Version
- Bumped to 0.3.0 in `rust/Cargo.toml` and `legacy-csharp/src/Jwala.csproj`.


## [0.2.0] - 2026-10-22
- Updated equalizer UI


## [0.1.0] - 2026-10-21
- First Release