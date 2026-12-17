"""Renders the cab page's microphones and stand parts (original designs, one per mic type) with Blender's Cycles.
   python mics.py OUT_DIR [name ...]     units: cm; the cab's grille is the plane y = 0, the viewer looks along +y"""
import bpy, math, sys, json, os
from mathutils import Vector, Matrix, Euler
OUT = sys.argv[1]; ONLY = sys.argv[2:]; SAMPLES = int(os.environ.get('S', 96)); PX = 27; SIZE = 34
D = math.radians

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    s = bpy.context.scene; s.render.engine = 'CYCLES'; s.cycles.samples = SAMPLES; s.cycles.use_denoising = True
    s.cycles.max_bounces = 6; s.render.film_transparent = True; s.render.resolution_x = s.render.resolution_y = SIZE * PX
    s.view_settings.view_transform = 'AgX'; s.view_settings.look = 'AgX - Medium High Contrast'
    s.render.image_settings.file_format = 'PNG'; s.render.image_settings.color_mode = 'RGBA'
    w = bpy.data.worlds.new('w'); s.world = w; w.use_nodes = True; w.node_tree.nodes['Background'].inputs[0].default_value = (.05, .055, .065, 1)
    c = bpy.data.cameras.new('c'); c.type = 'ORTHO'; c.ortho_scale = SIZE; o = bpy.data.objects.new('c', c); o.location = (0, -80, 0); o.rotation_euler = (D(90), 0, 0)
    s.collection.objects.link(o); s.camera = o
    def area(loc, size, power, col=(1, 1, 1), sy=None):
        l = bpy.data.lights.new('l', 'AREA'); l.energy = power; l.size = size; l.color = col
        if sy: l.shape = 'RECTANGLE'; l.size_y = sy
        o = bpy.data.objects.new('l', l); o.location = loc; o.rotation_euler = (-Vector(loc)).to_track_quat('-Z', 'Y').to_euler(); s.collection.objects.link(o)
    area((-38, -42, 40), 26, 42000)                         # key, upper left as on the cab
    area((45, -22, 18), 7, 22000, (.82, .9, 1), 50)         # cool strip on the right edge
    area((-50, -10, -8), 6, 11000, (1, .93, .85), 50)        # warm strip on the left edge
    area((5, -70, -25), 40, 9000)                           # fill

def mat(name, col, metal=0., rough=.4, bump=0., scale=60., coat=0.):
    m = bpy.data.materials.new(name); m.use_nodes = True; n = m.node_tree; b = n.nodes['Principled BSDF']
    b.inputs['Base Color'].default_value = (*col, 1); b.inputs['Metallic'].default_value = metal; b.inputs['Roughness'].default_value = rough; b.inputs['Coat Weight'].default_value = coat
    if bump:
        t = n.nodes.new('ShaderNodeTexNoise'); t.inputs['Scale'].default_value = scale; c = n.nodes.new('ShaderNodeTexCoord'); n.links.new(c.outputs['Object'], t.inputs['Vector'])
        k = n.nodes.new('ShaderNodeBump'); k.inputs['Strength'].default_value = bump; k.inputs['Distance'].default_value = .02
        n.links.new(t.outputs['Fac'], k.inputs['Height']); n.links.new(k.outputs['Normal'], b.inputs['Normal'])
    return m

def obj(name, verts, faces, m, smooth=True):
    me = bpy.data.meshes.new(name); me.from_pydata(verts, [], faces); me.update(); o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o); me.materials.append(m)
    if smooth: me.shade_smooth()
    return o

def lathe(name, prof, m, n=96, sx=1., sy=1., power=2., shear=0., cap=True):
    """Profile [(radius, z)] round z; `power` > 2 squares the section off, `shear` twists each ring by that many segments."""
    v, f = [], []
    for j, (r, z) in enumerate(prof):
        for i in range(n):
            a = 2 * math.pi * (i + shear * j) / n; c, s = math.cos(a), math.sin(a); k = (abs(c) ** power + abs(s) ** power) ** (-1 / power)
            v.append((r * sx * k * c, r * sy * k * s, z))
    for j in range(len(prof) - 1):
        for i in range(n): f.append((j * n + i, j * n + (i + 1) % n, (j + 1) * n + (i + 1) % n, (j + 1) * n + i))
    if cap: f.append(tuple(range(n))[::-1]); f.append(tuple((len(prof) - 1) * n + i for i in range(n)))
    o = obj(name, v, f, m); o.data.set_sharp_from_angle(angle=D(35)); return o

