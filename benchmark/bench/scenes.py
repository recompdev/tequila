"""scenes.py: new benchmark scenes in minutes instead of hours.

  list                           all scenes and recordings
  places RECORDING               where a recording is at which time (every 10 s): to choose a stretch of it
  map                            a road map of all recordings (recordings/map.png): to choose the points of a way
  new NAME --from RECORDING --begin S --end S [KEY=VALUE ...]     a stretch of a recording, without the game, seconds
  new NAME --points "X,Y[,KMH] X,Y[,KMH] ..." --start X,Y [KEY=VALUE ...]     a new way; the game's own driver drives it once in the game
  build NAME                     make the scene from its recipe.txt again (after every change of the recipe)

All of a scene is in scenes/NAME/recipe.txt. The same way in another situation: `new` with the same seconds and other KEY=VALUE.
KEY: clock, minute (milliseconds per minute in the game), date, weather, seed, car, foot, section, gap, style, speed, vehicles, radius, at.
weather: sunny cloudy overcast haze fog rain heavy-rain thunderstorm hurricane sandstorm. Coordinates with a minus: --start=-419,-358
Rain and wet roads are there at once with rain (half), heavy-rain, thunderstorm and hurricane (full).
Situation: "at=60 weather thunderstorm", "at=90 explode 7 1 12 1.5 45 80 1" (KIND STRENGTH LENGTH GAP NEAR FAR LOWER), "at=40 set KEY VALUE"."""
import argparse, bisect, collections, json, math, os, re, shutil, subprocess, sys, time
from pathlib import Path
import tools
here = Path(__file__).resolve().parent; os.chdir(here)
REC, SC = Path('recordings'), Path('scenes'); GRID = 4
NAMES = here.parents[1]/'native'/'crates'/'tequila-pc'/'src'/'trainer'/'vehicles.rs'
DEFAULT = dict(clock='5:00', minute='2400', date='21 6 2026', weather='am_sunny', seed='7', car='jugular', foot='11', section='30', gap='6',
               style='786603', speed='60', vehicles='80', radius='220')
# The kinds of weather of the trainer by their number in the game; any other name goes to the game as it is
WEATHER = {'sunny': 0x614a1f91, 'cloudy': 0x744768b7, 'overcast': 0xbb898d2d, 'haze': 0x600eb461, 'fog': 0xd61bde01, 'rain': 0x1a537e25, 'heavy-rain': 0x2392c7ac, 'thunderstorm': 0x48277893, 'hurricane': 0x03653f47, 'sandstorm': 0xb17f6111}
# `rain` is light rain under a bright sky, it gets properly wet from `heavy-rain` on.
# Tenths of rain and wetness the trainer sets at once: by itself the game builds both up over minutes
WET = {str(WEATHER['rain']): 5, str(WEATHER['heavy-rain']): 10, str(WEATHER['thunderstorm']): 10, str(WEATHER['hurricane']): 10}
# Steps that cannot change anything during the drive that repeatability needs
MAY = {'weather', 'explode', 'clock', 'clockrate', 'set', 'shot', 'trainer'}


def read(name):
    f = SC/name/'recipe.txt'
    if not f.exists(): sys.exit(f'{f} is missing')
    r = dict(DEFAULT); r['point'], r['at'] = [], []
    for n, l in enumerate(f.read_text(encoding='utf-8').splitlines(), 1):
        l = l.split('#')[0].strip()
        if not l: continue
        k, _, v = l.partition(' '); v = v.strip()
        if k in ('point', 'at'): r[k].append(v.split())
        elif k in DEFAULT or k in ('from', 'start'): r[k] = v
        else: sys.exit(f'{f} line {n}: unknown word `{k}`')
    if ('from' in r) == bool(r['point']): sys.exit(f'{f}: either `from RECORDING BEGIN END`, or `start` and `point` lines')
    if r['point'] and 'start' not in r: sys.exit(f'{f}: `start X Y Z HEADING` is missing')
    r['at'] = sorted((float(b[0]), b[1:]) for b in r['at'])
    for t, b in r['at']:
        if not b or b[0] not in MAY: sys.exit(f'{f}: `at {t:g} {" ".join(b)}`: allowed are {", ".join(sorted(MAY))}')
    for t, b in r['at']:
        if b[0] == 'weather': b[1] = str(WEATHER.get(b[1], b[1]))
    r['weather'] = str(WEATHER.get(r['weather'], r['weather'])); return r


