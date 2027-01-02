"""motion.py NAME "A: OPTIONS" "B: OPTIONS" ...
Compares the picture while it MOVES, in a bit more than a minute a variant. OPTIONS are those of run.py (--build, --profile, --ini, --set).
Example: python motion.py dlss "balanced: --build B" "quality: --build B --ini upscaler_mode=quality"
         python motion.py NAME --again     only evaluate the pictures again
         python motion.py NAME --windy "A: ..." "B: ..."     in a strong wind, the world goes on
         python motion.py NAME --night "A: ..." "B: ..."     ropes of light and neon signs at night
         python motion.py fg --screen "off:" "generated: --frame-generation 2x --set LARP_FG_ONLY_GENERATED=1"

The camera of scenes/motion flies past palms and trees, and stops from one frame to the next while the world is frozen. The first frame after the
stop still consists of the history of the movement, the last one shows the same view settled. So every variant brings its own truth along, from the
same pixel positions, and needs no recording of the screen.
  LOST AT STOP    how far the first standing frame is from the settled one, in the detailed parts of the picture (0 = nothing is lost in motion)
  AFTER n         the same n frames later: how fast the picture recovers
  DETAIL IN MOTION, AT REST   how many edges the first standing and the settled frame have, the first variant = 100 %
  FLICKER         how much the settled picture still changes from one frame to the next
Two runs of the same variant differ by up to 5 % in the detail in motion, by less than 1 % in that at rest, and by 15 % in what is lost.
A number is a hint, the pictures decide (shimmer has edges too): run/motion-NAME-STOP.jpg has the frames side by side, enlarged where the variants lose most.
With --windy trees sway on after the stop: LOST and AFTER then hold the swaying too, and only the pictures count.
Only frames the game renders itself are in it. With --screen the main monitor is recorded instead (needs ffmpeg), so that frames of frame generation
are seen as well; LARP_FG_ONLY_GENERATED=1 shows nothing but those. What counts then are the three frames before the stop: DETAIL IN MOTION is
theirs. Fps of these runs count for nothing."""
import re, subprocess, sys
from pathlib import Path
import run, tools
tools.pillow()
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageStat
# Pictures and not fps are compared here: at the same rate the camera moves as far from one frame to the next in every variant.
EVEN = ['--ini', 'frame_rate=60']
HERE = Path(__file__).resolve().parent; SCENE = HERE/'scenes'/'motion'/'scene.txt'; BURST = 48; TILE = 40; CROP = (300, 200); ZOOM = 2; STILL = .25  # so much of the largest step between two frames is still no movement (measured: moving at least 60 %, standing at most 7 %, as the picture settles)


def play(name, options, screen):
    build = tools.folder(run.option(options, '--build') or tools.build()); generated = tools.generation(options); which = tools.profile_in(options)
    pictures = ['--burst', str(BURST), *(('--record', '4') if screen else ())]; mark = tools.DATA/f'cache-{build}'/'warm-motion'
    command = [sys.executable, 'play.py', name, build, str(SCENE), '--overlay', 'off', '--set', f'LARP_CACHE_DIR={tools.DATA / ("cache-" + build)}', '--profile', which, *run.standard(which), *EVEN, *generated, *options]
    def once(name, *more):
        o = subprocess.run([*command[:2], name, *command[3:], *more], cwd=HERE, capture_output=True, text=True, encoding='utf-8', errors='replace', env=dict(__import__('os').environ, PYTHONUTF8='1'))
        end = next((l for l in o.stdout.splitlines() if l.startswith('END:')), '')
        if 'ended by itself | exit 0' not in end or not end.endswith('none'): sys.exit(f'{name} is not valid: {end or (o.stdout + o.stderr)[-1200:]}')
    if not mark.exists():  # what has no shader yet is left out of a picture, and would pass for a loss
        print('  a warm-up first, so that all shaders are there', flush=True); once(f'{name}-warm'); mark.parent.mkdir(parents=True, exist_ok=True); mark.touch()
    once(name, *pictures)


def bursts(name):
    """The frames of every stop, in order."""
    at = sorted((int(p.stem.split('-')[1]), p) for p in (tools.DATA/'play'/name/'burst').glob('frame-*.png')); rows = []
    for n, p in at:
        if rows and n - rows[-1][-1][0] == 1: rows[-1].append((n, p))
        else: rows.append([(n, p)])
    rows = [[p for _, p in r] for r in rows if len(r) >= BURST - 2]; stops = re.findall(r'^zone (\S+)', SCENE.read_text(encoding='utf-8'), re.M)
    if len(rows) != len(stops): sys.exit(f'{name}: pictures of {len(rows)} stops, {len(stops)} are needed')
    return dict(zip(stops, rows))


