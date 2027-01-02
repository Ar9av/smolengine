"""Makes assets/figure.glb: a small person, 1.8 high, who stands, walks, runs, jumps, waves and falls,
and whose face can blink, smile, open its mouth, and be sad or angry.

    python3 games/stroll/figure.py

Nothing in it comes from anywhere else, so games may use and change it. No package is needed.
"""
import json
import math
import pathlib
import struct

FRAMES = 20  # in each movement
THIGH, SHIN, ANKLE = 0.42, 0.42, 0.08

# ---- The parts. Each hangs on the one named first, at a place seen from that one.
JOINTS = {
    "hips": (None, (0, 0.9, 0)),
    "chest": ("hips", (0, 0.14, 0)),
    "head": ("chest", (0, 0.43, 0)),
    "arm_l": ("chest", (0.21, 0.32, 0)),
    "arm_r": ("chest", (-0.21, 0.32, 0)),
    "fore_l": ("arm_l", (0, -0.27, 0)),
    "fore_r": ("arm_r", (0, -0.27, 0)),
    "hand_l": ("fore_l", (0, -0.25, 0)),
    "hand_r": ("fore_r", (0, -0.25, 0)),
    "thigh_l": ("hips", (0.1, 0, 0)),
    "thigh_r": ("hips", (-0.1, 0, 0)),
    "shin_l": ("thigh_l", (0, -THIGH, 0)),
    "shin_r": ("thigh_r", (0, -THIGH, 0)),
    "foot_l": ("shin_l", (0, -SHIN, 0)),
    "foot_r": ("shin_r", (0, -SHIN, 0)),
}
COLORS = {"shirt": (1, 1, 1), "skin": (0.8, 0.5, 0.36), "dark": (0.06, 0.07, 0.1), "shoe": (0.16, 0.08, 0.04), "lip": (0.3, 0.07, 0.06)}
# On which part, its color, how square it is (1: a ball), its middle and its size.
SHAPES = [
    ("hips", "dark", 0.6, (0, 0.02, 0), (0.33, 0.24, 0.22)),
    ("chest", "shirt", 0.6, (0, 0.16, 0), (0.38, 0.46, 0.24)),
    ("head", "skin", 1, (0, -0.02, 0.01), (0.11, 0.14, 0.11)),
    ("head", "skin", 0.85, (0, 0.14, 0.01), (0.2, 0.25, 0.22)),
    ("head", "dark", 0.85, (0, 0.19, -0.02), (0.225, 0.2, 0.22)),
    ("head", "lip", 1, (0, 0.068, 0.106), (0.066, 0.012, 0.022)),
    ("head", "dark", 1, (0.045, 0.14, 0.113), (0.026, 0.034, 0.02)),
    ("head", "dark", 1, (-0.045, 0.14, 0.113), (0.026, 0.034, 0.02)),
    ("head", "dark", 0.8, (0.045, 0.172, 0.112), (0.042, 0.009, 0.02)),
    ("head", "dark", 0.8, (-0.045, 0.172, 0.112), (0.042, 0.009, 0.02)),
]
# The faces: for the parts above by their place, where a corner goes, as a part of the size. x, y and z go from -0.5 to 0.5.
MOUTH, EYES, BROWS = (0, 0.068, 0.106), (0.14, 0.113), (0.172, 0.112)


def faces(at):
    """What each face adds to a corner of the part that is there."""
    way = 1 if at[0] > 0 else -1
    if at == MOUTH:
        return {
            "smile": lambda x, y, z: (x * 0.35, 6 * x * x - 0.6, -abs(x) * 0.3),
            "sad": lambda x, y, z: (-x * 0.1, 0.4 - 5 * x * x, 0),
            "angry": lambda x, y, z: (-x * 0.3, 0, 0),
            "open": lambda x, y, z: (-x * 0.35, y * 2.4 - 0.9, 0),
        }
    if at[1:] == EYES:
        return {"blink": lambda x, y, z: (0, -y * 0.88 - 0.1, 0), "smile": lambda x, y, z: (0, -y * 0.25, 0)}
    if at[1:] == BROWS:
        return {
            "smile": lambda x, y, z: (0, 0.5, 0),
            "sad": lambda x, y, z: (0, -x * way * 1.6 + 0.3, 0),
            "angry": lambda x, y, z: (-way * 0.1, x * way * 1.9 - 0.9, 0),
            "open": lambda x, y, z: (0, 0.6, 0),
        }
    return {}