def model(car):
    if re.fullmatch(r'(0x)?[0-9a-f]{12,16}', car): return '0x' + car.removeprefix('0x')
    m = re.search(rf'"{re.escape(car)}", (0x[0-9a-f]+)\)', NAMES.read_text(encoding='utf-8'))
    return m[1] if m else sys.exit(f'car `{car}` is not in {NAMES}')


def recorded(rec):
    """Recordings are too large for the repository: each one is made on the PC that wants it."""
    if not (REC/rec/'ride.txt').exists(): sys.exit(f'There is no recording {rec} here. `python scenes.py new NAME --start X,Y --points "X,Y X,Y ..."` makes one, see README.md')


def own(rec):
    recorded(rec)
    return [tuple(map(float, (w[0], *w[3:9]))) for w in map(str.split, open(REC/rec/'ride.txt')) if len(w) == 10 and w[1] == 'me' and '?' not in w]


def rain(old, new):
    """The trainer only knows 'one step on' (0 to 10, then 0 again), at most one a frame."""
    return 'trainer weather_rain\nwait 0.15\n' * ((new - old) % 11)


def head(r, spot, clock):
    x, y, z, h = spot
    return f"""# Made by scenes.py from recipe.txt. Do not edit by hand.
weather {r['weather']}
weatherstays on
date {r['date']}
clockrate 60000000
clock {clock}
freeze off
touch off
trainer never_wanted on
trainer everyone_ignores on
go start {x:.2f} {y:.2f} {z:.2f} {h % 360:.0f}
ready 15
{rain(0, WET.get(r['weather'], 0))}"""


def record_scene(r, d):
    s = [float(v) for v in r['start'].split()]
    (d/'places.txt').write_text(''.join(' '.join(p if len(p) > 3 else [*p, r['speed']]) + '\n' for p in r['point']))
    (d/'recording.txt').write_text(head(r, s, r['clock']) + f"""population fixed {r['seed']}
ready 15
seed {r['seed']}
beside {model(r['car'])}
wait 6
enter
arrive
population fixed {r['seed']}
clock {r['clock']}
clockrate {r['minute']}
record ride.txt
trip places.txt {r['speed']} {r['style']} trip.txt
arrive
wait 2
""", newline='\n')


def play(run, build, scene, minutes, *more):
    p = subprocess.run([sys.executable, 'play.py', run, build, str(scene), '--minutes', str(minutes), *more], capture_output=True, text=True, encoding='utf-8', errors='replace', env=dict(os.environ, PYTHONUTF8='1'))
    end = next((l for l in p.stdout.splitlines() if l.startswith('END:')), '')
    if p.returncode or 'ended by itself | exit 0' not in end or not end.endswith('none'): sys.exit((p.stdout + p.stderr)[-1500:])
    return end


def cut(rec, lo, hi, out):
    """The lines from LO to HI, the time from zero; the traffic lights as they were at LO."""
    lights, body = {}, []
    for l in open(REC/rec/'ride.txt'):
        w = l.split()
        if len(w) < 7: continue
        t = float(w[0])
        if t > hi: break
        if w[1] == 'light':
            if t <= lo: lights[w[2], w[3]] = (t, w)
            else: body.append(f'{t - lo:.4f} ' + ' '.join(w[1:]) + '\n')
        elif t >= lo: body.append(f'{t - lo:.4f} ' + ' '.join(w[1:]) + '\n')
    with open(out, 'w', newline='\n') as f:
        for t, w in lights.values():
            f.write(f'0.0000 light {w[2]} {w[3]} {w[4]} {(int(w[5]) + round((lo - t) * 1000)) % int(w[4])} {w[6]}\n')
        f.writelines(body)


