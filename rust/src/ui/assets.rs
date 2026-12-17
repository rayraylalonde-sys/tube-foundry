//! Images shared with the legacy C# app (`assets/` at the repo root), embedded in the binary and decoded once per process
//! into premultiplied RGBA mip chains ready for upload.

use std::sync::OnceLock;

macro_rules! assets {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../assets/", $name)) as &[u8])),*]
    };
}

static FILES: &[(&str, &[u8])] = assets![
    "logo_header.png",
    "backdrop.jpg", "faceplate.jpg", "grille.jpg", "tolex.jpg",
    "jewel.png", "knob.png", "pedal_knob.png",
    "amp_head.png", "kestrel_head.png", "kestrel_standby_off.png", "kestrel_power_off.png", "kestrel_jewel_off.png", "kestrel_bright_off.png", "wren_head.png", "wren_cab.png", "wren_knob0.png", "wren_knob1.png", "wren_knob2.png", "wren_knob3.png", "wren_knob4.png", "wren_knob5.png", "wren_knob6.png", "wren_cap0.png", "wren_cap1.png", "wren_cap2.png", "wren_cap3.png", "wren_cap4.png", "wren_cap5.png", "wren_cap6.png", "wren_button_on.png", "wren_button_off.png", "wren_dot.png", "wren_lamp_off.png", "wren_lamp_on.png", "wren_toggle_up.png", "wren_toggle_down.png", "myna_head.png", "myna_head_off.png", "myna_knob0.png", "myna_knob1.png", "myna_knob2.png", "myna_knob3.png", "myna_knob4.png", "myna_knob5.png", "myna_knob6.png", "myna_knob7.png", "myna_knob8.png", "myna_knob9.png", "myna_pointer.png", "myna_lamp_on.png", "myna_lamp_off.png", "myna_channel_up.png", "myna_channel_down.png", "myna_toggle_up.png", "myna_toggle_down.png", "amp_cab.png", "amp_knob.png", "amp_led_green.png", "amp_led_red.png", "amp_led_off.png",
    "cab_412.png", "cab_412_closed.png", "kestrel_cab.png", "knob_iron.png", "cab_212.png", "cab_112.png",
    "mic_57_l0.png", "mic_57_l1.png", "mic_57_l2.png", "mic_57_r0.png", "mic_57_r1.png", "mic_57_r2.png", "mic_421_l0.png", "mic_421_l1.png", "mic_421_l2.png", "mic_421_r0.png", "mic_421_r1.png", "mic_421_r2.png", "mic_609_l0.png", "mic_609_l1.png", "mic_609_l2.png", "mic_609_r0.png", "mic_609_r1.png", "mic_609_r2.png", "mic_121_l0.png", "mic_121_l1.png", "mic_121_l2.png", "mic_121_r0.png", "mic_121_r1.png", "mic_121_r2.png", "mic_414_l0.png", "mic_414_l1.png", "mic_414_l2.png", "mic_414_r0.png", "mic_414_r1.png", "mic_414_r2.png", "stand_joint_l.png", "stand_joint_r.png", "stand_base.png",
    "eq_panel.png", "eq_thumb.png",
    "tuner_glass.jpg", "tuner_sheen.jpg",
    "led_glow.png", "port_left.png", "port_right.png",
    "pastel_comp.png", "pastel_od.png", "pastel_octave.png", "pastel_wah.png", "pastel_doubler.png",
    "pastel_chorus.png", "pastel_phaser.png", "pastel_delay.png", "pastel_reverb.png",
    "knob_comp.png", "knob_od.png", "knob_octave.png", "knob_wah.png", "knob_doubler.png",
    "knob_chorus.png", "knob_phaser.png", "knob_delay.png", "knob_reverb.png",
    "footswitch_comp.png", "footswitch_od.png", "footswitch_octave.png", "footswitch_wah.png", "footswitch_doubler.png",
    "footswitch_chorus.png", "footswitch_phaser.png", "footswitch_delay.png", "footswitch_reverb.png",
    "led_off_comp.png", "led_off_od.png", "led_off_octave.png", "led_off_wah.png", "led_off_doubler.png",
    "led_off_chorus.png", "led_off_phaser.png", "led_off_delay.png", "led_off_reverb.png",
];

/// One decoded image: premultiplied RGBA8 mip levels, largest first.
pub struct Decoded {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<u8>>,
}

fn decode(name: &'static str, bytes: &[u8]) -> Decoded {
    let img = image::load_from_memory(bytes).map(|i| i.to_rgba8()).unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    let (w, h) = img.dimensions();
    let mut level = img;
    // premultiply so filtering never bleeds colour out of transparent pixels
    for p in level.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = ((p[c] as u32 * a + 127) / 255) as u8;
        }
    }
    let mut mips = Vec::new();
    loop {
        let (lw, lh) = level.dimensions();
        mips.push(level.as_raw().clone());
        if lw == 1 && lh == 1 {
            break;
        }
        // Lanczos keeps each level crisp (GDI+'s HighQualityBicubic in the C# app is the reference)
        level = image::imageops::resize(&level, (lw / 2).max(1), (lh / 2).max(1), image::imageops::FilterType::Lanczos3);
    }
    Decoded { name, width: w, height: h, mips }
}

/// All images, decoded in parallel on first use.
pub fn images() -> &'static [Decoded] {
    static CACHE: OnceLock<Vec<Decoded>> = OnceLock::new();
    CACHE.get_or_init(|| {
        std::thread::scope(|s| {
            let handles: Vec<_> = FILES.iter().map(|&(n, b)| s.spawn(move || decode(n, b))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        })
    })
}