for side in "lr":
    SHAPES += [
        (f"arm_{side}", "shirt", 0.8, (0, -0.12, 0), (0.12, 0.34, 0.13)),
        (f"fore_{side}", "skin", 0.8, (0, -0.11, 0), (0.085, 0.28, 0.09)),
        (f"hand_{side}", "skin", 0.8, (0, -0.02, 0.01), (0.06, 0.12, 0.09)),
        (f"thigh_{side}", "dark", 0.8, (0, -0.2, 0), (0.165, 0.52, 0.18)),
        (f"shin_{side}", "dark", 0.8, (0, -0.2, 0), (0.125, 0.5, 0.14)),
        (f"foot_{side}", "shoe", 0.6, (0, -0.03, 0.05), (0.11, 0.1, 0.27)),
    ]


def ball(square, around=14, up=9):
    """A unit ball, or something between it and a box."""
    def bend(v, e):
        return math.copysign(abs(v) ** e, v)

    at, normal, order = [], [], []
    for i in range(up + 1):
        for k in range(around + 1):
            a, b = math.pi * i / up - math.pi / 2, 2 * math.pi * k / around
            ca, sa, cb, sb = math.cos(a), math.sin(a), math.cos(b), math.sin(b)
            at.append([bend(ca, square) * bend(cb, square) / 2, bend(sa, square) / 2, bend(ca, square) * bend(sb, square) / 2])
            n = [bend(ca, 2 - square) * bend(cb, 2 - square), bend(sa, 2 - square), bend(ca, 2 - square) * bend(sb, 2 - square)]
            long = math.sqrt(sum(v * v for v in n)) or 1
            normal.append([v / long for v in n])
            if i < up and k < around:
                a0, a1 = i * (around + 1) + k, (i + 1) * (around + 1) + k
                order += ([a0, a1, a0 + 1] if i else []) + ([a0 + 1, a1, a1 + 1] if i < up - 1 else [])
    return at, normal, order


# ---- The movements. `t` goes from 0 to 1.
def smooth(t):
    return t * t * (3 - 2 * t)


def turn(x=0.0, y=0.0, z=0.0):
    """Degrees around x, then y, then z, as a quaternion."""
    q = (0, 0, 0, 1)
    for axis, angle in ((0, x), (1, y), (2, z)):
        half = math.radians(angle) / 2
        p = [0, 0, 0, math.cos(half)]
        p[axis] = math.sin(half)
        (ax, ay, az, aw), (bx, by, bz, bw) = p, q
        q = (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
             aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)
    return q


def leg(pose, side, hips, forward, high, pitch=0.0, lean=0.0):
    """Bends a leg so that its foot is there: so far forward of the hips, and so high above the ground."""
    down = hips - ANKLE - high
    far = min(math.hypot(forward, down), THIGH + SHIN - 1e-4)
    knee = math.pi - math.acos((THIGH**2 + SHIN**2 - far**2) / (2 * THIGH * SHIN))
    thigh = math.atan2(forward, down) + math.acos((THIGH**2 + far**2 - SHIN**2) / (2 * THIGH * far))
    thigh, knee = math.degrees(thigh), math.degrees(knee)
    pose[f"thigh_{side}"] = turn(-thigh - lean)
    pose[f"shin_{side}"] = turn(knee)
    pose[f"foot_{side}"] = turn(pitch + thigh - knee)


