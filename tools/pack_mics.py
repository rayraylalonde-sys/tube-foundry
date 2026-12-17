"""Trims the renders of mics.py into assets/ and writes their anchors to rust/src/ui/mic_art.rs.   python pack.py RENDERS REPO"""
import sys, json, numpy as np
from PIL import Image
src, repo = sys.argv[1:3]; rows = {}
def take(n):
    im = Image.open(f'{src}/{n}.png'); a = np.array(im)[..., 3] > 2; ys, xs = np.where(a.any(1))[0], np.where(a.any(0))[0]
    x0, y0, x1, y1 = xs[0] - 2, ys[0] - 2, xs[-1] + 3, ys[-1] + 3
    assert x0 >= 0 and y0 >= 0 and x1 <= im.width and y1 <= im.height, (n, 'touches the edge of its frame', x0, y0, x1, y1)
    im.crop((x0, y0, x1, y1)).save(f'{repo}/assets/{n}.png'); h, b = json.load(open(f'{src}/{n}.json'))
    return f'Art {{ img: "{n}.png", size: ({x1-x0}.0, {y1-y0}.0), head: ({h[0]-x0:.1f}, {h[1]-y0:.1f}), boom: ({b[0]-x0:.1f}, {b[1]-y0:.1f}) }}'
out = ['//! The mic and stand renders (tools/mics.py): written by tools/pack_mics.py.', '', "/// A trimmed render: its size, the point that goes on the target (a mic's capsule), and where the boom joins, in its pixels.",
       'pub struct Art {', "    pub img: &'static str,", '    pub size: (f32, f32),', '    pub head: (f32, f32),', '    pub boom: (f32, f32),', '}', '',
       '/// By type (`spec::MICS`), side (left, right) and how far off axis it is turned (0, 30, 60 degrees).', 'pub const MICS: [[[Art; 3]; 2]; 5] = [']
names = []
for k in ('57', '421', '609', '121', '414'):
    out.append('    [')
    for s in 'lr':
        out.append('        ['); 
        for i in range(3): n = f'mic_{k}_{s}{i}'; names.append(n); out.append(f'            {take(n)},')
        out.append('        ],')
    out.append('    ],')
out += ['];', '/// The boom clutch, left and right: `head` is its centre.', 'pub const JOINT: [Art; 2] = [', f'    {take("stand_joint_l")},', f'    {take("stand_joint_r")},', '];',
        "/// The tripod: `head` is the top of its stub of pole, `boom` the floor.", f'pub const BASE: Art = {take("stand_base")};', '']
open(f'{repo}/rust/src/ui/mic_art.rs', 'w').write('\n'.join(out))
names += ['stand_joint_l', 'stand_joint_r', 'stand_base']
p = f'{repo}/rust/src/ui/assets.rs'; s = open(p).read()
if 'mic_57_l0' not in s: s = s.replace(' "cab_mic.png",', '\n    ' + ' '.join(f'"{n}.png",' for n in names)); open(p, 'w').write(s)