def sections(length, part, pause, events):
    """The sections; where something happens a new one begins, so that it always counts in the same place."""
    out, t = [], 6.0; todo = [e for e in events if e[0] < length - 1]
    if len(todo) < len(events): print(f'Note: {len(events) - len(todo)} situation(s) lie after the end of the drive ({length:.0f} s) and are left out')
    while True:
        while todo and todo[0][0] <= t + 0.5:
            out.append(('do', *todo.pop(0)))
        end = min(length - 1, todo[0][0] - 1 if todo else 1e9); n = min(part, end - t)
        if n >= 8: out.append(('measure', t, n)); t += n + pause
        elif todo: t = todo[0][0]
        else: return out


def build(name):
    r = read(name); d = SC/name; m0 = [int(v) for v in r['clock'].split(':')]
    tmp = d/'ride-part.txt'
    if 'from' in r:
        rec, lo, hi = r['from'].split(); recorded(rec); lo, hi = float(lo), float(hi); way = own(rec)
        if hi > way[-1][0] or lo >= hi: sys.exit(f'{rec} goes from 0 to {way[-1][0]:.0f} s')
        # begin where the car is slowest within the next seconds
        pace = [(math.dist(a[1:4], b[1:4]) / (b[0] - a[0]), a[0]) for a, b in zip(way, way[1:]) if lo <= a[0] <= min(lo + 8, hi) and b[0] > a[0]]
        slow, lo = min(pace); print(f'begins at {lo:.1f} s, the car does {slow * 3.6:.0f} km/h there')
        cut(rec, lo, hi, tmp); src = tmp
    else:
        rec = name
        if not (REC/name/'ride.txt').exists():
            record_scene(r, d)
            print("The game's own driver drives the way once, please do not touch the PC", flush=True); run = f'recording-{name}-{time.strftime("%m%d-%H%M%S")}'
            # without frame generation and with few pixels: so traffic and drive run most evenly
            print(play(run, tools.build(), d/'recording.txt', 30, '--ini', 'upscaler=dlss', '--ini', 'upscaler_mode=performance', '--ini', 'frame_generation=off'))
            (REC/name).mkdir(parents=True, exist_ok=True); shutil.move(d/'ride.txt', REC/name/'ride.txt')
            (REC/name/'info.json').write_text(json.dumps({k: r[k] for k in ('clock', 'minute', 'date', 'weather', 'seed', 'car')}, indent=1))
            skipped = [l[-160:] for l in open(tools.DATA/'play'/run/'outer.log', encoding='utf-8', errors='replace') if 'trip' in l and 'skip' in l]
            print(*skipped, sep='')
        lo, src = 0, REC/name/'ride.txt'
    out = subprocess.run([sys.executable, 'make_ride.py', str(src), str(d/'car.txt'), str(d/'traffic.txt'), '--cars', r['vehicles'], '--near', r['radius'], '--names', str(NAMES)], capture_output=True, text=True)
    if out.returncode: sys.exit(out.stderr[-800:])
    print(out.stdout.strip())
    if tmp.exists(): tmp.unlink()
    way = [tuple(map(float, l.split())) for l in open(d/'car.txt') if l[0] != '#']; length = way[-1][0]
    if r['point']: x, y, z, h = [float(v) for v in r['start'].split()]
    else:  # beside the car, left of it, as it stood in the recording
        _, x, y, z, _, _, h = way[0]; a = math.radians(h); x, y, z = x - 2.2 * math.cos(a), y - 2.2 * math.sin(a), z + 0.25
    a = math.radians(h); f, s = (-math.sin(a), math.cos(a)), (math.cos(a), math.sin(a))
    # `clock` is the time at the beginning of the scene
    foot = float(r['foot']); clock = f'{m0[0]}:{m0[1]:02}'; text = head(r, (x, y, z, h), clock)
    text += f"population crowd {r['seed']}\nready 15\nseed {r['seed']}\ntraffic traffic.txt\narrive\ngo start {x:.2f} {y:.2f} {z:.2f} {h % 360:.0f}\nbeside {model(r['car'])}\narrive\n"
    if foot:
        text += f'camera {x - 7.6 * f[0] - .9 * s[0]:.1f} {y - 7.6 * f[1] - .9 * s[1]:.1f} {z + 2.6:.1f} -8 {(h - 5) % 360:.0f}\nwait 4\nclock {clock}\nmeasure foot {foot:g}\nshot foot\ncamera off\n'
    text += f"enter\narrive\nshot in-car\npopulation crowd {r['seed']}\nclock {clock}\nclockrate {r['minute']}\ndrive car.txt 170\n"
    n, wet = 0, WET.get(r['weather'], 0)
    for kind, t, what in sections(length, float(r['section']), float(r['gap']), r['at']):
        if kind == 'do':
            text += f'at {t:g}\n{" ".join(what)}\n'
            if what[0] == 'weather': text += rain(wet, WET.get(what[1], 0)); wet = WET.get(what[1], 0)
        else: n += 1; text += f'at {t:g}\nmeasure {name}-{n} {what:.0f}\nshot {name}-{n}\n'
    (d/'scene.txt').write_text(text + 'wait 2\n', newline='\n'); check(name)
    print(f'{d/"scene.txt"}: {length:.0f} s of driving, {n} sections{" and one on foot" if foot else ""}, a run takes about {(length + foot + 95) / 60:.0f} minutes')