def rounded(prof, r=.06, k=4):
    """Rounds a profile's corners a little, for the highlights on the edges."""
    out = [prof[0]]
    for a, b, c in zip(prof, prof[1:], prof[2:]):
        a, b, c = map(Vector, (a, b, c)); u, w = (a - b), (c - b); q = min(r, u.length * .45, w.length * .45)
        if q < 1e-4: out.append(tuple(b)); continue
        p0, p1 = b + u.normalized() * q, b + w.normalized() * q
        for i in range(k + 1):
            t = i / k; out.append(tuple((1 - t) ** 2 * p0 + 2 * t * (1 - t) * b + t * t * p1))
    return out + [prof[-1]]

def wires(name, prof, m, n, r, sx=1., sy=1., power=2., turns=.5):
    cu = bpy.data.curves.new(name, 'CURVE'); cu.dimensions = '3D'; cu.bevel_depth = r; cu.bevel_resolution = 2
    for sh in (turns, -turns):
        for i in range(n):
            s = cu.splines.new('POLY'); s.points.add(len(prof) - 1)
            for j, (rad, z) in enumerate(prof):
                a = 2 * math.pi * (i + sh * j) / n; c, q = math.cos(a), math.sin(a); k = (abs(c) ** power + abs(q) ** power) ** (-1 / power)
                over = r * .9 * (1 if (j + i) % 2 else -1) * (1 if sh > 0 else -1)
                s.points[j].co = ((rad * sx + over) * k * c, (rad * sy + over) * k * q, z, 1)
    o = bpy.data.objects.new(name, cu); cu.materials.append(m); bpy.context.scene.collection.objects.link(o); return o

def tube(name, pts, r, m):
    cu = bpy.data.curves.new(name, 'CURVE'); cu.dimensions = '3D'; cu.bevel_depth = r; cu.bevel_resolution = 6; cu.resolution_u = 24; cu.use_fill_caps = True
    s = cu.splines.new('BEZIER'); s.bezier_points.add(len(pts) - 1)
    for p, q in zip(s.bezier_points, pts): p.co = q; p.handle_left_type = p.handle_right_type = 'AUTO'
    o = bpy.data.objects.new(name, cu); cu.materials.append(m); bpy.context.scene.collection.objects.link(o); return o

def loop(name, w, h, rad, y, r, m, z=0., parts=range(4)):
    """A round bar bent into a rounded rectangle (or some of its corners) facing the viewer."""
    cu = bpy.data.curves.new(name, 'CURVE'); cu.dimensions = '3D'; cu.bevel_depth = r; cu.bevel_resolution = 5; s = cu.splines.new('POLY'); pts = []
    for q in parts:
        cx, cz = (w / 2 - rad) * (1 if q in (0, 3) else -1), (h / 2 - rad) * (1 if q in (0, 1) else -1)
        for i in range(13): t = D(90 * q + 7.5 * i); pts.append((cx + rad * math.cos(t), y, z + cz + rad * math.sin(t), 1))
    s.points.add(len(pts) - 1)
    for p, q in zip(s.points, pts): p.co = q
    s.use_cyclic_u = len(parts) == 4; o = bpy.data.objects.new(name, cu); cu.materials.append(m); bpy.context.scene.collection.objects.link(o); return o

def box(name, size, m, bevel=.1, seg=5):
    x, y, z = (s / 2 for s in size); v = [(a * x, b * y, c * z) for a in (-1, 1) for b in (-1, 1) for c in (-1, 1)]
    o = obj(name, v, [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)], m)
    b = o.modifiers.new('b', 'BEVEL'); b.width = bevel; b.segments = seg; b.harden_normals = True; return o

def arc_dome(r, z0, h, n, r_end=0.02):
    return [(max(r_end, r * math.cos(t * math.pi / 2)), z0 + h * math.sin(t * math.pi / 2)) for t in [i / n for i in range(n + 1)]]

