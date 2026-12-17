//! The mic and stand renders (tools/mics.py): written by tools/pack_mics.py.

/// A trimmed render: its size, the point that goes on the target (a mic's capsule), and where the boom joins, in its pixels.
pub struct Art {
    pub img: &'static str,
    pub size: (f32, f32),
    pub head: (f32, f32),
    pub boom: (f32, f32),
}

/// By type (`spec::MICS`), side (left, right) and how far off axis it is turned (0, 30, 60 degrees).
pub const MICS: [[[Art; 3]; 2]; 5] = [
    [
        [
            Art { img: "mic_57_l0.png", size: (501.0, 281.0), head: (469.5, 213.0), boom: (207.2, 268.2) },
            Art { img: "mic_57_l1.png", size: (549.0, 296.0), head: (522.5, 239.0), boom: (236.8, 282.8) },
            Art { img: "mic_57_l2.png", size: (575.0, 304.0), head: (550.5, 253.0), boom: (252.7, 290.9) },
        ],
        [
            Art { img: "mic_57_r0.png", size: (501.0, 281.0), head: (31.5, 213.0), boom: (293.8, 268.2) },
            Art { img: "mic_57_r1.png", size: (548.0, 296.0), head: (26.5, 239.0), boom: (312.2, 282.8) },
            Art { img: "mic_57_r2.png", size: (575.0, 304.0), head: (24.5, 253.0), boom: (322.3, 290.9) },
        ],
    ],
    [
        [
            Art { img: "mic_421_l0.png", size: (561.0, 313.0), head: (523.5, 239.0), boom: (212.8, 300.6) },
            Art { img: "mic_421_l1.png", size: (613.0, 329.0), head: (582.5, 268.0), boom: (243.9, 316.0) },
            Art { img: "mic_421_l2.png", size: (638.0, 337.0), head: (613.5, 283.0), boom: (260.4, 324.0) },
        ],
        [
            Art { img: "mic_421_r0.png", size: (561.0, 313.0), head: (37.5, 239.0), boom: (348.2, 300.6) },
            Art { img: "mic_421_r1.png", size: (613.0, 329.0), head: (30.5, 268.0), boom: (369.1, 316.0) },
            Art { img: "mic_421_r2.png", size: (638.0, 337.0), head: (24.5, 283.0), boom: (377.6, 324.0) },
        ],
    ],
    [
        [
            Art { img: "mic_609_l0.png", size: (264.0, 522.0), head: (183.5, 80.0), boom: (17.9, 350.0) },
            Art { img: "mic_609_l1.png", size: (256.0, 523.0), head: (183.5, 81.0), boom: (17.9, 351.0) },
            Art { img: "mic_609_l2.png", size: (244.0, 523.0), head: (183.5, 81.0), boom: (17.9, 351.0) },
        ],
        [
            Art { img: "mic_609_r0.png", size: (264.0, 522.0), head: (80.5, 80.0), boom: (246.1, 350.0) },
            Art { img: "mic_609_r1.png", size: (256.0, 523.0), head: (72.5, 81.0), boom: (238.1, 351.0) },
            Art { img: "mic_609_r2.png", size: (244.0, 523.0), head: (60.5, 81.0), boom: (226.1, 351.0) },
        ],
    ],
    [
        [
            Art { img: "mic_121_l0.png", size: (264.0, 706.0), head: (204.5, 141.0), boom: (17.6, 484.4) },
            Art { img: "mic_121_l1.png", size: (264.0, 706.0), head: (204.5, 141.0), boom: (17.6, 484.4) },
            Art { img: "mic_121_l2.png", size: (264.0, 706.0), head: (204.5, 141.0), boom: (17.6, 484.4) },
        ],
        [
            Art { img: "mic_121_r0.png", size: (264.0, 706.0), head: (59.5, 141.0), boom: (246.4, 484.4) },
            Art { img: "mic_121_r1.png", size: (264.0, 706.0), head: (59.5, 141.0), boom: (246.4, 484.4) },
            Art { img: "mic_121_r2.png", size: (264.0, 706.0), head: (59.5, 141.0), boom: (246.4, 484.4) },
        ],
    ],
    [
        [
            Art { img: "mic_414_l0.png", size: (310.0, 620.0), head: (215.5, 104.0), boom: (17.9, 446.2) },
            Art { img: "mic_414_l1.png", size: (304.0, 621.0), head: (215.5, 105.0), boom: (17.9, 447.2) },
            Art { img: "mic_414_l2.png", size: (295.0, 621.0), head: (215.5, 105.0), boom: (17.9, 447.2) },
        ],
        [
            Art { img: "mic_414_r0.png", size: (310.0, 620.0), head: (94.5, 104.0), boom: (292.1, 446.2) },
            Art { img: "mic_414_r1.png", size: (303.0, 621.0), head: (87.5, 105.0), boom: (285.1, 447.2) },
            Art { img: "mic_414_r2.png", size: (295.0, 621.0), head: (79.5, 105.0), boom: (277.1, 447.2) },
        ],
    ],
];
/// The boom clutch, left and right: `head` is its centre.
pub const JOINT: [Art; 2] = [
    Art { img: "stand_joint_l.png", size: (205.0, 222.0), head: (149.0, 56.0), boom: (149.0, 218.0) },
    Art { img: "stand_joint_r.png", size: (205.0, 222.0), head: (56.0, 56.0), boom: (56.0, 218.0) },
];
/// The tripod: `head` is the top of its stub of pole, `boom` the floor.
pub const BASE: Art = Art { img: "stand_base.png", size: (658.0, 469.0), head: (336.0, 3.0), boom: (336.0, 408.0) };