def check(name):
    """What the game's parser asks for, and what makes a drive unbelievable, checked without the game."""
    d = SC/name; bad = []
    way = [tuple(map(float, l.split())) for l in open(d/'car.txt') if l[0] != '#']
    for a, b in zip(way, way[1:]):
        if b[0] <= a[0]: bad.append(f'car: time stands still at {b[0]}')
        elif math.dist(a[1:4], b[1:4]) > 80 * (b[0] - a[0]) + 1: bad.append(f'the car jumps at {b[0]:.1f} s')
    last, light, cars = None, {}, 0
    for n, l in enumerate(open(d/'traffic.txt'), 1):
        w = l.split('#')[0].split()
        if not w: continue
        if w[0] == 'car': last = None; cars += 1
        elif w[0] == 'light':
            if light.get((w[2], w[3]), -1) >= float(w[1]) or float(w[4]) < 1000: bad.append(f'traffic light, line {n}')
            light[w[2], w[3]] = float(w[1])
        else:
            if len(w) != 7 or last is not None and float(w[0]) <= last: bad.append(f'traffic, line {n}')
            last = float(w[0])
    if not cars: bad.append('no traffic')
    if bad: sys.exit('The scene cannot be used: ' + '; '.join(bad[:5]))


def roads():
    """Where cars drove in the recordings: grid cell -> x y z heading. Worked out once, and again after every new recording."""
    cache = REC/'roads.csv'; src = sorted(REC.glob('*/ride.txt'))
    if not cache.exists() or cache.stat().st_mtime < max((f.stat().st_mtime for f in src), default=0):
        # roads-extra.csv: from recordings that are not in the repository
        more = REC/'roads-extra.csv'; cell = {}
        kind, flies = '', set()  # planes, helicopters and boats are on no road
        for l in open(NAMES, encoding='utf-8'):
            if m := re.search(r'key: "(\w+)"', l): kind = m[1]
            if (m := re.search(r', 0x([0-9a-f]+)\)', l)) and kind in ('planes', 'helicopters', 'boats'): flies.add(m[1])
        for l in open(more) if more.exists() else ():
            c = tuple(map(float, l.split())); cell[round(c[0] / GRID), round(c[1] / GRID)] = c
        for f in src:
            was = {}
            for l in open(f):
                w = l.split()
                if len(w) != 10 or '?' in w or w[2] in flies or w[9] != '5' and w[1] != 'me': continue
                x, y, z = float(w[3]), float(w[4]), float(w[5]); o = was.get(w[1]); was[w[1]] = (x, y)
                if o and .3 < math.dist(o, (x, y)) < 8: cell.setdefault((round(x / GRID), round(y / GRID)), (x, y, z, float(w[8])))
        cache.write_text(''.join('%.1f %.1f %.2f %.0f\n' % c for c in cell.values()))
    return [tuple(map(float, l.split())) for l in open(cache)]