def mats():
    return dict(black=mat('black', (.012, .012, .014), 0, .42, .25, 90), satin=mat('satin', (.02, .02, .023), .3, .32), steel=mat('steel', (.62, .62, .64), 1, .24),
                nickel=mat('nickel', (.52, .5, .47), 1, .34, .05, 120), champagne=mat('champagne', (.56, .44, .3), 1, .33, .05, 120), grey=mat('grey', (.16, .165, .175), .6, .42, .12, 110),
                wire=mat('wire', (.3, .3, .32), 1, .34), wirelight=mat('wirelight', (.6, .6, .62), 1, .28), core=mat('core', (.004, .004, .005), 0, .9), rubber=mat('rubber', (.01, .01, .011), 0, .62), red=mat('red', (.35, .02, .015), 0, .35, coat=.5))

# ---- the mics: built along +z with the capsule at the origin end; each returns (objects' parent, z of the clip, z of the tail)
def m57(M):
    """Instrument dynamic: a shallow mesh cap in a knurled steel collar on a black waisted handle."""
    lathe('core', [(.2, .1), (1.3, .1), (1.42, -.4), (1.42, -1.5)][::-1], M['core'])
    wires('cap', [(1.5, -1.1), (1.5, -.8), (1.5, -.5), (1.45, -.2)] + arc_dome(1.4, -.05, .55, 8, .05), M['wirelight'], 34, .035)
    lathe('rim', rounded([(1.4, -1.75), (1.66, -1.75), (1.66, -1.1), (1.5, -1.0), (1.4, -1.0)]), M['steel'])
    g = [(1.5, -2.6)]
    for i in range(6): g += [(1.63, -2.6 + i * .13), (1.63, -2.54 + i * .13), (1.56, -2.5 + i * .13)]
    lathe('knurl', g + [(1.5, -1.75)], M['satin'])
    lathe('body', rounded([(.2, -14.6), (1.02, -14.6), (1.1, -14.2), (1.12, -11), (1.28, -7), (1.52, -4), (1.58, -2.75), (1.5, -2.6)], .12), M['black'])
    lathe('ring', rounded([(1.0, -13.5), (1.16, -13.5), (1.16, -13.25), (1.0, -13.25)], .03), M['steel'])
    return -9.2, -14.6, 1.2
def m421(M):
    """Large dynamic: a wide flat-fronted basket on a heavy barrel with a steel collar and a selector ring at the back."""
    lathe('core', [(2.0, -5.2), (2.12, -5), (2.12, -.5), (1.7, -.1), (.2, -.1)], M['core'])
    p = [(2.3, -5.0 + i * .33) for i in range(14)] + [(2.22, -.45), (2.0, -.18), (1.6, -.04), (1.1, .02), (.6, .05), (.05, .06)]
    wires('basket', p, M['wire'], 44, .042)
    for z in (-5.1, -2.6): lathe('hoop', rounded([(2.1, z - .16), (2.42, z - .16), (2.42, z + .16), (2.1, z + .16)], .06), M['steel'])
    for a in range(4):
        b = box('rib', (.28, .14, 4.8), M['steel'], .05); b.location = (2.36 * math.cos(a * math.pi / 2 + .78), 2.36 * math.sin(a * math.pi / 2 + .78), -2.75); b.rotation_euler = (0, 0, a * math.pi / 2 + .78 + math.pi / 2)
    lathe('barrel', rounded([(.2, -17.2), (1.5, -17.2), (1.62, -16.9), (1.62, -15.4), (1.95, -14.6), (2.2, -13), (2.36, -8), (2.36, -5.4), (2.1, -5.2)], .16), M['grey'], power=2.6)
    g = []
    for i in range(7): g += [(1.82, -16.6 + i * .17), (1.82, -16.52 + i * .17), (1.72, -16.48 + i * .17)]
    lathe('selector', [(1.5, -16.7)] + g + [(1.5, -15.4)], M['satin'])
    return -11, -17.2, 2.2
