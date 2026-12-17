"""Tube Foundry artwork: nameplates on the three heads, the black panel on Blackiron, and the header logo."""
import sys, numpy as np, cv2
from PIL import Image, ImageDraw, ImageFont
A = sys.argv[1]; SRC = sys.argv[2]; F = '/tmp/tff/'
rng = np.random.default_rng(7)
def load(n): return np.asarray(Image.open(f'{SRC}/{n}.png').convert('RGBA')).astype(np.float32)
def save(a, n): Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).save(f'{A}/{n}.png')
def blur(a, s): return cv2.GaussianBlur(a, (0, 0), s)
def lerp(a, b, t): return a + (b - a) * t
def over(dst, rgb, al, x, y):
    h, w = al.shape; d = dst[y:y+h, x:x+w, :3]; d[:] = d * (1 - al[..., None]) + rgb * al[..., None]
def ramp(t, stops):
    xs = [s[0] for s in stops]; return np.stack([np.interp(t, xs, [s[1][k] for s in stops]) for k in range(3)], -1).astype(np.float32)

def text_mask(text, font, px, size, spacing=0.0, skew=0.0, cy=0.5):
    """White-on-black glyph mask, centred by its ink in `size` (w, h)."""
    f = ImageFont.truetype(F + font, int(px)); w, h = size
    im = Image.new('L', (w * 2, h * 2)); d = ImageDraw.Draw(im); x = w * 0.2; y = h * 0.4
    if spacing:
        for i, c in enumerate(text):
            d.text((x, y), c, 255, font=f); x += f.getlength(text[i:i+2]) - (f.getlength(text[i+1]) if i + 1 < len(text) else 0) + spacing
    else: d.text((x, y), text, 255, font=f)
    if skew: im = im.transform(im.size, Image.AFFINE, (1, skew, -skew * h, 0, 1, 0), Image.BICUBIC)
    b = im.getbbox(); g = im.crop(b); o = Image.new('L', (w, h)); o.paste(g, ((w - g.width) // 2, int(h * cy - g.height / 2)))
    if g.width > w: print('too wide', text, g.width, w)
    return np.asarray(o).astype(np.float32) / 255

def relief(mask, bevel, soft):
    """Surface shading (0..~2, flat = 1) of a raised shape lit from the upper left, and the specular part."""
    d = cv2.distanceTransform((mask > 0.5).astype(np.uint8), cv2.DIST_L2, 5)
    t = np.clip(d / bevel, 0, 1); z = blur(np.sqrt(1 - (1 - t) ** 2) * bevel, soft)
    gx, gy = cv2.Sobel(z, cv2.CV_32F, 1, 0, scale=1/8), cv2.Sobel(z, cv2.CV_32F, 0, 1, scale=1/8)
    n = 1 / np.sqrt(gx * gx + gy * gy + 1); L = np.array([-0.45, -0.68, 0.58]); L = L / np.linalg.norm(L)
    s = (-gx * L[0] - gy * L[1] + L[2]) * n
    H = L + [0, 0, 1]; H = H / np.linalg.norm(H); sp = np.clip((-gx * H[0] - gy * H[1] + H[2]) * n, 0, 1) ** 40
    return np.clip(s / L[2], 0, 2.2), sp

def rrect(w, h, x0, y0, x1, y1, r):
    im = Image.new('L', (w, h)); ImageDraw.Draw(im).rounded_rectangle((x0, y0, x1, y1), r, fill=255); return np.asarray(im).astype(np.float32) / 255
def down(a, w, h): return cv2.resize(a, (w, h), interpolation=cv2.INTER_AREA)

K = 4
def cast(w, h, blob): return blur(cv2.resize(rng.normal(size=(h // blob + 1, w // blob + 1)).astype(np.float32), (w, h), interpolation=cv2.INTER_CUBIC), 1.5)

def plate(w, h, rad, base, rough, rim, margin=12):
    """A thick cast plate with a raised rim and a rivet in each corner. Returns rgb, alpha, shadow at K x."""
    W, H = w * K, h * K; m = margin * K
    body = rrect(W, H, m, m, W - m, H - m, rad * K); inner = rrect(W, H, m + 6*K, m + 6*K, W - m - 6*K, H - m - 6*K, max(rad - 4, 1) * K)
    s1, sp1 = relief(body, 2.5 * K, 2); s2, sp2 = relief(np.clip(body - inner, 0, 1), 2.6 * K, 2)
    tex = 1 + rough * cast(W, H, 5) + rough * 0.7 * cast(W, H, 11); y = np.linspace(1.18, 0.82, H, dtype=np.float32)[:, None]
    rgb = np.array(base, np.float32)[None, None] * (tex * y * s1)[..., None] + sp1[..., None] * 25
    ring = np.clip(body - inner, 0, 1)[..., None]; rgb = rgb * (1 - ring) + ring * (np.array(rim, np.float32) * (s2 * (0.5 + 0.5 * tex))[..., None] + sp2[..., None] * 90)
    ao = blur(inner, 5) ; rgb *= (1 - 0.35 * np.clip(inner - (ao - 0.5) * 2, 0, 1))[..., None]
    for cx in (m + 17*K, W - m - 17*K):
        for cy in (m + 17*K, H - m - 17*K) if h > 80 else (H / 2,):
            c = np.zeros((H, W), np.uint8); cv2.circle(c, (int(cx), int(cy)), int(4.4 * K), 255, -1, cv2.LINE_AA); c = c.astype(np.float32) / 255
            rgb *= (1 - 0.6 * np.clip(blur(np.roll(c, 5, 0), 5), 0, 1))[..., None]; s, sp = relief(c, 4.2 * K, 1.5)
            rgb = rgb * (1 - c[..., None]) + c[..., None] * (np.array(rim, np.float32) * s[..., None] + sp[..., None] * 110)
    sh = blur(np.roll(np.roll(body, 5 * K, 0), 3 * K, 1), 4 * K) * 0.8
    return rgb, body, sh

def raised(rgb, mask, stops, bevel, spec, shadow=0.8, off=(2, 3)):
    H = mask.shape[0]; ys = np.where(mask.max(1) > 0.5)[0]; t = np.clip((np.arange(H) - ys[0]) / (ys[-1] - ys[0]), 0, 1).astype(np.float32)
    sh = blur(np.roll(np.roll(mask, off[1] * K, 0), off[0] * K, 1), 1.6 * K) * shadow; rgb = rgb * (1 - sh[..., None])
    s, sp = relief(mask, bevel * K, 1.4); col = ramp(t, stops)[:, None] * (0.35 + 0.65 * s)[..., None] + sp[..., None] * spec
    return rgb * (1 - mask[..., None]) + col * mask[..., None]

def mount(img, x, y, w, h, rgb, al, sh):
    over(img, np.zeros((h, w, 3), np.float32), down(sh, w, h), x, y); over(img, np.clip(down(rgb, w, h), 0, 255), down(al, w, h), x, y)

BRASS = [(0, (250, 218, 150)), (0.45, (214, 166, 92)), (0.55, (170, 120, 60)), (1, (226, 178, 104))]
CREAM = np.array([236, 220, 184], np.float32)
def foundry_mark(img, cx, cy, px, col, a=1.0):
    w, h = 260, 30; m = down(text_mask('TUBE FOUNDRY', 'oswald-latin-600-normal.ttf', px * K, (w * K, h * K), spacing=px * 0.12 * K), w, h) * a; over(img, np.array(col, np.float32), m, int(cx - w / 2), int(cy - h / 2))

# ---------------------------------------------------------------- BLACKIRON
KN = [461.3, 573.4, 679.8, 788.2, 893.6, 996.0]; KY = 529.4
OBJ = [(x, KY, 44.5) for x in KN] + [(168.5, 557, 18.5), (260.3, 557, 19.5), (353, 557, 18.5), (1197, 534, 37), (1299, 535, 38.5), (1418, 527, 29.5), (87, 645, 11), (1511, 645, 11)]
def blackiron(img):
    o = img.copy(); H, W = o.shape[:2]; L = o[..., :3].mean(-1)
    # grille: the same diagonal bars, in dark iron
    x0, y0, x1, y1 = 80, 190, 1520, 430; g = o[y0:y1, x0:x1, :3]; l = g.mean(-1, keepdims=True) / 255; g[:] = (0.16 * l + 0.5 * l ** 2.4) * np.array([262, 248, 232], np.float32)
    # panel
    x0, y0, x1, y1 = 80, 434, 1522, 667; h, w = y1 - y0, x1 - x0; r0 = np.random.default_rng(3)
    grain = blur(cv2.resize(r0.normal(size=(h, w // 60)).astype(np.float32), (w, h), interpolation=cv2.INTER_LINEAR), 0.6)
    sheen = 1 + 0.5 * np.exp(-((np.arange(w) / w - 0.3) / 0.22) ** 2) + 0.25 * np.exp(-((np.arange(w) / w - 0.82) / 0.12) ** 2)
    v = np.interp(np.arange(h), [0, 24, 28, 190, 193, 222, 233], [1.7, 1.25, 0.9, 1.05, 1.35, 1.1, 0.7])
    p = np.array([33, 30, 28], np.float32) * ((1 + 0.16 * grain) * sheen[None] * v[:, None])[..., None].astype(np.float32)
    S = K; ink = Image.new('L', (w * S, h * S)); d = ImageDraw.Draw(ink)
    P = lambda x, y: ((x - x0) * S, (y - y0) * S)
    for yy in (461, 625): d.line([P(x0, yy), P(x1, yy)], fill=150, width=int(1.4 * S))
    d.rounded_rectangle((*P(134, 474), *P(394, 605)), 9 * S, outline=255, width=int(1.8 * S))
    for cx in KN:
        for k in range(11):
            a = np.radians(-150 + 30 * k - 90); r = (48, 55 if k in (0, 5, 10) else 52); d.line([P(cx + np.cos(a) * r[0], KY + np.sin(a) * r[0]), P(cx + np.cos(a) * r[1], KY + np.sin(a) * r[1])], fill=255, width=int(2 * S))
    f = ImageFont.truetype(F + 'oswald-latin-500-normal.ttf', 17 * S)
    for cx, t in list(zip(KN, ['PRESENCE', 'BASS', 'MIDDLE', 'TREBLE', 'MASTER', 'PREAMP'])) + [(1197, 'STANDBY'), (1299, 'POWER')]: d.text(P(cx, 600), t, 255, font=f, anchor='mm')
    d.text(P(264, 504), 'MASTER LEAD', 255, font=ImageFont.truetype(F + 'oswald-latin-600-normal.ttf', 25 * S), anchor='mm')
    s = ImageFont.truetype(F + 'oswald-latin-500-normal.ttf', 13 * S)
    for cx, t in ((168.5, 'HIGH'), (260.3, 'BRIGHT'), (353, 'LOW')): d.text(P(cx, 589), t, 255, font=s, anchor='mm')
    i = down(np.asarray(ink).astype(np.float32) / 255, w, h)[..., None]; p = p * (1 - i) + CREAM * i
    yy, xx = np.mgrid[y0:y1, x0:x1].astype(np.float32); m = np.zeros((h, w), np.float32); sh = m.copy()
    for cx, cy, r in OBJ:
        m = np.maximum(m, np.clip(r - np.hypot(xx - cx, yy - cy) + 0.5, 0, 1)); sh = np.maximum(sh, np.clip(1 - (np.hypot(xx - cx - 4, yy - cy - 6) - r + 4) / 14, 0, 1))
    p *= (1 - 0.6 * sh * (i[..., 0] < 0.2))[..., None]
    src = o[y0:y1, x0:x1, :3]; src[:] = p * (1 - m[..., None]) + src * m[..., None]
    return o
k = load('kestrel_head'); out = blackiron(k)
w, h = 560, 128; rgb, al, sh = plate(w, h, 7, (27, 25, 24), 0.16, (92, 84, 76))
rgb = raised(rgb, text_mask('BLACKIRON', 'alfa-slab-one-latin-400-normal.ttf', 66 * K, (w * K, h * K), spacing=3 * K), [(0, (244, 228, 192)), (0.5, (214, 192, 150)), (1, (168, 142, 104))], 3.2, 70)
mount(out, 805 - w // 2, 298 - h // 2, w, h, rgb, al, sh); foundry_mark(out, 1418, 598, 14, CREAM); save(out, 'kestrel_head')
for n, b in dict(kestrel_bright_off=[.1469, .7154, .1785, .7834], kestrel_standby_off=[.7209, .6587, .7757, .7766], kestrel_power_off=[.7857, .6587, .8404, .7766], kestrel_jewel_off=[.8594, .6519, .9121, .7653]).items():
    q = load(n); x, y = round(b[0] * 1600), round(b[1] * 743); ph, pw = q.shape[:2]; t = k.copy(); a = q[..., 3:] / 255; t[y:y+ph, x:x+pw, :3] = t[y:y+ph, x:x+pw, :3] * (1 - a) + q[..., :3] * a
    r = blackiron(t)[y:y+ph, x:x+pw]; r[..., 3] = 255; save(r, n)

# ---------------------------------------------------------------- MOLTEN
for n, lit in (('myna_head', 1), ('myna_head_off', 0)):
    o = load(n); reg = o[530:566, 1400:1500, :3]; clean = o[530:566, 1290:1390, :3].copy(); f = np.zeros((36, 100), np.float32); f[3:33, 3:97] = 1; f = blur(f, 1.5)[..., None]
    reg[:] = reg * (1 - f) + (clean + (np.median(o[515:528, 1400:1500, :3], (0, 1)) - np.median(o[515:528, 1290:1390, :3], (0, 1)))) * f
    w, h = 452, 124; rgb, al, sh = plate(w, h, 10, (26, 24, 24), 0.10, (120, 114, 110)); t = text_mask('MOLTEN', 'russo-one-latin-400-normal.ttf', 70 * K, (w * K, h * K), spacing=3 * K, skew=0.16)
    if lit:
        glow = np.clip(blur(t, 10 * K) * 1.1, 0, 1)[..., None] * np.array([255, 84, 10], np.float32) + blur(t, 3 * K)[..., None] * np.array([190, 60, 4], np.float32)
        rgb = rgb + glow * 0.75; H = t.shape[0]; ys = np.where(t.max(1) > 0.5)[0]; v = np.clip((np.arange(H) - ys[0]) / (ys[-1] - ys[0]), 0, 1)[:, None] + 0.10 * cast(w * K, H, 26)
        c = ramp(np.clip(v, 0, 1), [(0, (255, 92, 8)), (0.35, (255, 158, 30)), (0.7, (255, 220, 110)), (1, (255, 250, 222))]); d = cv2.distanceTransform((t > 0.5).astype(np.uint8), cv2.DIST_L2, 5); e = np.clip(d / (2.4 * K), 0, 1)[..., None]
        c = c * (0.72 + 0.28 * e); rgb = rgb * (1 - t[..., None]) + c * t[..., None]
    else: rgb = raised(rgb, t, [(0, (96, 74, 62)), (1, (58, 44, 38))], 2.6, 40)
    mount(o, 800 - w // 2, 250 - h // 2, w, h, rgb, al, sh)
    if lit:
        gl = np.zeros(o.shape[:2], np.float32); gl[250 - h // 2:250 + h // 2, 800 - w // 2:800 + w // 2] = down(t, w, h); o[..., :3] += (cv2.resize(blur(cv2.resize(gl, None, fx=.25, fy=.25), 7), (1600, 638)) * 0.45)[..., None] * np.array([255, 110, 20], np.float32) * (o[..., 3:] / 255)
    foundry_mark(o, 1418, 552, 17, (28, 26, 26)); save(o, n)

# ---------------------------------------------------------------- FLUX
o = load('wren_head'); x0, y0, x1, y1 = 600, 180, 1035, 345; patch = o[y0:y1, x0:x1, :3]; src = o[335:500, x0:x1, :3].copy()
a = np.concatenate([o[y0:y1, 540:590, :3].mean((1), keepdims=True), o[y0:y1, 1045:1095, :3].mean((1), keepdims=True)], 1); tt = np.linspace(0, 1, x1 - x0)[None, :, None]; want = blur(a[:, :1] * (1 - tt) + a[:, 1:] * tt, 6).astype(np.float32)
new = src - blur(src, 25) + want; f = np.zeros(patch.shape[:2], np.float32); f[10:-10, 10:-10] = 1; f = blur(f, 5)[..., None]; patch[:] = patch * (1 - f) + new * f
w, h = 520, 260; t = text_mask('Flux', 'lobster-latin-400-normal.ttf', 205 * K, (w * K, h * K)); edge = cv2.dilate(t, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (int(5 * K) | 1,) * 2))
rgb = np.zeros((h * K, w * K, 3), np.float32); rgb = raised(rgb, edge, [(0, (74, 46, 24)), (1, (40, 24, 12))], 2.4, 60, shadow=0); rgb = raised(rgb, t, BRASS, 5.5, 120, shadow=0.5, off=(1, 1))
sh = blur(np.roll(np.roll(edge, 6 * K, 0), 5 * K, 1), 4 * K) * 0.6
mount(o, 800 - w // 2, 300 - h // 2 + 12, w, h, rgb, edge, sh); foundry_mark(o, 1420, 482, 17, (52, 46, 42)); save(o, 'wren_head')

# ---------------------------------------------------------------- the mark: a vacuum tube with molten metal in it
import cairocffi as C
def mark(size, pad=0.04):
    s = C.ImageSurface(C.FORMAT_ARGB32, size, size); c = C.Context(s); c.scale(size, size)
    def glass():
        c.new_path(); c.move_to(.30, .74); c.curve_to(.20, .66, .20, .52, .24, .40); c.curve_to(.27, .24, .37, .13, .46, .11); c.curve_to(.47, .07, .48, .045, .50, .045); c.curve_to(.52, .045, .53, .07, .54, .11); c.curve_to(.63, .13, .73, .24, .76, .40); c.curve_to(.80, .52, .80, .66, .70, .74); c.close_path()
    glass(); g = C.LinearGradient(0, .1, 0, .75); g.add_color_stop_rgba(0, .30, .20, .13, 1); g.add_color_stop_rgba(1, .12, .07, .05, 1); c.set_source(g); c.fill()
    c.save(); glass(); c.clip(); g = C.RadialGradient(.5, .6, .02, .5, .55, .45); g.add_color_stop_rgba(0, 1, .5, .1, .75); g.add_color_stop_rgba(1, 1, .3, 0, 0); c.set_source(g); c.paint()
    c.new_path(); c.move_to(.1, .55); c.curve_to(.25, .47, .38, .50, .5, .55); c.curve_to(.62, .60, .72, .58, .9, .50); c.line_to(.9, .8); c.line_to(.1, .8); c.close_path(); g = C.LinearGradient(0, .48, 0, .74); g.add_color_stop_rgb(0, 1, .95, .70); g.add_color_stop_rgb(.35, 1, .68, .16); g.add_color_stop_rgb(1, .93, .27, .03); c.set_source(g); c.fill()
    g = C.LinearGradient(0, .2, 0, .56); g.add_color_stop_rgb(0, 1, .55, .12); g.add_color_stop_rgb(1, 1, .92, .62); c.set_source(g); c.new_path(); c.move_to(.5, .24); c.curve_to(.505, .36, .575, .37, .575, .435); c.curve_to(.575, .485, .54, .51, .5, .51); c.curve_to(.46, .51, .425, .485, .425, .435); c.curve_to(.425, .37, .495, .36, .5, .24); c.fill()
    c.set_source_rgba(1, 1, 1, .5); c.set_line_width(.022); c.set_line_cap(1); c.new_path(); c.move_to(.295, .46); c.curve_to(.31, .33, .36, .25, .41, .205); c.stroke(); c.restore()
    glass(); c.set_source_rgb(.93, .86, .73); c.set_line_width(.026); c.stroke()
    g = C.LinearGradient(.28, 0, .72, 0); g.add_color_stop_rgb(0, .42, .37, .32); g.add_color_stop_rgb(.35, .86, .79, .68); g.add_color_stop_rgb(1, .34, .29, .25); c.set_source(g); c.rectangle(.29, .755, .42, .115); c.fill()
    for x in (.36, .455, .545, .64): c.rectangle(x - .014, .885, .028, .07); c.fill()
    b = np.frombuffer(s.get_data(), np.uint8).reshape(size, size, 4).astype(np.float32); al = b[..., 3:]; return np.concatenate([np.where(al > 0, b[..., 2::-1] * 255 / np.maximum(al, 1), 0), al], -1)
# header logo: 236 x 52 logical px
B = 4; W, H = 236 * B, 52 * B; lg = np.zeros((H, W, 4), np.float32); m = mark(50 * B); lg[B:B + 50 * B, 0:50 * B] = m
def words(t, font, px, x, y, stops, sp):
    f = ImageFont.truetype(F + font, px); im = Image.new('L', (W, H)); d = ImageDraw.Draw(im)
    for ch in t: d.text((x, y), ch, 255, font=f, anchor='ls'); x += f.getlength(ch) + sp
    a = np.asarray(im).astype(np.float32) / 255; ys = np.where(a.max(1) > .5)[0]; tt = np.clip((np.arange(H) - ys[0]) / (ys[-1] - ys[0]), 0, 1); c = ramp(tt, stops)[:, None].repeat(W, 1)
    s = blur(np.roll(a, 4, 0), 4) * .8; al = np.maximum(a, s); lg[..., :3] = np.where(al[..., None] > lg[..., 3:] / 255, c * (a / np.maximum(al, 1e-3))[..., None], lg[..., :3]); lg[..., 3] = np.maximum(lg[..., 3], al * 255); return x
x = words('TUBE', 'oswald-latin-600-normal.ttf', 24 * B, 50 * B, 37 * B, [(0, (252, 244, 226)), (1, (206, 186, 150))], 1.2 * B)
x = words('FOUNDRY', 'oswald-latin-600-normal.ttf', 24 * B, x + 6 * B, 37 * B, [(0, (255, 206, 96)), (1, (240, 96, 20))], 1.2 * B); print('logo ends at', x / B); save(lg, 'logo_header')
ic = 512; bg = rrect(ic, ic, 16, 16, ic - 16, ic - 16, 104); sh, _ = relief(bg, 10, 3); base = ramp(np.linspace(0, 1, ic), [(0, (58, 50, 45)), (1, (22, 18, 16))])[:, None].repeat(ic, 1) * sh[..., None]
yy, xx = np.mgrid[0:ic, 0:ic]; base += np.exp(-(((xx - 256) / 150) ** 2 + ((yy - 300) / 130) ** 2))[..., None] * np.array([120, 44, 4]); mk = mark(410); i = np.concatenate([base, bg[..., None] * 255], -1).astype(np.float32); sub = i[50:460, 51:461]; aa = mk[..., 3:] / 255; sub[..., :3] = sub[..., :3] * (1 - aa) + mk[..., :3] * aa; save(i, 'foundry_icon')

# ---------------------------------------------------------------- pedals: worn enamel on cast metal, the shading of the originals kept
ENAMEL = dict(comp=(128, 42, 33), od=(34, 76, 54), octave=(48, 76, 106), wah=(176, 130, 44), doubler=(104, 38, 56), chorus=(30, 92, 90), phaser=(166, 76, 30), delay=(176, 156, 122), reverb=(66, 58, 112))
DARK_INK = ('wah', 'delay')
for n, c in ENAMEL.items():
    q = load('pastel_' + n); H, W = q.shape[:2]; al = q[..., 3] / 255; lum = q[..., :3] @ np.array([.3, .59, .11], np.float32); s = lum / np.median(lum[al > .9])
    r = np.random.default_rng(sum(map(ord, n)))
    def nz(b, sig): return blur(cv2.resize(r.normal(size=(H // b + 2, W // b + 2)).astype(np.float32), (W, H), interpolation=cv2.INTER_CUBIC), sig)
    z = nz(5, 1.2) * 1.0 + nz(11, 2) * 1.2; gx, gy = cv2.Sobel(z, cv2.CV_32F, 1, 0, scale=1/8), cv2.Sobel(z, cv2.CV_32F, 0, 1, scale=1/8)
    tex = 1 - 0.10 * (gx * .5 + gy * .8); yy, xx = np.mgrid[0:H, 0:W].astype(np.float32); sheen = 1 + 0.16 * np.exp(-(((xx / W - .25) / .45) ** 2 + ((yy / H - .12) / .35) ** 2)) - 0.12 * (yy / H)
    rgb = np.array(c, np.float32) * (s ** 1.1 * tex * sheen)[..., None] + np.clip(s - 1.02, 0, 1)[..., None] * 70
    # bare metal where the paint has worn through on the edges
    d = cv2.distanceTransform(np.pad((al > .5).astype(np.uint8), 1), cv2.DIST_L2, 5)[1:-1, 1:-1]; w = np.exp(-((d - 7) / 5.0) ** 2) * (yy < H * .92) + .7 * np.exp(-((yy - H * .947) / 4.0) ** 2) * (d > 6)
    m = np.clip((nz(4, .8) + .9 * nz(34, 5) + 1.5 * w - 2.1) * 2.5, 0, 1) * (w > .12); rgb = rgb * (1 - .75 * m[..., None]) + .75 * m[..., None] * np.array([138, 127, 115], np.float32) * (tex * np.clip(s, .5, 1.4))[..., None]
    q[..., :3] = rgb; foundry_mark(q, W / 2, H * .893, 23, (34, 26, 20) if n in DARK_INK else CREAM, .85); save(q, 'pastel_' + n)

# ---------------------------------------------------------------- EQ: warm black iron, amber glass
q = load('eq_panel'); H, W = q.shape[:2]; l = q[..., :3] @ np.array([.3, .59, .11], np.float32); q[..., :3] = l[..., None] * np.array([1.10, .99, .88], np.float32)
g = blur(rrect(W, H, 192, 112, 2412, 500, 16), 3)[..., None]; yy, xx = np.mgrid[0:H, 0:W].astype(np.float32); v = np.clip((yy - 112) / 388, 0, 1); e = np.clip(np.minimum(np.minimum(xx - 192, 2412 - xx), (yy - 112) * 1.6) / 90, 0, 1)
glass = (np.array([30, 14, 5], np.float32) + np.exp(-(((xx - W / 2) / 900) ** 2 + ((v - .75) / .6) ** 2))[..., None] * np.array([44, 21, 5], np.float32)) * (.45 + .55 * e)[..., None]
q[..., :3] = q[..., :3] * (1 - g) + glass * g; save(q, 'eq_panel')

# ---------------------------------------------------------------- cabinets: a maker's plate on each, an iron mesh on the closed 4x12, a dark-trimmed cab for Blackiron
def maker(img, cx, cy, w, h, px):
    rgb, al, sh = plate(w, h, 6, (30, 27, 25), 0.14, (150, 118, 72), margin=8)
    rgb = raised(rgb, text_mask('TUBE FOUNDRY', 'oswald-latin-600-normal.ttf', px * K, (w * K, h * K), spacing=px * .1 * K), BRASS, px * .045, 90); mount(img, int(cx - w / 2), int(cy - h / 2), w, h, rgb, al, sh)
q = load('cab_412'); o = q.copy(); maker(o, 666, 673, 340, 84, 35); save(o, 'cab_412')
x0, y0, x1, y1 = 78, 104, 1256, 1212; o = q.copy(); w, h = x1 - x0, y1 - y0; S = 3; pit = 21.0
yy, xx = np.mgrid[0:h * S, 0:w * S].astype(np.float32) / S; rh = pit * .866; d = np.full(xx.shape, 1e9, np.float32)
for off in (0, 1):
    ry = np.round((yy / rh - off) / 2) * 2 + off; rx = np.round(xx / pit - off * .5) + off * .5; d = np.minimum(d, np.hypot(xx - rx * pit, yy - ry * rh))
R = 7.4; hole = down(np.clip((R - d) * S + .5, 0, 1), w, h)[..., None]; rim = down(np.clip(1 - np.abs(d - R - .9) / 1.1, 0, 1), w, h); yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
lit = 1.1 - .45 * (xx / w * .5 + yy / h * .5); metal = np.array([62, 56, 51], np.float32) * (lit * (1 + .08 * cast(w, h, 9)))[..., None] + rim[..., None] * lit[..., None] * np.array([46, 40, 34], np.float32)
e = np.clip(np.minimum(np.minimum(xx, w - xx), np.minimum(yy, h - yy)) / 26, 0, 1); src = o[y0:y1, x0:x1, :3]; behind = np.roll(src, (3, 2), (0, 1)) * .8; src[:] = (metal * (1 - hole) + behind * hole) * (.35 + .65 * e)[..., None]
maker(o, 666, 673, 340, 84, 35); save(o, 'cab_412_closed')
o = load('cab_212'); maker(o, 666, 632, 330, 78, 31); save(o, 'cab_212')
o = load('cab_112'); maker(o, 358, 650, 270, 62, 23); save(o, 'cab_112')
q = load('amp_cab'); o = q.copy(); maker(o, 1060, 158, 440, 104, 50); save(o, 'amp_cab')
l = (q[..., :3] @ np.array([.3, .59, .11], np.float32) / 255)[..., None]; q[..., :3] = np.where(l < .22, l, .22 + (l - .22) * .30) * np.array([270, 252, 232], np.float32); maker(q, 1060, 158, 440, 104, 50); save(q, 'kestrel_cab')
o = load('wren_cab'); foundry_mark(o, 1840, 1660, 30, (52, 46, 42)) if False else maker(o, 1045, 1600, 420, 100, 48); save(o, 'wren_cab')

# ---------------------------------------------------------------- the cabinet page's knob: turned dark iron with a knurled skirt
n = 1024; yy, xx = np.mgrid[0:n, 0:n].astype(np.float32); X, Y = (xx - n / 2) / (n / 2), (yy - n / 2) / (n / 2); r = np.hypot(X, Y); a = np.arctan2(Y, X)
def disc(R): return np.clip((R - r) * n / 2 + .5, 0, 1)
side = .62 - .42 * (X * .45 + Y * .75); kn = .72 + .28 * np.sign(np.sin(a * 44)) * np.clip(np.abs(np.sin(a * 44)) * 2.2, 0, 1)
skirt = np.array([74, 66, 59], np.float32) * (side * kn * 1.35)[..., None]; lip = np.array([96, 86, 76], np.float32) * (1.1 - 1.0 * (X * .5 + Y * .8))[..., None] * .75
br = 1 + .05 * np.random.default_rng(5).normal(size=600).astype(np.float32)[(r * 420).astype(int).clip(0, 599)]; conic = .62 + .55 * np.abs(np.cos(a + np.pi * .28)) ** 5 + .14 * np.abs(np.cos(a - np.pi * .2)) ** 14
face = np.array([66, 60, 55], np.float32) * (conic * br * (1.05 - .25 * Y))[..., None]
c = skirt; 
for R, layer in ((.80, np.full_like(skirt, 12)), (.77, lip), (.72, face)): m = disc(R)[..., None]; c = c * (1 - m) + layer * m
save(down(np.concatenate([c, (disc(.97) * 255)[..., None]], -1), 256, 256), 'knob_iron')

# ---------------------------------------------------------------- the splash's wordmark and the app icons
import os
def wordmark(px, sp):
    f = ImageFont.truetype(F + 'oswald-latin-600-normal.ttf', px); pad = 2 * B; Wd = int(sum(f.getlength(c) + sp for c in 'TUBEFOUNDRY') + px * .28 + 2 * pad); Hh = int(px * 1.15); out = np.zeros((Hh, Wd, 4), np.float32); x = pad; base = int(px * .98)
    for word, st in (('TUBE', [(0, (252, 244, 226)), (1, (206, 186, 150))]), ('FOUNDRY', [(0, (255, 206, 96)), (1, (240, 96, 20))])):
        im = Image.new('L', (Wd, Hh)); d = ImageDraw.Draw(im)
        for ch in word: d.text((x, base), ch, 255, font=f, anchor='ls'); x += f.getlength(ch) + sp
        x += px * .28; a = np.asarray(im).astype(np.float32) / 255; ys = np.where(a.max(1) > .5)[0]; c = ramp(np.clip((np.arange(Hh) - ys[0]) / (ys[-1] - ys[0]), 0, 1), st)[:, None].repeat(Wd, 1); out[..., :3] = np.where(a[..., None] > 0, c, out[..., :3]); out[..., 3] = np.maximum(out[..., 3], a * 255)
    print('splash wordmark (logical)', Wd / B, Hh / B, 'baseline', base / B); return out
save(wordmark(32 * B, 1.6 * B), 'logo_splash')
os.makedirs(f'{A}/appicon', exist_ok=True); big = Image.open(f'{A}/foundry_icon.png')
for n in (16, 24, 32, 48, 64, 128, 256, 512):
    src = big if n > 32 else big.crop((56, 40, 456, 476)).resize((512, 512), Image.LANCZOS) if False else big; src.resize((n, n), Image.LANCZOS).save(f'{A}/appicon/foundry_{n}.png')