def snap(x, y, all_):
    q = min(all_, key=lambda c: math.dist(c[:2], (x, y))); far = math.dist(q[:2], (x, y))
    if far > 60: sys.exit(f'{x:g},{y:g}: the nearest known road is {far:.0f} m away. Choose a point with `map`')
    return q


def numbers(text, what):
    try: v = [float(x) for x in text.split(',')]
    except ValueError: v = []
    return v if len(v) in (2, 3) and all(map(math.isfinite, v)) else sys.exit(f'{what} {text}: want X,Y (points also X,Y,KMH), e.g. -419,-358')


def new(a, extra):
    d = SC/a.name
    if (d/'recipe.txt').exists(): sys.exit(f'{d}/recipe.txt exists already: change it there, then `build {a.name}`')
    if not re.fullmatch(r'[a-z0-9-]+', a.name) or a.name in ('foot',): sys.exit('NAME: only a-z, 0-9 and -')
    if (d/'scene.txt').exists(): sys.exit(f'{d} is a scene already, and not one of a recipe. Take another name')
    lines = [f'# Scene {a.name}. After every change: python scenes.py build {a.name}']; given = {}
    for kv in extra:
        k, _, v = kv.partition('=')
        if k not in DEFAULT and k != 'at': sys.exit(f'`{kv}`: possible are {", ".join(DEFAULT)} and at="SECOND COMMAND"')
        ats = given.setdefault('at', []) if k == 'at' else None
        if ats is None: given[k] = v
        else: ats.append(v)
    if a.source:
        recorded(a.source); info = json.loads((REC/a.source/'info.json').read_text()); lines.append(f'from {a.source} {a.begin:g} {a.end:g}')
        # the time of day as at this place of the recording, unless asked otherwise
        h, m = map(int, info['clock'].split(':')); m = h * 60 + m + int(a.begin * 1000 / int(info['minute'])); info['clock'] = f'{m // 60 % 24}:{m % 60:02}'
        given = {k: info[k] for k in ('clock', 'minute', 'date', 'weather', 'seed', 'car')} | given
    else:
        if not a.points or not a.start: sys.exit('either --from/--begin/--end, or --start and --points')
        s = numbers(a.start, '--start'); points = [numbers(p, '--points') for p in a.points.split()]; all_ = roads(); q = snap(*s[:2], all_)
        # at the roadside, beside the lane
        b = math.radians(q[3]); lines.append(f'start {q[0] - 2.2 * math.cos(b):.1f} {q[1] - 2.2 * math.sin(b):.1f} {q[2] + .25:.2f} {q[3] % 360:.0f}')
        for v in points:
            q = snap(*v[:2], all_); lines.append(f'point {q[0]:.1f} {q[1]:.1f} {q[2]:.2f}' + (f' {v[2]:g}' if len(v) > 2 else ''))
    lines += [f'{k} {v}' for k, v in given.items() if k != 'at'] + [f'at {v}' for v in given.get('at', [])]
    d.mkdir(parents=True, exist_ok=True); (d/'recipe.txt').write_text('\n'.join(lines) + '\n', encoding='utf-8'); build(a.name)