def m609(M):
    """Flat-face dynamic: a slab made to hang against the grille, mesh window on the capsule side, steel edge band."""
    b = box('slab', (5.0, 2.3, 8.2), M['grey'], .75, 8); b.location = (0, -.2, -1.6)
    loop('band', 5.0, 8.2, .75, -.2, .17, M['steel'], -1.6)
    i = box('inset', (3.5, .5, 4.2), M['core'], .24, 6); i.location = (0, -1.2, -.3)
    cu = bpy.data.curves.new('m', 'CURVE'); cu.dimensions = '3D'; cu.bevel_depth = .045
    for d in (1, -1):
        for k in range(-16, 17):
            a = Vector((k * .36 - 3 * d, -1.46, -3.3)); c = Vector((k * .36 + 3 * d, -1.46, 2.7)); pts = []
            for j in range(61):
                q = a.lerp(c, j / 60)
                if abs(q.x) < 1.62 and -2.25 < q.z < 1.65: pts.append(q)
            if len(pts) > 1:
                s = cu.splines.new('POLY'); s.points.add(1); s.points[0].co = (*pts[0], 1); s.points[1].co = (*pts[-1], 1)
    o = bpy.data.objects.new('m', cu); cu.materials.append(M['wire']); bpy.context.scene.collection.objects.link(o)
    lathe('neck', rounded([(.2, -9.8), (1.02, -9.8), (1.05, -9.5), (1.05, -6.6), (1.5, -5.5), (1.5, -5)], .12), M['black'])
    return -8.2, -9.8, 1.05
def m121(M):
    """Ribbon: a slim satin champagne tube, its long windows cut as upright slots over black cloth, dark bands at each end."""
    R = 1.5; lathe('core', [(1.28, -5), (1.28, 4)], M['core'])
    for k in range(18):
        a = 2 * math.pi * k / 18; b = box('bar', (.24, .3, 8.6), M['champagne'], .07, 4); b.location = (R * .93 * math.cos(a), R * .93 * math.sin(a), -.5); b.rotation_euler = (0, 0, a + math.pi / 2)
    for z in (-4.9, -.5, 3.9): lathe('hoop', rounded([(1.2, z - .28), (R + .03, z - .28), (R + .03, z + .28), (1.2, z + .28)], .07), M['champagne'])
    lathe('crown', rounded([(1.2, 4.18), (R + .03, 4.18), (R + .03, 4.7), (1.25, 4.98), (.1, 5.02)], .12), M['satin'])
    lathe('body', rounded([(.2, -14.4), (1.3, -14.4), (R, -14.1), (R, -5.9), (R, -5.2), (1.2, -5.2)], .1), M['champagne'])
    lathe('band', rounded([(1.2, -6.0), (R + .05, -6.0), (R + .05, -5.35), (1.2, -5.35)], .05), M['satin'])
    lathe('band2', rounded([(1.2, -13.5), (R + .05, -13.5), (R + .05, -13.2), (1.2, -13.2)], .04), M['satin'])
    return -11, -14.4, R
def m414(M):
    """Large condenser: a soft-cornered silver body under a two-frame mesh head."""
    k = dict(sx=1.22, sy=.8, power=3.2)
    lathe('core', [(2.0, -3.4), (2.0, 2.4), (1.5, 3.0), (.2, 3.1)], M['core'], **k)
    wires('head', [(2.35, -3.4 + i * .3) for i in range(18)] + [(2.3, 2.0), (2.18, 2.4), (1.95, 2.75), (1.6, 3.0), (1.1, 3.15), (.6, 3.22), (.05, 3.24)], M['wirelight'], 52, .04, 1.22, .8, 3.2)
    lathe('hoop', rounded([(2.1, -3.9), (2.5, -3.9), (2.5, -3.3), (2.1, -3.3)], .12), M['nickel'], **k)
    f = loop('frame', 5.9, 9.0, 1.5, 0, .2, M['nickel'], -1.1, (0, 1))
    c = f.data.splines[0]; c.points.add(1); n = len(c.points); q = [tuple(p.co) for p in c.points][:n - 1]
    for p, v in zip(c.points, [*q, (-2.95, 0, -3.6, 1)]): p.co = v
    tube('frame2', [(2.95, 0, 1.9), (2.95, 0, -1), (2.95, 0, -3.6)], .2, M['nickel'])
    lathe('body', rounded([(.2, -12.6), (1.7, -12.6), (2.1, -12.2), (2.46, -10.5), (2.5, -3.9), (2.1, -3.9)], .25), M['nickel'], **k)
    w = box('plate', (2.2, .2, 1.1), M['satin'], .1); w.location = (0, -2.02, -5.6)
    for i in (-1, 0, 1):
        q = box('sw', (.42, .2, .22), M['steel'], .06); q.location = (i * .62, -2.14, -5.6)
    return -11.0, -12.6, 1.9
