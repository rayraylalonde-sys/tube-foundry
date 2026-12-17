# Tube Foundry

Guitar amps, pedals, effects and an eight-track recorder for Linux. Tube Foundry runs as a **standalone app** (JACK or ALSA, including PipeWire's JACK) with the recorder built in, and as a **VST3 / CLAP plugin** for your DAW without the recorder. It is written in Rust and draws its interface on the GPU.

![Tube Foundry with the MOLTEN head](docs/screenshots/tube-foundry.png)

## Credits

**Tube Foundry is a fork of [Jwala](https://github.com/gvrocksnow/jwala-amp-sim) by gvrocksnow, created by Ray-Ray Lalonde ([artificialroots.com](https://www.artificialroots.com/)).** It is not affiliated with or distributed by the Jwala project, and you won't find it on Jwala's website or releases page: get Tube Foundry from this repository's releases. Thanks to gvrocksnow and the Jwala contributors, whose amp models, DSP, interface and artwork it is built on.

Tube Foundry started from Jwala 0.8.0 (commit `614bd0b`). That history is kept in this repository, and Jwala's own README is in [docs/JWALA-README.md](docs/JWALA-README.md).

## What's in it

- **Amps:** **MOLTEN** (modern high gain), **BLACKIRON** (classic crunch) and **FLUX** (turns an electric guitar into a miked acoustic).
- **Pedals:** compressor, overdrive, octave, wah and more, and **effects:** doubler, chorus, phaser, delay and reverb.
- **Cabinets:** five real speaker cabinets, recorded: 4x12 V30, 4x12 OPEN, 2x12 ALNICO, 2x12 V30 and 1x12 OPEN, with two mics you place on the speakers. Or load your own impulse response with **LOAD IR…**.
  - **More free IRs:** [Tone3000](https://www.tone3000.com/) has hundreds of cabinet IRs that players upload for free. Download any `.wav` IR there and load it with **LOAD IR…** on the cabinet page.
- **9-band graphic EQ** and a **chromatic tuner**.
- **INPUT** sets the level going into the rig, **GATE** the noise gate, **OUTPUT** the level coming out.
- **Recorder (standalone only):** eight tracks. Every take keeps its amp and effects, so you can change the sound after you play. Slide, trim, loop, cut, copy and paste takes, snap them to the beat and undo any of it. **MIX** makes one stereo WAV or MP3.
  - Takes are saved in `~/Music/Tube Foundry Recordings`, the dry guitar in its `Dry guitar` folder and mixes in `Mixes`. An edited take is saved next to the original as `… edited.wav`; the original is never changed.
  - Keys: **Space** play/stop, **R** record, **Home** back to the start.
- Settings live in `~/.config/Tube Foundry`.

## Building from source

Install Rust from [rustup.rs](https://rustup.rs/) and the build libraries (Ubuntu / Kubuntu / Debian names):

```bash
sudo apt install pkg-config libasound2-dev libjack-jackd2-dev libx11-dev libx11-xcb-dev libxcursor-dev libxrandr-dev libxcb1-dev libxcb-icccm4-dev libxcb-dri2-0-dev libgl1-mesa-dev libvulkan-dev
```

Then:

```bash
cd rust
cargo build --release
```

The standalone app and the plugin (`libjwala_plugin.so`, the source still uses Jwala's crate names) end up in `rust/target/release/`.

`tools/foundry_art.py` repaints Jwala's amp, pedal and cabinet art with Tube Foundry's nameplates, and `tools/mics.py` renders the microphones and stands in Blender. The finished images are committed in `assets/`, so you don't need either to build.

## License

Tube Foundry is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License, version 3 or (at your option) any later version. See [LICENSE](LICENSE).

- **Code:** GPL-3.0-or-later. Copyright © gvrocksnow and the Jwala contributors; changes copyright © 2026 Ray-Ray Lalonde.
- **Artwork** in `assets/`: [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Most of it is Jwala's, repainted by Ray-Ray Lalonde with new nameplates; the microphones and stands were rendered in Blender for Tube Foundry.
- **Fonts:** Selawik, Arimo and DejaVu Sans (in the app), and Oswald, Alfa Slab One, Russo One and Lobster (in the artwork), all under the SIL Open Font License or similar free licenses; see `assets/fonts/`.
- **MP3 export** uses LAME (LGPL), built in from its source.
- **Cabinet IRs** in `assets/ir/`: free public recordings shared on [Tone3000](https://www.tone3000.com/), credited in [assets/ir/SOURCE.md](assets/ir/SOURCE.md). They keep their creators' own terms and are not covered by the GPL.

## Trademarks

Soldano, Marshall, Orange, EVH, Fender, Mesa/Boogie, Hiwatt, Vox, Celestion and every other real amplifier, guitar or company named in this project or in the app are trademarks of their respective owners. They are named only to identify the amps whose sound and circuits were studied; Tube Foundry's heads have their own names, artwork and panels. Tube Foundry is not affiliated with, sponsored by or endorsed by any of these companies, nor by the Jwala project.
