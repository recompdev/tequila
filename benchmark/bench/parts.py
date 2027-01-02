"""parts.py: put the benchmark runs short, medium and long together from parts.

  build [NAME ...]     make the scenes from scenes/NAME/parts.txt (without the game, seconds). Needs the recordings named there after `from`

parts.txt: `default KEY VALUE` holds for all parts, `part NAME KIND` begins a part, with `KEY VALUE` lines below it.
KIND: walk (the player stands or walks, the traffic drives), drive (a car drives the recorded way), flight (the camera flies).
KEY: from RECORDING START END | place X Y Z HEADING | clock | minute (milliseconds per minute in the game) | date | weather | seed | crowd (0 to 10 times as many pedestrians) | car | vehicles | radius |
     parked (so many parked cars of the recording, the nearest first; 45 for walk and flight, 0 = the game's own for drive) |
     path X Y [X Y ...] (the player walks along it, with a camera of its own behind; several lines continue each other) | stand SECONDS (look on first) | pace M/S |
     view HEIGHT DISTANCE PITCH TURN (a camera of its own behind the player) | ground DISTANCE HEIGHT ... (the ground along `path`, in metres) | measure AT LENGTH | at SECOND COMMAND | leg SECONDS X Y Z PITCH HEADING | guard X Y Z HEADING [CAR]
`guard`: a standing emergency vehicle with its lights on, a police van unless CAR says otherwise. Cars whose way leads through one, or too close to the player, are left out.
While a part is set up (cars appear) the camera looks at the sky and the player is hidden; the picture comes after. `at` goes before a measuring of the same second."""
import math, re, subprocess, sys
from pathlib import Path
import scenes
from scenes import SC, REC, WEATHER, WET, own, cut, model, rain
RIOT = 'riot'
KEYS = dict(clock='23:00', minute='60000000', date='21 6 2026', weather='sunny', seed='7', crowd='1', car='jugular', vehicles='110', radius='220', parked='', stand='5', pace='1.55')
MANY = ('measure', 'at', 'leg', 'guard', 'path')


def read(name):
    f = SC/name/'parts.txt'; std, parts = dict(KEYS), []
    for n, l in enumerate(f.read_text(encoding='utf-8').splitlines(), 1):
        w = l.split('#')[0].split()
        if not w: continue
        if w[0] == 'default': std[w[1]] = ' '.join(w[2:]); continue
        if w[0] == 'part': parts.append(dict(name=w[1], kind=w[2], **{k: [] for k in MANY})); continue
        if not parts: sys.exit(f'{f} line {n}: `part NAME KIND` has to come first')
        if w[0] in MANY: parts[-1][w[0]].append(w[1:])
        elif w[0] in (*KEYS, 'from', 'place', 'view', 'ground'): parts[-1][w[0]] = ' '.join(w[1:])
        else: sys.exit(f'{f} line {n}: unknown word `{w[0]}`')
    out = [{**std, **p} for p in parts]
    for p in out:
        p['weather'] = str(WEATHER.get(p['weather'], p['weather']))
        if p['kind'] not in ('walk', 'drive', 'flight') or 'from' not in p: sys.exit(f'{f}: part {p["name"]}: KIND is walk, drive or flight, and `from` is needed')
        if len({q['name'] for q in out}) < len(out): sys.exit(f'{f}: two parts have the same name')
    return out