MICS = {'57': (m57, 'end'), '421': (m421, 'end'), '609': (m609, 'side'), '121': (m121, 'side'), '414': (m414, 'side')}

def build(kind, side, angle):
    """side: +1 = stands on the right, -1 on the left. Returns anchors in cm on screen: capsule, where the boom begins."""
    reset(); M = mats(); f, pose = MICS[kind]; zc, zt, rc = f(M); S = bpy.context.scene
    # the connector
    lathe('xlr', rounded([(.5, zt - 4.6), (.62, zt - 4.4), (.95, zt - 3.2), (.95, zt - .1), (.8, zt)], .08), M['satin'])
    lathe('xlrring', rounded([(.8, zt - .55), (1.0, zt - .55), (1.0, zt - .3), (.8, zt - .3)], .03), M['steel'])
    mesh = [o for o in S.objects if o.type in ('MESH', 'CURVE')]
    root = bpy.data.objects.new('root', None); S.collection.objects.link(root)
    for o in mesh: o.parent = root
    if pose == 'end':
        # the axis runs from the capsule towards the viewer and out to the mic's side, slightly up
        out = D(56 + angle * .45); tilt = D(26)
        ax = Vector((side * math.sin(out) * math.cos(tilt), -math.cos(out), math.sin(out) * math.sin(tilt)))   # capsule -> tail
        root.rotation_mode = 'QUATERNION'; root.rotation_quaternion = (-ax).to_track_quat('Z', 'X')
    else:
        # upright with its face to the grille, leaning a little out to its side and turned by the angle
        root.rotation_euler = Euler((D(4), D(-side * 7), 0)); ax = root.rotation_euler.to_matrix() @ Vector((0, 0, -1))
        yaw = Matrix.Rotation(D(side * angle * .9), 3, 'Z'); root.rotation_euler = (root.rotation_euler.to_matrix() @ yaw).to_euler()
    bpy.context.view_layer.update()
    P = lambda z: root.matrix_world @ Vector((0, 0, z))
    cl = P(zc); u = ax.normalized()
    # the clip: a split sleeve round the handle, a swivel under it, then the start of the boom
    c = lathe('clip', rounded([(rc + .02, -1.5), (rc + .34, -1.5), (rc + .34, 1.5), (rc + .02, 1.5)], .1), M['rubber'], cap=False); c.location = cl; c.rotation_mode = 'QUATERNION'; c.rotation_quaternion = u.to_track_quat('Z', 'X')
    down = (Vector((side * .55, 0, -1)) if pose == 'end' else Vector((side * .9, 0, -.75))).normalized()
    perp = (down - u * down.dot(u)).normalized(); j = cl + perp * (rc + 1.5)
    tube('lug', [cl + perp * (rc + .1), cl + perp * (rc + .8), j], .42, M['rubber'])
    b = lathe('pivot', rounded([(.05, -.75), (.72, -.75), (.82, -.6), (.82, .6), (.72, .75), (.05, .75)], .08), M['steel']); b.location = j; b.rotation_euler = (D(90), 0, 0)
    k = lathe('cap', rounded([(.05, -.1), (.5, -.1), (.5, .16), (.05, .16)], .06), M['satin']); k.location = j + Vector((0, -.8, 0)); k.rotation_euler = (D(90), 0, 0)
    e = j + down * 3.4
    s = lathe('stub', rounded([(.45, 0), (.62, 0), (.62, 1.1), (.74, 1.1), (.74, 2.5), (.5, 2.5), (.5, 3.4)], .06), M['satin']); s.location = j; s.rotation_mode = 'QUATERNION'; s.rotation_quaternion = (e - j).to_track_quat('Z', 'X')
    # the cable: out of the connector, round, and back to the boom
    t = P(zt - 4.6); lo = j + down * 2.0 + Vector((0, -.95, 0)); tail = (t - P(zt)).normalized()
    n = Vector((-down.z * side, 0, down.x * side))   # outwards, square to the boom
    if pose == 'end': tube('cable', [t - tail * .5, t + tail * 1.4, t + tail * 2.2 + Vector((side * .9, 0, -1.8)), lo + Vector((side * 4.2, 0, 1.2)), lo + n * 1.2 + down * .3, lo + down * 1.2], .27, M['rubber'])
    else: tube('cable', [t - tail * .5, t + tail * 1.1, t + tail * 1.7 + Vector((side * 1.4, -.2, 0)), lo + Vector((side * .6, 0, -3.6)), lo + Vector((side * 1.2, 0, -1.4)), lo + down * 1.2], .27, M['rubber'])
    w = lathe('tie', rounded([(.6, -.35), (1.08, -.35), (1.08, .35), (.6, .35)], .06), M['rubber'], sy=1.35); w.location = lo + down * .9 + Vector((0, .5, 0)); w.rotation_mode = 'QUATERNION'; w.rotation_quaternion = down.to_track_quat('Z', 'X')
    return (0., 0.), (e.x, e.z)