def step(t, on_ground, long, lift):
    """Where a foot is: back along the ground at one speed, then through the air to the front."""
    t %= 1
    if t < on_ground:
        return long * (0.5 - t / on_ground), 0, 0
    t = (t - on_ground) / (1 - on_ground)
    return long * (smooth(t) - 0.5), lift * math.sin(math.pi * t) ** 1.5, 45 * math.sin(math.pi * t) * (1 - t) - 12 * t * (1 - t)


def gait(t, on_ground, long, lift, high, bounce, lean, arms, elbow):
    hips = high + bounce * math.cos(4 * math.pi * (t - on_ground / 2))
    swing = math.cos(2 * math.pi * (t + 0.02))
    pose = {"lift": hips, "hips": turn(lean, 6 * swing), "chest": turn(lean * 0.3, -14 * swing), "head": turn(-lean, 8 * swing)}
    for side, late, way in (("l", 0, 1), ("r", 0.5, -1)):
        forward, up, pitch = step(t + late, on_ground, long, lift)
        leg(pose, side, hips, forward, up, pitch, lean)
        pose[f"arm_{side}"] = turn(way * arms * swing + elbow * 0.25, 0, way * 7)
        pose[f"fore_{side}"] = turn(-elbow - way * -0.25 * arms * swing)
    return pose


def stand(t, hips=0.895):
    breath = math.sin(2 * math.pi * t)
    pose = {"lift": hips + 0.004 * breath, "chest": turn(1.5 * breath), "head": turn(-1.5 * breath, 5 * math.sin(2 * math.pi * t + 1))}
    for side, way in (("l", 1), ("r", -1)):
        leg(pose, side, pose["lift"], 0.02 * way, 0)
        pose[f"arm_{side}"] = turn(2 * breath + 3, 0, way * (8 + breath))
        pose[f"fore_{side}"] = turn(-14)
    return pose


def wave(t):
    pose, up = stand(0), smooth(min(1, t * 5, (1 - t) * 5))
    pose["arm_r"] = turn(-10 * up, 0, -8 - 125 * up)
    pose["fore_r"] = turn(-14 * (1 - up), 0, up * (-35 + 28 * math.sin(6 * math.pi * t)))
    pose["head"] = turn(0, 0, 6 * up)
    return pose


def jump(t):
    up = smooth(min(1, t * 2))
    pose = {"lift": 0.895, "hips": turn(6 * up), "chest": turn(4 * up), "head": turn(-8 * up)}
    leg(pose, "l", 0.895, 0.22 * up, 0.3 * up, 15 * up)
    leg(pose, "r", 0.895, -0.18 * up, 0.16 * up, 45 * up)
    for side, way in (("l", 1), ("r", -1)):
        pose[f"arm_{side}"] = turn(-way * 25 * up, 0, way * (8 + 60 * up))
        pose[f"fore_{side}"] = turn(-14 - 30 * up)
    return pose


def fall(t):
    """Onto the back."""
    t, pose = min(1, t * 1.3), stand(0)
    down = t * t
    pose["lift"] = 0.895 - 0.77 * down
    pose["hips"] = turn(-88 * down)
    pose["chest"] = turn(8 * math.sin(math.pi * t))
    for side, way in (("l", 1), ("r", -1)):
        bent = 50 * math.sin(math.pi * t) + 6
        pose[f"thigh_{side}"] = turn(-bent, 0, way * 8 * down)
        pose[f"shin_{side}"] = turn(bent * 1.3)
        pose[f"foot_{side}"] = turn(25 * down)
        pose[f"arm_{side}"] = turn(-60 * math.sin(math.pi * t), 0, way * (8 + 50 * down))
    return pose