def walk(p):
    """The player every tenth of a second: time, place, heading. Round corners, a turn spread over about four seconds."""
    x, y, z, h = map(float, p['place'].split()); c = [float(v) for l in p['path'] for v in l]; pts = [(x, y), *zip(c[::2], c[1::2])]
    stand, v = float(p['stand']), float(p['pace']); m = [0]
    for a, b in zip(pts, pts[1:]): m.append(m[-1] + math.dist(a, b))
    def on(s):
        s = min(max(s, 0), m[-1]); i = max(i for i in range(len(pts) - 1) if m[i] <= s); k = (s - m[i]) / (m[i + 1] - m[i]); a, b = pts[i], pts[i + 1]
        return a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k
    def round_(s, w=1.2):
        q = [on(s + w * i / 6) for i in range(-6, 7)] if w < s < m[-1] - w else [on(s + min(w, s, max(m[-1] - s, 0)) * i / 6) for i in range(-6, 7)]
        return sum(a for a, _ in q) / 13, sum(b for _, b in q) / 13
    n = int((stand + m[-1] / v) * 10) + 1; at = [round_((i / 10 - stand) * v) for i in range(n)]; look = []
    for i in range(n):
        if i / 10 < stand: look.append((-math.sin(math.radians(h)), math.cos(math.radians(h)))); continue
        a, b = at[max(i - 3, 0)], at[min(i + 3, n - 1)]; l = math.dist(a, b)
        look.append(((b[0] - a[0]) / l, (b[1] - a[1]) / l) if l > .05 else look[-1])
    soft = []
    for i in range(n):
        q = [(look[min(max(i + j, 0), n - 1)], 1 + math.cos(math.pi * j / 26)) for j in range(-25, 26)]
        soft.append(math.degrees(math.atan2(-sum(a[0] * k for a, k in q), sum(a[1] * k for a, k in q))))
    g = [float(v) for v in p.get('ground', f'0 {z}').split()]; g = list(zip(g[::2], g[1::2]))
    def ground(s):  # straight between the given points, smoothed over three metres
        def raw(s):
            if s <= g[0][0]: return g[0][1]
            return next((a[1] + (b[1] - a[1]) * (s - a[0]) / (b[0] - a[0]) for a, b in zip(g, g[1:]) if s <= b[0]), g[-1][1])
        return sum(raw(s + j / 2) for j in range(-3, 4)) / 7
    return [(i / 10, *at[i], ground((i / 10 - stand) * v), soft[i]) for i in range(n)]


def walk_file(d, p):
    up, back, pitch, turn = map(float, p.get('view', '1.9 3.6 -7 0').split()); out = []
    for t, x, y, z, h in walk(p):
        b = math.radians(h + turn); out.append(f'{t:.1f} {x:.2f} {y:.2f} {z:.2f} {x + back * math.sin(b):.3f} {y - back * math.cos(b):.3f} {z + up:.2f} {pitch:g} {(h + turn) % 360:.2f}')
    (d/f'{p["name"]}-path.txt').write_text('\n'.join(out) + '\n', newline='\n')
    return out


def blocks(f):
    out = []
    for l in f.read_text().split('\n'):
        if l.startswith('car'): out.append([l])
        elif l and out: out[-1].append(l)
    return out


def traffic(d, p):
    """The traffic of the stretch, each car from where the game made it to where it took it away."""
    # begin exactly on a line of the recording, else there is no car in the first picture
    rec, lo, hi = p['from'].split(); lo = next(p[0] for p in own(rec) if p[0] >= float(lo)); hi = float(hi); tmp = d/'tmp.txt'; car, tr = d/f'{p["name"]}-car.txt', d/f'{p["name"]}-traffic.txt'
    cut(rec, lo, hi, tmp)
    parked = p['parked'] or ('0' if p['kind'] == 'drive' else '45')
    o = subprocess.run([sys.executable, 'make_ride.py', str(tmp), str(car), str(tr), '--cars', p['vehicles'], '--near', p['radius'], '--whole', '--parked', parked, '--rest', str(REC/rec/'ride.txt'), '--names', str(scenes.NAMES)], capture_output=True, text=True); tmp.unlink()
    if o.returncode: sys.exit(o.stderr[-800:])
    guards = [(float(w[0]), float(w[1])) for w in p['guard']]; mine = walk(p) if p['path'] else []
    if guards or mine:
        if not mine: guards.append(tuple(map(float, p['place'].split()[:2])))
        def free(b):
            pts = [tuple(map(float, l.split()[:3])) for l in b[1:]]
            if ' parked' in b[0]: return all(math.dist(pts[0][1:], g) > 7 for g in guards) and all(math.dist(pts[0][1:], w[1:3]) > 1.9 for w in mine)
            for q, r in zip(pts, pts[1:] or pts):
                for i in range(6):
                    k = i / 5; t, *at = (u + (o - u) * k for u, o in zip(q, r))
                    if any(math.dist(at, g) < 5 for g in guards): return False
                    if mine and math.dist(at, mine[min(max(int(t * 10), 0), len(mine) - 1)][1:3]) < 5: return False
            return True
        every = blocks(tr); keep = [b for b in every if free(b)]; print(p['name'], f': {len(every) - len(keep)} of {len(every)} cars in the way of the emergency vehicles or the player, left out')
        tr.write_text('\n'.join(l for b in keep for l in b) + '\n', newline='\n')
    with open(tr, 'a', newline='\n') as f:
        for x, y, z, h, *was in p['guard']:
            f.write(f'car {model(was[0] if was else RIOT)[2:]} siren # {was[0] if was else RIOT}\n' + ''.join(f'{t:.3f} {x} {y} {z} 0 0 {h}\n' for t in [i * .8 for i in range(int((hi - lo) / .8) + 2)]))
    print(p['name'], *[l for l in o.stdout.splitlines() if 'on the road' in l or 'of them for' in l], sep='\n   ')
    if p['kind'] != 'drive': car.unlink()
    else:
        way = [tuple(map(float, l.split())) for l in open(car) if l[0] != '#']
        for a, b in zip(way, way[1:]):
            if math.dist(a[1:4], b[1:4]) > 80 * (b[0] - a[0]) + 1: sys.exit(f'{p["name"]}: the car jumps at {b[0]:.1f} s')
        return way