def places(rec):
    way = own(rec); every = {}
    for l in open(REC/rec/'ride.txt'):
        w = l.split()
        if len(w) == 10 and w[9] == '5': every.setdefault(int(float(w[0])), {})[w[1]] = (float(w[3]), float(w[4]))
    times = [q[0] for q in way]; print(' sec.      X      Y      Z  km/h  cars within 80 m')
    for t in range(0, int(times[-1]), 10):
        i = bisect.bisect_left(times, t); j = min(bisect.bisect_left(times, t + 3), len(way) - 1); q = way[i]
        v = math.dist(q[1:4], way[j][1:4]) / max(way[j][0] - q[0], .1) * 3.6
        print(f'{t:5d} {q[1]:6.0f} {q[2]:6.0f} {q[3]:6.1f} {v:5.0f}  {sum(math.dist(q[1:3], c) < 80 for c in every.get(t, {}).values()):3d}')


def chart():
    from PIL import Image, ImageDraw
    all_ = roads(); x0, x1 = min(c[0] for c in all_) - 100, max(c[0] for c in all_) + 100; y0, y1 = min(c[1] for c in all_) - 100, max(c[1] for c in all_) + 100
    k = 4000 / max(x1 - x0, y1 - y0); im = Image.new('RGB', (int((x1 - x0) * k), int((y1 - y0) * k)), 'white'); g = ImageDraw.Draw(im); at = lambda x, y: ((x - x0) * k, (y1 - y) * k)
    for v in range(math.ceil(x0 / 500) * 500, int(x1), 500): g.line([at(v, y0), at(v, y1)], fill='#ddd'); g.text(at(v, y1 - 10), str(v), fill='red', font_size=28)
    for v in range(math.ceil(y0 / 500) * 500, int(y1), 500): g.line([at(x0, v), at(x1, v)], fill='#ddd'); g.text(at(x0 + 10, v), str(v), fill='blue', font_size=28)
    for x, y, *_ in all_: p = at(x, y); g.ellipse([p[0] - 2, p[1] - 2, p[0] + 2, p[1] + 2], fill='black')
    im.save(REC/'map.png'); print(f'{here/REC/"map.png"}: {len(all_)} points on roads, X {x0:.0f} to {x1:.0f} (red), Y {y0:.0f} to {y1:.0f} (blue)')


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); s = p.add_subparsers(dest='do', required=True)
    s.add_parser('list'); s.add_parser('map'); q = s.add_parser('places'); q.add_argument('recording'); q = s.add_parser('build'); q.add_argument('name')
    q = s.add_parser('new'); q.add_argument('name'); q.add_argument('--from', dest='source'); q.add_argument('--begin', type=float, default=0); q.add_argument('--end', type=float, default=1e9); q.add_argument('--start'); q.add_argument('--points')
    a, extra = p.parse_known_args()
    if extra and a.do != 'new': p.error(f'unknown: {extra}')
    if a.do == 'list':
        about = lambda f: next((l.lstrip('# ') for l in f.read_text(encoding='utf-8').splitlines() if l.strip()), '')
        for d in sorted(SC.iterdir()):
            if (d/'scene.txt').exists(): print(f'  {d.name:18} {about(next(f for f in (d/"parts.txt", d/"recipe.txt", d/"scene.txt") if f.exists())).split(". ")[0]}')
        print('\nRecordings:', *(f.parent.name for f in REC.glob('*/ride.txt')))
    elif a.do == 'places': places(a.recording)
    elif a.do == 'map': chart()
    elif a.do == 'build': build(a.name)
    else:
        if a.source: a.end = min(a.end, own(a.source)[-1][0])
        new(a, extra)


if __name__ == '__main__': main()