def filmed(name):
    """The same from the recordings: only the frames that are needed become pictures, None stands for the others."""
    rows = {}; ff = tools.ffmpeg(); play = tools.DATA/'play'/name
    for stop in re.findall(r'^zone (\S+)', SCENE.read_text(encoding='utf-8'), re.M):
        film = play/f'{stop}.mkv'; read = [ff, '-v', 'error', '-i', str(film), '-fps_mode', 'passthrough']
        raw = subprocess.run([*read, '-vf', 'scale=320:180:flags=area,format=gray', '-f', 'rawvideo', '-'], capture_output=True).stdout; size = 320 * 180
        small = [Image.frombytes('L', (320, 180), raw[i:i + size]) for i in range(0, len(raw) - size + 1, size)]
        if len(small) < 24: sys.exit(f'{film}: only {len(small)} pictures')
        k, end = stopped(small, film); want = [k + i for i in (*range(-3, 5), 8)] + [end]; to = play/'film'; to.mkdir(exist_ok=True)
        subprocess.run([*read[:-2], '-vf', 'select=' + '+'.join(f'eq(n\\,{i})' for i in want), '-fps_mode', 'passthrough', '-y', str(to/f'{stop}-%02d.png')], check=True)
        rows[stop] = [None] * (end + 1)
        for n, i in enumerate(want, 1): rows[stop][i] = to/f'{stop}-{n:02d}.png'
        rows[stop].append(k)
    return rows


def grey(p): return Image.open(p).convert('L')
def edges(im): return im.filter(ImageFilter.FIND_EDGES).crop((2, 2, im.width - 2, im.height - 2))
def shape(im): return ImageChops.subtract(im, im.filter(ImageFilter.BoxBlur(24)), 1, 128)  # without the brightness, to which the eye of the game adapts for seconds
def far(a, b): return ImageStat.Stat(ImageChops.difference(a, b)).mean[0]


def stopped(small, whose):
    """The first frame in which the camera stands, after the last step of the size of a movement, and the last one before it moves on."""
    d = [0] + [far(a, b) for a, b in zip(small, small[1:])]
    moves = [i for i, v in enumerate(d) if v > STILL * max(d)] + [len(d)]
    k, end = next(((i, j - 1) for i, j in zip(moves, moves[1:]) if j - i > 12), (0, 0))
    if not k: sys.exit(f'{whose}: the stop is not in it ({", ".join(f"{x:.1f}" for x in d)})')
    return k, end