CLIPS = {
    "Idle": (3.0, stand),
    "Walk": (0.95, lambda t: gait(t, 0.6, 0.62, 0.1, 0.85, 0.018, 3, 24, 20)),
    "Run": (0.6, lambda t: gait(t, 0.36, 0.72, 0.3, 0.83, -0.035, 12, 42, 80)),
    "Jump": (0.5, jump),
    "Wave": (1.8, wave),
    "Fall": (1.0, fall),
}

# ---- The file
data, views, accessors = bytearray(), [], []


def put(rows, kind, code, shape, **more):
    flat = [v for row in rows for v in (row if isinstance(row, (list, tuple)) else [row])]
    raw = struct.pack(f"<{len(flat)}{code}", *flat)
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
    data.extend(raw + bytes(-len(raw) % 4))
    accessors.append({"bufferView": len(views) - 1, "componentType": kind, "count": len(rows), "type": shape, **more})
    return len(accessors) - 1


names = list(JOINTS)
nodes = [{"name": n, "translation": list(JOINTS[n][1]), "children": []} for n in names]
for n in names:
    if JOINTS[n][0]:
        nodes[names.index(JOINTS[n][0])]["children"].append(names.index(n))
balls, meshes = {}, []
for part, color, square, at, size in SHAPES:
    if square not in balls:
        corners, normals, order = ball(square)
        low, high = ([f(c[i] for c in corners) for i in range(3)] for f in (min, max))
        balls[square] = put(corners, 5126, "f", "VEC3", min=low, max=high), put(normals, 5126, "f", "VEC3"), put(order, 5123, "H", "SCALAR")
    a, b, c = balls[square]
    mesh = {"primitives": [{"attributes": {"POSITION": a, "NORMAL": b}, "indices": c, "material": list(COLORS).index(color)}]}
    moves = faces(at)
    if moves:
        corners = ball(square)[0]
        rows = [[move(*c) for c in corners] for move in moves.values()]
        ends = [{"min": [min(d[i] for d in row) for i in range(3)], "max": [max(d[i] for d in row) for i in range(3)]} for row in rows]
        mesh["primitives"][0]["targets"] = [{"POSITION": put(row, 5126, "f", "VEC3", **end)} for row, end in zip(rows, ends)]
        mesh["extras"] = {"targetNames": list(moves)}
    if mesh not in meshes:
        meshes.append(mesh)
    nodes[names.index(part)]["children"].append(len(nodes))
    nodes.append({"mesh": meshes.index(mesh), "translation": list(at), "scale": list(size)})
for n in nodes:
    if not n.get("children", True):
        del n["children"]

animations = []
for name, (seconds, pose) in CLIPS.items():
    poses = [pose(i / FRAMES) for i in range(FRAMES + 1)]
    times = [seconds * i / FRAMES for i in range(FRAMES + 1)]
    clock = put(times, 5126, "f", "SCALAR", min=[0], max=[seconds])
    channels, samplers = [], []

    def track(node, path, values, shape):
        channels.append({"sampler": len(samplers), "target": {"node": names.index(node), "path": path}})
        samplers.append({"input": clock, "output": put(values, 5126, "f", shape)})

    track("hips", "translation", [(0, p["lift"], 0) for p in poses], "VEC3")
    for n in names:
        track(n, "rotation", [p.get(n, (0, 0, 0, 1)) for p in poses], "VEC4")
    animations.append({"name": name, "channels": channels, "samplers": samplers})

text = json.dumps({
    "asset": {"version": "2.0", "generator": "games/stroll/figure.py"},
    "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes, "meshes": meshes,
    "materials": [{"name": n, "pbrMetallicRoughness": {"baseColorFactor": [*c, 1], "metallicFactor": 0, "roughnessFactor": 0.8}} for n, c in COLORS.items()],
    "animations": animations, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(data)}],
}, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
out = pathlib.Path(__file__).parent / "assets" / "figure.glb"
out.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)) + struct.pack("<I4s", len(text), b"JSON") + text
                + struct.pack("<I4s", len(data), b"BIN\0") + data)
print(out, out.stat().st_size, "bytes")