def build(name):
    d = SC/name; text, wet, seconds, length = '# Made by parts.py from parts.txt. Do not edit by hand.\nfreeze off\ntouch off\ntrainer never_wanted on\ntrainer everyone_ignores on\ntrainer hide_hud on\nweatherstays on\n', 0, 0, 0
    for p in read(name):
        n = p['name']; way = traffic(d, p)
        if 'place' in p: x, y, z, h = map(float, p['place'].split())
        elif way: _, x, y, z, _, _, h = way[0]; z += .3
        else: sys.exit(f'{n}: `place X Y Z HEADING` is missing')
        new = WET.get(p['weather'], 0); a = math.radians(h)
        text += f'\nweather {p["weather"]}\ndate {p["date"]}\nclockrate 60000000\nclock {p["clock"]}\nplayer hide\ngo {n} {x:.2f} {y:.2f} {z:.2f} {h % 360:.0f}\n' + rain(wet, new); wet = new
        text += f'camera {x:.2f} {y:.2f} {z + 3:.2f} 80 {h % 360:.0f}\n'
        text += f'population crowd {p["seed"]} {p["crowd"]}\nseed {p["seed"]}\n'
        if p['kind'] == 'drive': text += f'car {model(p["car"])}\nwait 1\n'
        text += f'traffic {n}-traffic.txt\narrive\nplayer show\n'
        if p['kind'] == 'drive': text += 'camera off\n'
        elif p['kind'] == 'flight': text += 'camera ' + ' '.join(p['leg'][0][1:]) + '\nfocus on\n'
        elif p['path']: text += 'camera ' + ' '.join(walk_file(d, p)[0].split()[4:]) + '\n'
        elif 'view' in p:
            up, back, pitch, turn = map(float, p['view'].split()); b = math.radians(h + turn)
            text += f'camera {x + back * math.sin(b):.2f} {y - back * math.cos(b):.2f} {z + up:.2f} {pitch:g} {(h + turn) % 360:.0f}\n'
        else: text += 'camera off\n'
        text += f'ready 10\nclock {p["clock"]}\nclockrate {p["minute"]}\n' + (f'walk {n}-path.txt\n' if p['path'] else '')
        text += f'drive {n}-car.txt 170\n' if p['kind'] == 'drive' else 'lookon\n'
        if any(not 1 <= float(m[1]) <= 60 for m in p['measure']): sys.exit(f'{name}, {n}: a measuring lasts 1 to 60 s, split longer ones')
        todo = sorted([(float(b[0]), 0, b[1:]) for b in p['at']] + [(float(m[0]), 1, m) for m in p['measure']], key=lambda q: q[:2]); count = 0
        for t, kind, what in todo:
            text += f'at {t:g}\n'
            if kind:
                count += 1; tag = n if len(p['measure']) == 1 else f'{n}-{count}'
                text += f'measure {tag} {what[1]}\nshot {tag}\n'; seconds += float(what[1])
            else:
                if what[0] == 'weather':
                    what[1] = str(WEATHER.get(what[1], what[1])); new = WET.get(what[1], 0)
                    text += ' '.join(what) + '\n' + rain(wet, new); wet = new
                else: text += ' '.join(what) + '\n'
        if p['kind'] == 'flight':
            text += f'zone {n}\n' + ''.join('fly ' + ' '.join(leg) + '\n' for leg in p['leg'][1:]) + f'shot {n}\nfocus off\n'; seconds += sum(float(leg[0]) for leg in p['leg'][1:])
        if p['path']: text += 'walk off\n'
        if p['kind'] != 'drive': text += 'camera off\n'
        if p['kind'] == 'drive': text += 'drive off\n'
    (d/'scene.txt').write_text(text + 'wait 1\n', newline='\n')
    print(f'{d/"scene.txt"}: {seconds:.0f} s measured')


if __name__ == '__main__':
    if len(sys.argv) < 2 or sys.argv[1] != 'build': sys.exit(__doc__)
    for n in sys.argv[2:] or [n for n in ('short', 'medium', 'long') if (SC/n/'parts.txt').exists()]: build(n)