def render(name, anchors, centre=(0, 0)):
    S = bpy.context.scene; S.camera.location.x, S.camera.location.z = centre; S.render.filepath = f'{OUT}/{name}.png'; bpy.ops.render.render(write_still=True)
    px = lambda a: ((a[0] - centre[0]) * PX + SIZE * PX / 2, SIZE * PX / 2 - (a[1] - centre[1]) * PX); json.dump([px(a) for a in anchors], open(f'{OUT}/{name}.json', 'w'))

def joint(side):
    """The boom clutch on top of the pole, with its T handle."""
    reset(); M = mats()
    lathe('post', rounded([(.6, -6), (.75, -6), (.75, -2.2), (1.15, -2), (1.15, -.6), (.6, -.6)], .08), M['satin'])
    b = lathe('hub', rounded([(.1, -1.5), (1.75, -1.5), (1.95, -1.3), (1.95, 1.3), (1.75, 1.5), (.1, 1.5)], .12), M['satin']); b.rotation_euler = (D(90), 0, 0)
    c = lathe('face', rounded([(.1, 0), (1.2, 0), (1.2, .22), (.1, .3)], .08), M['steel']); c.rotation_euler = (D(90), 0, 0); c.location = (0, -1.5, 0)
    tube('bar', [(side * 1.6, -1.2, -.4), (side * 3.2, -1.4, -1.0), (side * 4.6, -1.5, -1.5)], .3, M['steel'])
    k = lathe('knob', [(.06, -.62)] + [(.62 * math.sin(t), -.62 * math.cos(t)) for t in [i * math.pi / 16 for i in range(1, 16)]] + [(.06, .62)], M['steel']); k.location = (side * 4.8, -1.5, -1.6)
def base():
    """Hub and three legs of the tripod, seen from a little above."""
    reset(); M = mats()
    lathe('pole', rounded([(.7, 4), (.85, 4), (.85, 12), (.7, 12)], .05), M['satin'])
    lathe('hub', rounded([(.1, 1.5), (1.5, 1.5), (1.6, 1.8), (1.6, 4.2), (1.2, 4.6), (.8, 4.6)], .12), M['satin'])
    for x, y in ((-11.5, -3.2), (11.0, -2.2), (1.8, -9.5)):
        d = -.32 * y; e = Vector((x, y, -2.6 - d * .55)); tube('leg', [(x * .08, y * .08, 3.1), tuple(Vector((x * .5, y * .5, .9 - d * .28))), tuple(e)], .5, M['satin'])
        n = (Vector(e) - Vector((x * .5, y * .5, .9 - d * .28))).normalized(); tube('foot', [tuple(e - n * 1.6), tuple(e - n * .6), tuple(e + n * .5)], .72, M['rubber'])
if __name__ == '__main__':
    jobs = [(f'mic_{k}_{"r" if s > 0 else "l"}{i}', k, s, a) for k in MICS for s in (1, -1) for i, a in enumerate((0, 30, 60))]
    for n, k, s, a in jobs:
        if ONLY and n not in ONLY: continue
        A = build(k, s, a); c = (s * (8.5 if k == '421' else 5.5), 0 if MICS[k][1] == 'end' else -8) ; render(n, A, c)
    for n, s in (('stand_joint_r', 1), ('stand_joint_l', -1)):
        if ONLY and n not in ONLY: continue
        joint(s); render(n, [(0, 0), (0, -6)])
    if not ONLY or 'stand_base' in ONLY: base(); render('stand_base', [(0, 12), (0, -3)])