def tiles(im): return im.resize((im.width // TILE, im.height // TILE), Image.BOX)


def look(files, screen):
    k = files.pop() if screen else stopped([grey(p).resize((320, 180), Image.BOX) for p in files], files[0].parent)[0]; last = grey(files[-1]); e = edges(last); detail = tiles(e.resize(last.size)); limit = sorted(detail.tobytes())[int(.6 * detail.width * detail.height)]
    mask = detail.point(lambda v: 255 if v >= limit else 0)  # the two fifths with the most detail
    fine = shape(last); lost = lambda i: tiles(ImageChops.difference(shape(grey(files[i])), fine)); mean = lambda im: ImageStat.Stat(im, mask).mean[0]
    count = lambda i: mean(tiles(edges(grey(files[i])).resize(last.size)))
    flicker = 0 if screen else sum(mean(tiles(ImageChops.difference(grey(files[-i]), grey(files[-i - 1])))) for i in range(1, 7)) / 6  # from frame to frame, long after the stop
    return dict(files=files, k=k, lost={n: mean(lost(k + n)) for n in (0, 1, 2, 4, 8)}, moving=sum(count(k - i) for i in (1, 2, 3)) / 3 if screen else count(k), detail=mean(detail), flicker=flicker, map=lost(k))


def sheet(stop, seen, out, screen):
    """A row a variant, twice: the frame before the stop, those after it and the settled one, at the two places that lose most."""
    names = list(seen); worst = None
    for n in names: worst = seen[n]['map'] if worst is None else ImageChops.add(worst, seen[n]['map'])
    size = Image.open(seen[names[0]]['files'][-1]).size; places = []; data = worst.filter(ImageFilter.BoxBlur(2)).copy(); w, h = CROP
    for _ in range(2):
        v = list(data.tobytes()); i = v.index(max(v)); x, y = (i % data.width) * TILE, (i // data.width) * TILE
        x, y = min(max(x + TILE // 2 - w // 2, 0), size[0] - w), min(max(y + TILE // 2 - h // 2, 0), size[1] - h); places.append((x, y))
        ImageDraw.Draw(data).rectangle(((x - w) // TILE, (y - h) // TILE, (x + 2 * w) // TILE, (y + 2 * h) // TILE), fill=0)
    cols = [*((f'stop {n:+}' if n else 'first standing', n) for n in ((-3, -2, -1, 0) if screen else (-1, 0, 1, 3))), ('settled', None)]; cw, ch = w * ZOOM + 6, h * ZOOM + 24
    im = Image.new('RGB', (cw * len(cols), ch * len(names) * len(places)), 'white'); draw = ImageDraw.Draw(im); y = 0
    for px, py in places:
        for n in names:
            s = seen[n]
            for c, (title, at) in enumerate(cols):
                p = s['files'][-1 if at is None else s['k'] + at]
                im.paste(Image.open(p).convert('RGB').crop((px, py, px + w, py + h)).resize((w * ZOOM, h * ZOOM), Image.LANCZOS), (cw * c, y + 20)); draw.text((cw * c + 4, y + 4), f'{n}: {title}', fill='black')
            y += ch
    im.save(out, quality=93)


def main():
    global SCENE, STILL
    a = sys.argv[1:]
    for other, still in (('windy', .4), ('night', .15)):  # what sways is no movement of the camera, and in the dark noise counts for more
        if '--' + other in a: a.remove('--' + other); SCENE = SCENE.with_name(other + '.txt'); STILL = still
    if len(a) < 2 or a[0].startswith('-'): sys.exit(__doc__)
    if wrong := [v for v in a if v.startswith('-') and v not in ('--again', '--screen')]: sys.exit(f'{wrong[0]}: no such option. There are --again, --screen, --windy and --night; options of a variant belong behind its name, all between quotation marks')
    name, again, screen = tools.name(a[0]), '--again' in a, '--screen' in a; want = tools.variants(v for v in a[1:] if v not in ('--again', '--screen'))
    if not want and not again: sys.exit(f'What is to be compared? python motion.py {name} "A: OPTIONS" "B: OPTIONS"')
    results = tools.ROOT/'run'; results.mkdir(parents=True, exist_ok=True); listed = results/f'motion-{name}.txt'
    if again and not want and not listed.exists(): sys.exit(f'There are no pictures of {name} yet: run it once without --again')
    if again and not want: want = [(n, []) for n in listed.read_text(encoding='utf-8').split('\n') if n]
    if not again and (used := [n for n, _ in want if (tools.DATA/'play'/f'motion-{name}-{n}').exists()]): sys.exit(f'{name} has pictures of {", ".join(used)} already. Take another name, or evaluate them with --again')
    if screen and not tools.ffmpeg(): sys.exit('--screen needs ffmpeg: put it into the PATH or write `ffmpeg = PATH` into benchmark.ini')
    if not again:
        for n, o in want: print(f'{n}: a bit more than a minute. Please do not touch the PC.', flush=True); play(f'motion-{name}-{n}', list(o), screen)
        listed.write_text('\n'.join(n for n, _ in want), encoding='utf-8')
    seen = {n: {s: look(f, screen) for s, f in (filmed if screen else bursts)(f'motion-{name}-{n}').items()} for n, _ in want}; wide = max(len(n) for n in seen) + 2; first = next(iter(seen))
    said = [f'{"STOP":10}{"VARIANT":{wide}}{"LOST AT STOP":>14}' + ''.join(f'{"AFTER " + str(n):>9}' for n in (1, 2, 4, 8)) + f'{"DETAIL IN MOTION":>18}{"AT REST":>9}{"FLICKER":>9}']
    for stop in seen[first]:
        for n in seen:
            s = seen[n][stop]; l = s['lost']; said.append(f'{stop:10}{n:{wide}}{l[0]:14.2f}' + ''.join(f'{l[i]:9.2f}' for i in (1, 2, 4, 8)) + f'{100 * s["moving"] / (seen[first][stop]["moving"] or 1e-9):16.0f} %{100 * s["detail"] / (seen[first][stop]["detail"] or 1e-9):7.0f} %{s["flicker"]:9.2f}')
        out = results/f'motion-{name}-{stop}.jpg'; sheet(stop, {n: seen[n][stop] for n in seen}, out, screen); said.append(f'{"":10}picture: {tools.short(out)}')
    print('\n'.join(said)); (results/f'motion-{name}.log').write_text('\n'.join(said) + '\n', encoding='utf-8')


if __name__ == '__main__': main()
