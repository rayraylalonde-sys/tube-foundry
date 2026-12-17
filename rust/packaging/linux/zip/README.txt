Tube Foundry 1.4
Guitar amps, pedals, effects and an eight-track recorder for Linux.

Install:  ./install.sh      Remove:  ./install.sh --uninstall
It installs over your current Tube Foundry. Your settings, presets and recordings stay as they are.

NEW IN 1.4
MOLTEN and BLACKIRON were tuned against captures of the real amps (a Soldano SLO-100 and a Marshall JCM800 2203),
played with the same guitar. The knobs now act like the real amps' knobs:
  MOLTEN OVERDRIVE GAIN: at 5 it sounds like the real SLO-100 at 5. It is already fully saturated there, like the
    real one; above 5 it adds more saturation and sustain, not much more distortion.
  BLACKIRON PREAMP: about 3-4 is the edge of breakup, 5 classic crunch, 7 heavy, 10 flat out.
  Low PREAMP settings are brighter, as on the real amp. The "Blackiron Clean" preset is now at 1.5 to stay clean.
Your saved sounds keep their knob settings, so the ones with high gain will sound more driven than before.

NEW IN 1.3
Eight tracks in the recorder, up from four.
INPUT is the level going into the amp: turn it down if it clips. OUTPUT is the level coming out.
Bigger HEAD menu on the amp page.
Every cabinet is a real recorded speaker cabinet, so it sounds right with no download:
  4x12 V30     Mesa Oversized 4x12, Vintage 30s
  4x12 OPEN    Hiwatt open-back 4x12 (replaces 4x12 CLOSED; presets that used it load as OPEN)
  2x12 ALNICO  Vox 2x12, Alnico Blues
  2x12 V30     Orange 2x12, Vintage 30s (where USER IR was)
  1x12 OPEN    Marshall open-back 1x12, Creamback
  LOAD IR...   your own IR file. Once one is loaded the button reads USER IR: click it to switch to your file,
               click it again to load another. Hundreds more free IRs: https://www.tone3000.com/
Drag the mic across the speaker: on the 4x12 OPEN and both 2x12s it moves between real recordings.
Flux is an acoustic guitar, so it skips the cabinet.

RECORDER
Takes are saved in Music/Tube Foundry Recordings; the dry guitar in "Dry guitar" inside it, mixes in "Mixes".
Keys: Space play/stop, R record, Home back to the start.

CREDITS
Tube Foundry is a fork of Jwala by gvrocksnow (github.com/gvrocksnow/jwala-amp-sim), created by Ray-Ray Lalonde
(https://www.artificialroots.com/). Not affiliated with the Jwala project. Thanks to gvrocksnow and the Jwala contributors.
Code: GPL-3.0-or-later (see LICENSE). Source: github.com/rayraylalonde-sys/tube-foundry
Artwork: CC BY-SA. MP3 files are written with LAME (LGPL).
Cabinet IRs: free public IRs shared on Tone3000, credited in the source (assets/ir/SOURCE.md).
Not affiliated with or endorsed by the makers of any amplifier, speaker or microphone named in it.
