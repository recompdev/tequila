#!/usr/bin/env python3
"""make_ride.py RIDE OWN TRAFFIC [--cars N] [--near M]: a drive with the traffic around it, from what `record` wrote during a `trip`.

RIDE: `seconds id model x y z pitch roll yaw population` a line, `me` for the player's car, and `seconds light x y cycle at red` for the traffic lights. OWN: the file for `drive`, TRAFFIC: the one for `traffic`.
Every vehicle keeps its model and its way as they were. As it all happened together, nothing is in anything's way."""
import argparse
import collections
import math
import pathlib
import re

p = argparse.ArgumentParser()
p.add_argument("ride"), p.add_argument("own"), p.add_argument("traffic")
p.add_argument("--cars", type=int, default=56)
p.add_argument("--near", type=float, default=160)
p.add_argument("--whole", action="store_true", help="each way from where the title made the vehicle to where it took it away: nothing comes up in sight")
p.add_argument("--parked", type=int, default=0, help="so many of those that stand, the nearest first; the title's own are then out of sight")
p.add_argument("--rest", help="the whole recording: what moves anywhere in it is not parked")
p.add_argument("--time", type=float, default=1, help="what the seconds are multiplied by")
p.add_argument("--names", default=str(pathlib.Path(__file__).parent / "../../native/crates/tequila-pc/src/trainer/vehicles.rs"))
a = p.parse_args()

kinds, kind = {}, None
for row in open(a.names, encoding="utf-8"):
    if m := re.search(r'key: "(\w+)"', row):
        kind = m[1]
    if m := re.search(r'"(\w+)", 0x([0-9a-f]+)\)', row):
        kinds[int(m[2], 16)] = (kind, m[1])
NOT = {"motorcycles", "bicycles", "boats", "helicopters", "planes", "military"}
# The title's own spawn does not make these.
NEVER_MADE = {"mobilityscooter"}

own, ways, models, lights = [], collections.defaultdict(list), {}, []
for row in open(a.ride):
    w = row.split()
    if len(w) == 7 and w[1] == "light":
        lights.append("light %.3f %s\n" % (float(w[0]) * a.time, " ".join(w[2:])))
    if len(w) != 10 or "?" in w:
        continue
    q = (float(w[0]) * a.time, *map(float, w[3:9]))
    if w[1] == "me":
        own.append(q)
    else:
        ways[w[1]].append(q)
        models[w[1]] = int(w[2], 16)
at = {round(q[0], 3): q for q in own}


def even(way):
    """The noise of single samples taken out: the mean of three, the middle one twice; not where it stands."""
    out = [way[0]]
    for b, c, d in zip(way, way[1:], way[2:]):
        near = lambda v, w: v + (w - v + 540) % 360 - 180
        out.append((c[0], *((b[n] + 2 * c[n] + d[n]) / 4 for n in (1, 2, 3)), *((near(c[n], b[n]) + 2 * c[n] + near(c[n], d[n])) / 4 for n in (4, 5, 6))))
    return out + [way[-1]]


def thin(way):
    """Without what a vehicle that stands says again; whole where it moves."""
    out = [way[0]]
    for q, r in zip(way[1:], way[2:] + [way[-1]]):
        still = math.dist(out[-1][1:4], q[1:4]) < 0.01 and math.dist(q[1:4], r[1:4]) < 0.01 and math.dist(out[-1][4:], q[4:]) < 0.1
        if not still or r[0] - out[-1][0] > 0.8:
            out.append(q)
    return out + ([way[-1]] if out[-1][0] < way[-1][0] else [])


def write(out, way):
    for q in thin(way):
        out.write("%.3f %.3f %.3f %.3f %.2f %.2f %.2f\n" % q)


moved, first = set(), {}
for row in open(a.rest) if a.rest else ():
    w = row.split()
    if len(w) == 10 and "?" not in w and w[1] != "me":
        q = tuple(map(float, w[3:6]))
        if math.dist(first.setdefault(w[1], q), q) > 2:
            moved.add(w[1])

left, parts, stand = collections.Counter(), [], []
for name, way in ways.items():
    if kinds.get(models[name], ("bicycles", "?"))[0] in NOT or kinds[models[name]][1] in NEVER_MADE:
        left["not a car"] += 1
        continue
    pieces, piece = [], [way[0]]
    for q, r in zip(way, way[1:]):
        if r[0] - q[0] > 0.5 or math.dist(q[1:4], r[1:4]) > 70 * (r[0] - q[0]) + 0.5:
            pieces.append(piece)
            piece = []
        piece.append(r)
    for piece in pieces + [piece]:
        far = [math.dist(q[1:3], at[k][1:3]) if (k := round(q[0], 3)) in at else 9e9 for q in piece]
        near = [i for i, d in enumerate(far) if d < a.near]
        if not near:
            continue
        lo, hi = (0, len(piece)) if a.whole else (max(near[0] - 20, 0), near[-1] + 20)
        piece, far = piece[lo:hi], far[lo:hi]
        if piece[-1][0] - piece[0][0] < 1.5:
            left["short"] += 1
        elif max(math.dist(piece[0][1:3], q[1:3]) for q in piece) < 2:
            if name in moved and a.parked:
                parts.append((even(piece), models[name], min(far), sum(d < 60 for d in far)))
            else:
                stand.append((min(far), models[name], piece[0]))
        else:
            parts.append((even(piece), models[name], min(far), sum(d < 60 for d in far)))

# To each a vehicle of its own model that is free then; the nearest first, as there can only be so many.
cars = []
for piece, model, closest, _ in sorted(parts, key=lambda q: q[2]):
    begins, ends = piece[0][0], piece[-1][0]
    free = [c for c in cars if c[0] == model and all(e + 1 < begins or ends + 1 < b for b, e, _ in c[1])]
    if free:
        free[0][1].append((begins, ends, piece))
    elif len(cars) < a.cars:
        cars.append((model, [(begins, ends, piece)]))
    else:
        left["no vehicle free, nearer than %d m" % (math.ceil(closest / 40) * 40)] += 1

with open(a.own, "w", newline="\n") as out:
    out.write("# Made by make_ride.py from a recording: `seconds x y z pitch roll yaw`.\n")
    write(out, even(own))
with open(a.traffic, "w", newline="\n") as out:
    out.write("# Made by make_ride.py from a recording: `car MODEL`, then `seconds x y z pitch roll yaw`; `light SECONDS X Y CYCLE AT RED`.\n")
    out.writelines(lights)
    for model, uses in cars:
        out.write(f"car {model:x} # {kinds[model][1]}\n")
        for _, _, piece in sorted(uses, key=lambda u: u[0]):
            write(out, piece)
    # (One place, one vehicle: the title may have taken one away and made another there.)
    stood = []
    for _, model, q in sorted(stand):
        if len(stood) < a.parked and all(math.dist(q[1:4], o[1:4]) > 2.5 for o in stood):
            stood.append(q)
            out.write(f"car {model:x} parked # {kinds[model][1]}\n0 %.3f %.3f %.3f %.2f %.2f %.2f\n" % q[1:])
left["parked"] = len(stand) - len(stood)
print(f"{own[-1][0]:.0f} s, {math.fsum(math.dist(q[1:3], r[1:3]) for q, r in zip(own, own[1:])) / 1000:.1f} km")
print(f"{len(ways)} vehicles recorded, {len(parts)} ways near, {sum(len(c[1]) for c in cars)} of them for {len(cars)} vehicles of {len({c[0] for c in cars})} models; left out: {dict(left)}")
print(f"{len(lights)} changes of the lights at {len({tuple(l.split()[2:4]) for l in lights})} junctions")
print("on the road, every 10 s:", *(sum(b <= t <= e for c in cars for b, e, _ in c[1]) for t in range(0, int(own[-1][0]), 10)))
