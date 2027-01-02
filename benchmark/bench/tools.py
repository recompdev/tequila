"""tools.py: finds everything the benchmark needs, so that its folder works anywhere on any PC.

`benchmark.ini` in the folder benchmark comes first (one `key = value` a line, see README.md), then the usual places, then a question.
Run it directly to see what was found: python tools.py"""
import ctypes, functools, json, os, re, shlex, shutil, subprocess, sys, time
from datetime import datetime
from pathlib import Path
if sys.maxsize < 1 << 32: sys.exit('This Python has 32 bits. The benchmark looks into Windows of 64 bits: install the 64-bit Python from https://python.org')
for stream in (sys.stdout, sys.stderr):  # a sign the code page lacks is no reason to fail (`python run.py > file`)
    if hasattr(stream, 'reconfigure'): stream.reconfigure(errors='replace')
BENCH = Path(__file__).resolve().parent; ROOT = BENCH.parent; INI = ROOT/'benchmark.ini'; TITLE = '7952987A'
LOCAL = Path(os.environ.get('LOCALAPPDATA', '.')); FILES = Path(os.environ.get('ProgramFiles', 'C:/Program Files')); FILES86 = Path(os.environ.get('ProgramFiles(x86)', 'C:/Program Files (x86)'))
PARTS = ('dlss', 'dlss-int8', 'fsr', 'xess', 'streamline', 'mfg', 'shader-replace')  # of a Tequila folder


def written(path):
    """A text from any editor of Windows: UTF-8, UTF-16 (PowerShell 5 writes that) or the code page of the PC."""
    b = path.read_bytes()
    if b[:2] in (b'\xff\xfe', b'\xfe\xff'): return b.decode('utf-16')
    try: return b.decode('utf-8-sig')
    except UnicodeDecodeError: return b.decode('mbcs', 'replace')


def value(v):
    """Without the comment after it. A `#` may be part of a path: between quotes, without a space before it, or if that path is there."""
    v = v.strip()
    if m := re.match(r'"([^"]*)"', v): return m[1].strip()
    return v if '#' in v and (ROOT/v).exists() else re.split(r'(?:^|\s)#', v)[0].strip()


def config():
    if not INI.exists(): return {}
    lines = (l.partition('=') for l in written(INI).splitlines() if not l.lstrip().startswith('#'))
    return {k.strip().lower(): value(v) for k, _, v in lines if k.strip() and value(v)}


def name(n, what='The name'):
    """A name that becomes part of file names. What Windows or the scripts would trip over is refused before anything starts."""
    if not n or len(n) > 80 or n != n.strip() or n[0] in '.-' or n[-1] == '.' or re.search(r'[<>:"/\\|?*\x00-\x1f]', n) or re.fullmatch(r'(con|prn|aux|nul|com\d|lpt\d)(\..*)?', n, re.I):
        sys.exit(f'{what} `{n}` cannot be used: at most 80 characters, none of < > : " / \\ | ? *, no dot or dash in front, no dot at the end, and none of the names Windows keeps for itself (con, nul, ...)')
    return n


LONG = 60  # characters of a variant's name


def words(text):
    """The options in a text, as a shell would part them, but a backslash stays one: these are paths of Windows."""
    s = shlex.shlex(text, posix=True); s.whitespace_split = True; s.escape = s.commenters = ''
    try: return list(s)
    except ValueError: sys.exit(f'`{text}`: a quotation mark is missing')


def variants(given):
    """[(name, options)] of "NAME: OPTIONS" ..., every name once."""
    out = [(name(n.strip(), 'The variant'), words(o)) for n, _, o in (v.partition(':') for v in given)]; names = [n.lower() for n, _ in out]
    if long := next((n for n, _ in out if len(n) > LONG), None): sys.exit(f'The variant `{long}`: at most {LONG} characters, the names of its runs are longer by a date and a number')
    if twice := sorted({n for n in names if names.count(n) > 1}): sys.exit(f'Two variants are called {", ".join(twice)}: their results could not be told apart')
    return out


def keep(key, value):
    """Write one line of benchmark.ini, the others stay as they are."""
    lines = written(INI).splitlines() if INI.exists() else ['# Settings of the benchmark on this PC. All of them are optional, see README.md']
    lines = [l for l in lines if not re.match(rf'\s*{key}\s*=', l)] + [f'{key} = "{value}"' if '#' in str(value) else f'{key} = {value}']
    INI.write_text('\n'.join(lines) + '\n', encoding='utf-8')


def given(key):
    """The path in benchmark.ini, relative ones from the folder benchmark. One that does not exist is an error, not a reason to take another."""
    if v := config().get(key):
        p = ROOT/v
        return p if p.exists() else sys.exit(f'benchmark.ini: {key} = {v} does not exist')


def data():
    """Where builds, runs, shaders and the copy of the save go. Tequila refuses to keep data of the game inside its source, so: a folder beside the clone."""
    if v := config().get('data'):
        p = (ROOT/v).resolve(); inside = next((q for q in (p, *p.parents) if (q/'.larp-root').is_file()), None)
        return p if not inside else sys.exit(f'benchmark.ini: data = {v} is inside the source of Tequila ({inside}), where Tequila refuses to keep anything. Choose a folder outside of it')
    clones = [p for p in BENCH.parents if (p/'.larp-root').is_file()]  # (a worktree may lie inside another clone: outside of both, then)
    return clones[-1].parent/f'{clones[0].name}-benchmark' if clones else ROOT


def ask(key, question, good):
    while sys.stdin and sys.stdin.isatty():
        v = input(question + ' (empty: stop) ').strip().strip('"')
        if not v: break
        if good(Path(v)): keep(key, v); return Path(v)
        print('Not found there.')
    sys.exit(f'Missing: {key}. Write a line `{key} = PATH` into {INI}')


def game():
    """The program of the game."""
    if p := given('game'): return p/'game_scarlett_master.exe' if p.is_dir() else p
    try: p = Path(json.loads((LOCAL/'AmericasLauncher'/'config.json').read_text(encoding='utf-8-sig')).get('GameExe') or '?')
    except (OSError, ValueError): p = Path('?')
    return p if p.is_file() else ask('game', 'Path of game_scarlett_master.exe:', lambda p: p.is_file() and p.suffix.lower() == '.exe')


def tequila():
    """An ordinary Tequila folder: it lends the upscalers and the files a build needs. Only read."""
    good = lambda p: (p/'streamline').is_dir() and (p/'dlss').is_dir()
    if p := given('tequila'): return p if good(p) else sys.exit(f'benchmark.ini: tequila = {p} is no Tequila folder (dlss and streamline are missing)')
    for p in (DATA/'runtime', LOCAL/'tequila-n'):
        if good(p): return p
    return ask('tequila', 'Folder of an ordinary Tequila (with tequila.exe, dlss, streamline):', good)


def turn(name, wait):
    """Windows' word that no other script is at the place of this name, waited for up to so many milliseconds; None if one is. It ends with the script, however that ends."""
    k = ctypes.WinDLL('kernel32'); k.CreateMutexW.restype = ctypes.c_void_p; k.CreateMutexW.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_wchar_p]; k.WaitForSingleObject.argtypes = [ctypes.c_void_p, ctypes.c_uint32]; k.ReleaseMutex.argtypes = k.CloseHandle.argtypes = [ctypes.c_void_p]
    place = k.CreateMutexW(None, False, name)
    if place and k.WaitForSingleObject(place, wait) not in (0, 0x80): k.CloseHandle(place); return None  # (0x80: whoever had it is gone)
    return lambda: place and (k.ReleaseMutex(place), k.CloseHandle(place))


def save():
    """A copy of the player's save, made once, so that playing on does not change the benchmark. None: there is none."""
    done = turn(ALONE + '-save', 600_000)  # two scripts at once would copy into each other's
    try: return copied()
    finally: done and done()


def copied():
    mine = DATA/'save'/TITLE; there = lambda p: p.is_dir() and any(p.rglob('SARC*'))
    if not there(mine/'saves'):
        for p in (tequila(), LOCAL/'tequila-n'):
            if not there(p/'data'/TITLE/'saves'): continue
            # under another name until it is whole: a copy that was broken off would be taken for the save ever after
            part = mine/'saves-part'; shutil.rmtree(part, ignore_errors=True); shutil.copytree(p/'data'/TITLE/'saves', part)
            shutil.rmtree(mine/'saves', ignore_errors=True); part.rename(mine/'saves'); print(f'Copied the save of {p} (the original stays untouched)'); break
    return mine if there(mine/'saves') else None


def builds():
    """The builds that are there, newest first."""
    return sorted((p.parent.name for p in DATA.glob('build-*/tequila.exe')), key=lambda n: -(DATA/n/'tequila.exe').stat().st_mtime)


def folder(b):
    """A build by its name, or by its path as the Tab key writes it: .\\build-x\\"""
    p = Path(b.rstrip('\\/')); return p.name if p.name and (p.parent == Path('.') or p.parent.resolve() == DATA) else b


def pillow():
    try: import PIL
    except ImportError: sys.exit(f'Pillow is missing in this Python. Install it with\n  "{sys.executable}" -m pip install pillow')


def build():
    """The build that is measured unless another one is asked for."""
    if b := config().get('build'): return b
    return next(iter(builds()), None) or sys.exit('There is no build yet. README.md, "Build", says how to make one.')


def program(key, *places):
    """An extra program: benchmark.ini, the PATH, the usual places. None: the benchmark goes without it."""
    p = given(key) or shutil.which(key) or next((p for p in places if p.is_file()), None)
    return str(p) if p else None


def nvidia_smi(): return program('nvidia-smi', Path(os.environ.get('SystemRoot', 'C:/Windows'))/'System32'/'nvidia-smi.exe')
def number(text):
    """None for what a card does not say: `[N/A]`, `[Not Supported]`."""
    try: return float(text)
    except ValueError: return None


@functools.lru_cache
def cards():
    """The cards nvidia-smi knows: index -> (name, highest clock in MHz, memory in MiB). Empty without nvidia-smi, or when it fails."""
    try: t = subprocess.run([nvidia_smi(), '--query-gpu=index,name,clocks.max.gr,memory.total', '--format=csv,noheader,nounits'], capture_output=True, text=True, errors='replace', timeout=30).stdout if nvidia_smi() else ''
    except (OSError, subprocess.TimeoutExpired): t = ''
    rows = [[x.strip() for x in l.split(',')] for l in t.splitlines()]
    return {int(w[0]): (w[1], number(w[2]), number(w[3])) for w in rows if len(w) == 4 and w[0].isdigit()}


# What gpu.csv has a column for; of two names the first that the driver knows. NVIDIA renames some over the years, and one unknown name would cost all values.
COLUMNS = (('timestamp',), ('memory.used',), ('utilization.gpu',), ('clocks.gr',), ('clocks.mem',), ('temperature.gpu',), ('power.draw',), ('clocks_event_reasons.active', 'clocks_throttle_reasons.active'), ('pcie.link.gen.current',), ('index',))


def asked(smi, fields):
    """What nvidia-smi says to these fields now, a list of values for each card; None if it does not know one of them, or gives no answer."""
    try: r = subprocess.run([smi, f'--query-gpu={",".join(fields)}', '--format=csv,noheader,nounits'], capture_output=True, text=True, errors='replace', timeout=30)
    except (OSError, subprocess.TimeoutExpired): return None
    return [[x.strip() for x in l.split(',')] for l in r.stdout.splitlines() if l.strip()] if not r.returncode else None


def columns(smi):
    """The fields for gpu.csv. In place of one the driver has no name for stands the time, which is no number and so counts as not known."""
    for n in (0, -1):
        if asked(smi, got := [names[n] for names in COLUMNS]) is not None: return got
    return [next((n for n in names if asked(smi, [n]) is not None), 'timestamp') for names in COLUMNS]


def at_rest(smi):
    """{card: (percent busy, MHz)} while no game runs, the least of three looks: what other programs take from the card, a video, a wallpaper that moves, a recording."""
    out = {}
    for i in range(3):
        if i: time.sleep(.4)
        for w in asked(smi, ['index', 'utilization.gpu', 'clocks.gr']) or []:
            if len(w) == 3 and number(w[1]) is not None and number(w[2]) is not None: out[w[0]] = min(out.get(w[0], (101, 0)), (number(w[1]), number(w[2])))
    return out


def running():
    """The programs that are in the way of a measurement, by name."""
    t = subprocess.run(['tasklist', '/fo', 'csv', '/nh'], capture_output=True, text=True, errors='replace').stdout
    return sorted({n for n in (l.split('","')[0].strip('"') for l in t.splitlines()) if 'tequila' in n.lower() or 'game_scarlett' in n.lower()})


# What holds frames back is off in every benchmark: V-Sync, frame limits, generated frames (they take time from the real ones) and Reflex, with which
# Tequila itself lets every frame begin later (7 to 9 ms each on an RTX 4070 Ti). 240 is the highest frame_rate Tequila knows, there is no `off`.
FREE_INI = {'frame_rate': '240', 'frame_generation': 'off', 'reflex': 'off', 'frame_warp': 'off'}
FREE_SET = {'LARP_VSYNC': '0', 'LARP_NO_TEARING': '0', 'LARP_TEARING': '1', 'LARP_FRAME_CAP': 'off', 'LARP_PACE': '0', 'LARP_PAUSE_IDLE_SECS': '0', 'LARP_SMOOTH_FRAME_PACING': '0', 'LARP_SL_REFLEX_LIMIT': '0'}


# Tools that make more generated frames than NVIDIA offers for a card. None is loaded unless --mfg-unlocker asks for it, beside --frame-generation.
MAKERS = ('LARP_MFG_UNLOCKER', 'LARP_XEMFG', 'LARP_OPTISCALER_XEFG', 'LARP_DLSS_INT8_FG')
UNLOCKED = re.compile(r'MFG Unlocker: (?:loaded|here already)|DLSS INT8: here already')  # in the game's log: loaded for us, or there by the player's own hand


def holding(options):
    """The first of the options [(--ini or --set, KEY=VALUE)] that holds the frames back, and why; None if none does."""
    want = {('--ini', k): v for k, v in FREE_INI.items()} | {('--set', f'LARP_{k.upper()}'): v for k, v in FREE_INI.items()} | {('--set', k): v for k, v in FREE_SET.items()} | {('--set', 'LARP_UNFOCUSED_FPS'): ''}
    for what, kv in options:
        k, _, v = kv.partition('='); k = k.strip().lower() if what == '--ini' else k.strip().upper(); v = v.strip().lower(); need = want.get((what, k))
        if what == '--set' and k in MAKERS and v not in ('', '0', 'off', 'no', 'false', 'auto'): return f'{what} {kv}: this is for generated frames, and the benchmark measures without them. To measure them: --frame-generation 2x, 3x or 4x, with --mfg-unlocker if the card needs it'
        if need is not None and v != need and (number(v) is None or number(v) != number(need)):
            return f'{what} {kv}: this holds the frames back or adds generated ones, and the benchmark measures what a version can do without that. Leave it out ({k} is {need or "not set"} in every run). Frame generation has its own test: --frame-generation 2x'


# The launcher's "Console profile": the console the game runs as, and the settings the launcher writes for it. They are read from its source, so that
# both always say the same. What holds frames back or adds some is left out, and `desired_fps`, which goes with the limit.
PROFILES = {'series-s': 'Series S', 'series-x': 'Series X', 'ps5-pro': 'PS5 Pro', 'ps5-pro-rt': 'PS5 Pro RT'}
LEFT_OUT = (*FREE_INI, 'frame_generator', 'desired_fps')


def profile_in(a):
    """Takes `--profile NAME` out of a command line; series-s without it."""
    for i, x in enumerate(a):
        if x.startswith('--profile='): a[i:i + 1] = x.split('=', 1); break
    if '--profile' not in a: return 'series-s'
    i = a.index('--profile'); which = (a[i + 1:i + 2] or [''])[0].strip().lower(); del a[i:i + 2]
    if which not in PROFILES: sys.exit(f'--profile needs one of {", ".join(PROFILES)}')
    if any(x.split('=')[0] == '--profile' for x in a): sys.exit('--profile is there twice. Once is enough')
    return which


def profile(which):
    """(the console the game runs as, {setting: value} of the launcher for this card, {what of it a benchmark leaves out})."""
    if which == 'series-s': return 'series-s', {}, {}  # the game's own settings, and what run.standard says: DLSS or FSR, balanced
    file = ROOT.parent/'launcher'/'src-tauri'/'src'/'settings.rs'
    try: text = file.read_text(encoding='utf-8')
    except OSError: sys.exit(f'--profile {which}: the settings of a profile are in the source of the launcher, and {file} is not there. Use the benchmark folder inside a clone of Tequila')
    def table(name):
        m = re.search(rf'(?ms)^const {name}: &\[\(&str, &str\)\] = &\[(.*?)^\];', text); rows = re.findall(r'(?m)^\s*\("(\w+)", "([^"]+)"\),', m[1]) if m else []
        return dict(rows) if rows else sys.exit(f'--profile {which}: {name} was not found in {file}. The launcher has changed, and the benchmark has to follow')
    if which == 'series-x': return 'series-x', {'upscaler_mode': 'quality'} | table('SERIES_X_TEXTURES'), {}
    all_ = table('PS5_PRO_PRESET') | (table('PS5_PRO_RT') if which == 'ps5-pro-rt' else {}); maker, rtx, mib = card()
    # as `ps5_pro_values_for` of the launcher fits it to the card
    if mib < 14 << 10: all_['texture_streaming_quality'] = 'medium'
    if not rtx: all_['upscaler'] = 'xess' if maker == 'intel' else 'fsr'
    if not rtx or mib < 10 << 10: all_['ray_reconstruction'] = all_['beer_rr'] = 'off'
    return 'series-x', {k: v for k, v in all_.items() if k not in LEFT_OUT}, {k: v for k, v in all_.items() if k in LEFT_OUT}


@functools.lru_cache
def card():
    """(maker, whether it is an RTX, memory in MiB) of the largest card: from nvidia-smi, else as its driver wrote it into the registry."""
    if known := cards(): name, _, mib = max(known.values(), key=lambda c: c[2] or 0); return 'nvidia', any('RTX' in c[0] for c in known.values()), mib or 0
    import winreg
    found = [(0, '')]
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r'SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}') as all_:
        for i in range(winreg.QueryInfoKey(all_)[0]):
            try:
                with winreg.OpenKey(all_, winreg.EnumKey(all_, i)) as one: found.append((winreg.QueryValueEx(one, 'HardwareInformation.qwMemorySize')[0] >> 20, winreg.QueryValueEx(one, 'MatchingDeviceId')[0].lower()))
            except (OSError, TypeError): pass
    mib, which = max(found); return 'intel' if 'ven_8086' in which else 'amd' if 'ven_1002' in which else '', False, mib


def driver_number(card, windows):
    """A driver as its maker calls it: NVIDIA's 621.47 is 32.0.16.2147 for Windows, and so in the game's log. The launcher has the same rule (sessions.rs). Other makers' numbers stay."""
    part = windows.split('.')
    if 'nvidia' not in card.lower() or len(part) != 4 or not all(p.isdigit() for p in part): return windows
    last = (part[2] + part[3].zfill(4))[-5:]
    return f'{last[:3]}.{last[3:]}' if len(last) == 5 else windows


def upscaler(text):
    """What drew the pictures, by the log of a run: name, mode, preset, the size the game drew and the size it was made into, the screen, and all of it as
    one line, `DLSS Balanced (E) 1488x832 > 2560x1440`. Two runs with the same mode differ in the work if their output does."""
    asked = re.search(r'(?m)^settings .*?options set: (.*)$', text); asked = dict(kv.split('=', 1) for kv in asked[1].split(', ') if '=' in kv) if asked else {}
    screen = re.search(r'window: (\d+x\d+) at \S+ for pictures of', text); got = dict(name=asked.get('upscaler', '?'), mode=asked.get('upscaler_mode', ''), preset=None, render=None, output=asked.get('resolution'), screen=screen and screen[1], rays=False)
    made = re.findall(r'(?m)\b(DLSS|Ray Reconstruction|FSR|XeSS): made for (?:at most )?\[(\d+), (\d+)\] to \[(\d+), (\d+)\](?:, mode \d+, model ([^,]+),)?(?:, marks \w+: )?(.*)$', text)
    rays = re.findall(r'active_preset=\w+ active_rr=(\w+)', text); rays = rays[-1] == 'true' if rays else bool(made) and made[-1][0] == 'Ray Reconstruction'
    if got['name'] == 'off' or not made:
        return got | dict(line=f'off, output {got["output"] or "?"}' if got['name'] == 'off' else f'{got["name"]} {got["mode"]}, output {got["output"] or "?"} (the log does not say what the game drew)')
    name, w, h, to_w, to_h, model, rest = next((m for m in reversed(made) if (m[0] == 'Ray Reconstruction') == rays), made[-1]); version = re.search(r'XeSS: ready \(([^,)]+)', text)
    got |= dict(name='DLSS' if name == 'Ray Reconstruction' else name, preset=model or (rest.strip() if name == 'FSR' else version and version[1] if name == 'XeSS' else None) or None, render=f'{w}x{h}', output=f'{to_w}x{to_h}', rays=name == 'Ray Reconstruction')
    mode = ('DLAA' if got['name'] == 'DLSS' else 'Native AA') if got['mode'] == 'native' else got['mode'].title() or f'{100 * int(w) / int(to_w):.0f} %'
    preset = f' ({got["preset"]})' if got['preset'] else ''
    return got | dict(line=f'{got["name"]} {mode}{" with Ray Reconstruction" if got["rays"] else ""}{preset} {got["render"]} > {got["output"]}'.replace('DLSS DLAA', 'DLAA'))


LATE = 10  # milliseconds of waiting for shaders in the measured parts from which a run counts as not warm: less than half a frame does not show


def seconds(stamp):  # the log is in UTC
    return datetime.fromisoformat(stamp.replace('Z', '+00:00')).timestamp()


def waited(text):
    """(milliseconds the game waited for shaders, drawings it left out until theirs was there) in the measured parts of a run: what it does between two parts
    is covered and not measured. The log has only sums, every few seconds, so a wait beside the edge of a part counts as well. None if it does not say."""
    parts = [(seconds(t) - float(long), seconds(t)) for t, long in re.findall(r'(?m)^(\S+Z) .*scene: score (?!all:)[\w.-]+: \d+ frames in ([\d.]+) s', text)]
    before, ms, left, known = (0, 0), 0, 0, False; since = 0
    for t, out, all_ in re.findall(r'(?m)^(\S+Z) .*PC renderer: pipelines: .*?(\d+) draws left out until theirs is there.*?waited (\d+) ms', text):
        now = seconds(t); known = True
        if not parts or any(since < end and now > begin for begin, end in parts): ms += int(all_) - before[0]; left += int(out) - before[1]
        before, since = (int(all_), int(out)), now
    return (ms, left) if known else None


def cold(text):
    """Why a run does not say how fast a build is, as it was the first of its kind; empty for a warm one."""
    if "Converting the game's shaders" in text: return 'the game converted its shaders'
    return f'the game waited {w[0]} ms for shaders in the measured parts' if (w := waited(text)) and w[0] >= LATE else ''


# What the benchmark sets itself, and how else to say it.
KEPT = {'LARP_CONSOLE': 'the console, which --profile says', 'LARP_DATA_DIR': 'the data of the run, never yours', 'LARP_SCENE': 'the scene', 'LARP_SCENE_END': 'the end of the scene', 'LARP_SCENE_SHOTS': 'the pictures', 'LARP_LOG_FILE': 'the log that is watched',
        'LARP_INPUT_SCRIPT': 'the input', 'LARP_NO_PADS': 'the input', 'LARP_ENGINE': 'the scenes are of the Native engine', 'LARP_SKIP_START': 'the way into the world', 'LARP_PERF_OVERLAY': 'the display, which --overlay says', 'LARP_RESOLUTION': 'the size, which --resolution says'}


def checked(options):
    """The options [(--ini or --set, KEY=VALUE)] as the game and Windows see them. What is wrong with one is said before a folder is made or anything is started."""
    out = []
    for what, kv in options:
        k, eq, v = kv.partition('='); k = k.strip(); v = v.strip()
        if re.search(r'[\x00-\x1f]', kv): sys.exit(f'{what} {kv!r}: a line break or another control character is in it')
        if not eq or not re.fullmatch(r'\w+', k): sys.exit(f'{what} {kv}: want NAME=VALUE')
        k = k.lower() if what == '--ini' else k.upper()
        if what == '--ini' and not v: sys.exit(f'{what} {kv}: the value is missing')
        if what == '--ini' and k == 'resolution': sys.exit(f'{what} {kv}: every run has the size of --resolution, 2560x1440 without it. Say it there')
        if what == '--set' and k in KEPT: sys.exit(f'--set {kv}: the benchmark needs {k} itself ({KEPT[k]})')
        if k == 'LARP_LOG' and not re.search(r'(^|,)\s*(info|debug|trace)\s*(,|$)', v.lower()): sys.exit(f'--set {kv}: the benchmark reads its results from the log and needs its lines of the level info: LARP_LOG={v + "," if v and "=" in v else ""}info')
        out.append((what, f'{k}={v}'))
    return out


def free(options):
    if why := holding(checked(options)): sys.exit(why)


def generation(a):
    """Takes `--frame-generation 2x` out of a command line and gives the options of the game it stands for; [] without it. `--mfg-unlocker` stays for play.py,
    and is refused without the other: it has nothing to do then, and a test of a version should not have it in the game."""
    for i, x in enumerate(a):
        if x.startswith('--frame-generation='): a[i:i + 1] = x.split('=', 1); break
    if '--frame-generation' not in a:
        if '--mfg-unlocker' in a: sys.exit('--mfg-unlocker is for generated frames: give --frame-generation 2x, 3x or 4x as well')
        return []
    i = a.index('--frame-generation'); much = (a[i + 1:i + 2] or [''])[0].lower(); del a[i:i + 2]
    if much not in ('2x', '3x', '4x'): sys.exit('--frame-generation needs 2x, 3x or 4x')
    if any(x.split('=')[0] == '--frame-generation' for x in a) or any(kv.split('=')[0].strip().lower().removeprefix('larp_') == 'frame_generation' for _, kv in given_to(a)): sys.exit(f'--frame-generation {much}: frame generation is said a second time. Once is enough')
    if '--mfg-unlocker' in a and not unlocker().is_file(): sys.exit(f'--mfg-unlocker: {unlocker()} is missing. It comes with the ordinary Tequila')
    rtx = any('RTX' in card and not re.search(r'RTX (?:20|30)\d\d(?! .*Ada)|RTX A\d|Quadro|TITAN', card) for card, *_ in cards().values())  # DLSS generates from the RTX 40 on
    new = rtx
    if '--mfg-unlocker' in a and not rtx:  # an RTX 20 or 30 has DLSS's generated frames only with the library
        if not any(re.search(r'RTX (?:20|30)\d\d', card) for card, *_ in cards().values()): sys.exit('--mfg-unlocker is for a GeForce RTX')
        rtx = True
    if much != '2x' and not new: sys.exit(f'--frame-generation {much}: this card makes 2x at most')
    return ['--ini', f'frame_generation={much}', '--ini', f'frame_generator={"dlss" if rtx else "fsr"}', '--ini', f'reflex={"on" if rtx else "off"}']  # (DLSS generates none without Reflex)


def unlocker(): return tequila()/'mfg'/'MFGUnlocker.dll'


def menu_closed(folder):
    """The MFG Unlocker opens its menu over the game at the first start in a folder, and every build is a new one. Its settings say that this was already, as the
    launcher does it (`MFG_UI_WANTED` in process.rs). Written anew for each run, so that nothing somebody chose in that menu is in the next one."""
    own = folder/'MFG-Unlocker'/'RTX40MFG-UI.ini'  # its own folder since 1.8; until there is one it takes in what lies beside the program
    (own if own.is_file() else folder/own.name).write_text('[Overlay]\nFirstLaunchMenuShown=1\n\n[SceneFeed]\nEnabled=0\n', encoding='utf-8')


def unlocker_logs(folder): return {f: f.stat().st_mtime_ns for d in (folder, folder/'MFG-Unlocker') for f in d.glob('RTXMFG-*.log') if 'previous' not in f.name}


def menu_opened(log):
    """How often the menu was opened, by the unlocker's own log; None if that does not say."""
    return max(map(int, re.findall(r'menu\([^)]*\bopens=(\d+)', log.read_text(encoding='utf-8', errors='replace'))), default=None) if log.is_file() else None


def given_to(a):
    """The --ini and --set of a command line, as free() wants them."""
    return [(o, v) for o, v in zip(a, a[1:]) if o in ('--ini', '--set')] + [tuple(x.split('=', 1)) for x in a if x.startswith(('--ini=', '--set='))]


def driver_limits():
    """(frame limit, V-Sync) of NVIDIA's control panel for the game, only read: 0 and False if nothing is set, or there is no such driver."""
    P, U = ctypes.c_void_p, ctypes.c_uint32
    class Setting(ctypes.Structure): _fields_ = [('version', U), ('name', ctypes.c_uint16 * 2048), ('id', U), ('kind', U), ('place', U), ('of', U * 2), ('predefined', U * 1025), ('value', U * 1025)]
    class Program(ctypes.Structure): _fields_ = [('version', U), ('predefined', U), ('names', ctypes.c_uint16 * 6144)]
    new = lambda kind: kind(version=ctypes.sizeof(kind) | 1 << 16)
    try: ask = ctypes.CDLL('nvapi64.dll').nvapi_QueryInterface
    except (OSError, AttributeError): return 0, False
    ask.restype = P; ask.argtypes = [U]
    def call(number, *args):  # (the numbers of the functions are those of render/driver_profile.rs; 0x617bff9f: NvAPI_DRS_GetCurrentGlobalProfile)
        at = ask(number); return ctypes.CFUNCTYPE(ctypes.c_int, *(U if isinstance(x, int) else P for x in args))(at)(*args) if at else -1
    session, everyone, own = P(), P(), P(); ref = ctypes.byref
    if call(0x0150e828) or call(0x0694d52e, ref(session)): return 0, False
    try:
        if call(0x375dbd6b, session): return 0, False
        profiles = [own] if not call(0xeee566b2, session, ctypes.create_unicode_buffer('tequila.exe', 2048), ref(own), ref(new(Program))) else []
        if not call(0x617bff9f, session, ref(everyone)): profiles.append(everyone)
        def read(setting):  # what is set for the game itself comes before what is set for all programs
            for p in profiles:
                s = new(Setting)
                if not call(0x73bf8338, session, p, setting, ref(s)) and (s.place == 0 or p is everyone): return s.value[0]
        return read(0x10835002) or 0, read(0x00a879cf) not in (None, 0x60925292, 0x08416747)  # Frame Rate Limiter; Vertical Sync: as the program says, off
    finally: call(0xdad9cff8, session)


def limiter_off():
    """Whether the limits of RivaTuner are switched off as a whole, as its hotkey does it: the profiles still have them then. It only asks."""
    dll = FILES86/'RivaTuner Statistics Server'/'RTSSHooks64.dll'
    if not dll.is_file(): return False
    try: ask = ctypes.WinDLL(str(dll)).GetFlags
    except (OSError, AttributeError): return False
    ask.restype = ctypes.c_uint32; return bool(ask() & 4)  # RTSSHOOKSFLAG_LIMITER_DISABLED in its SDK


def rivatuner_limit():
    """The frame limit RivaTuner holds the game to now, 0 if none."""
    t = subprocess.run(['tasklist', '/fo', 'csv', '/nh'], capture_output=True, text=True, errors='replace').stdout.lower()
    if '"rtss.exe"' not in t: return 0
    if limiter_off(): return 0
    for p in ('tequila.exe.cfg', 'Global'):
        at = FILES86/'RivaTuner Statistics Server'/'Profiles'/p
        said = dict(re.findall(r'(?mi)^(Limit|LimitDenominator)\s*=\s*(\d+)', at.read_text(errors='replace'))) if at.is_file() else {}
        if 'Limit' in said: return int(said['Limit']) / max(1, int(said.get('LimitDenominator', 1)))
    return 0


def own():
    """({option of the launcher: value}, {setting: value}) of the player's own Tequila: the launcher's folder, else the ordinary one. Only read."""
    def words(path):
        try: return written(path)
        except OSError: return ''
    for home in (Path(os.environ.get('APPDATA') or '.')/'app.tequila.launcher', given('tequila')):
        if not home: continue
        try: config = json.loads(words(home/'launcher-config.json') or '{}')
        except ValueError: config = {}
        config = config if isinstance(config, dict) else {}; part = lambda k: v if isinstance(v := config.get(k), dict) else {}
        at = part('paths').get('dataDir'); ini = (Path(at) if isinstance(at, str) and at else home/'data')/TITLE/'settings.ini'; said = words(ini)
        if not config and not said: continue
        set_ = {k.lower(): v.strip() for k, v in re.findall(r'(?m)^[ \t]*(\w+)[ \t]*=[ \t]*([^;#\r\n]*)', said)}
        return part('launch'), set_
    return {}, {}


def own_limits():
    """[(file, what holds the frames back in it)] of the player's own Tequila. Never used here, only shown: whoever wonders why their game is slower than
    the benchmark finds the reason."""
    launch, set_ = own()
    flags = [f'{k}={set_[k]}' for k in FREE_INI if k in set_ and holding([('--ini', f'{k}={set_[k]}')])]
    more = [f'{k}={json.dumps(launch[k])}' for k, bad in (('vsync', True), ('allowTearing', False)) if launch.get(k) is bad]
    if launch.get('frameCap') not in (None, '', 'off'): more.append(f'frameCap={launch["frameCap"]}')
    more += [f'{k}=true' for k in ('useMfgUnlocker', 'xemfgStandalone', 'optiscalerXefg') if launch.get(k) is True]
    more += [l.strip() for l in str(launch.get('debugVars') or '').splitlines() if '=' in l and holding([('--set', l.strip())])]
    return [(n, f) for n, f in (('settings.ini', flags), ('launcher-config.json', more)) if f]


def own_profile():
    """The profile the player's own game is nearest to, in words, and its name; None if there is none to read. The launcher keeps no name of a profile,
    only the console and the settings: four fifths of those of a PS5 Pro profile are one that was changed a little."""
    launch, set_ = own(); console = launch.get('console')
    if console not in ('series-s', 'series-x'): return None
    at = launch.get('resolution'); size = (f' at {at}' if isinstance(at, str) and 'x' in at else '') + (f', {set_["upscaler"]} {set_.get("upscaler_mode", "")}'.rstrip() if set_.get('upscaler') else '')
    if console == 'series-x':
        near = [(0, 0, 0, '')]
        for which in ('ps5-pro', 'ps5-pro-rt'):
            try: want = profile(which)[1]
            except SystemExit: break  # (without the launcher's source there is nothing to compare with, and no reason to stop)
            same = sum(set_.get(k) == v for k, v in want.items()); near.append((same / len(want), same, len(want), which))
        part, same, all_, which = max(near)
        if part >= .8: return f'Series X with {same} of the {all_} settings of {PROFILES[which]}{size}', which
    return PROFILES[console] + size, console


def saving():
    """Whether Windows holds the processor back by its plan "Power saver", or by the power mode "Best power efficiency", which only the plan "Balanced" has."""
    import winreg
    def read(key, n):
        try: return str(winreg.QueryValueEx(key, n)[0]).lower()
        except OSError: return ''
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r'SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes') as key: plan, mode = read(key, 'ActivePowerScheme'), read(key, 'ActiveOverlayAcPowerScheme')
    except OSError: return False
    return plan == 'a1841308-3541-4fab-bc81-f71556f20b4a' or plan == '381b4222-f694-41f0-9685-ff5bb260df2e' and mode == '961cc777-2547-4f9d-8174-7d86181b8a7a'


def power():
    """What keeps a PC from running at full speed by its power supply: a laptop without its charger, the energy saver of Windows."""
    class Status(ctypes.Structure): _fields_ = [(k, ctypes.c_ubyte) for k in ('plugged', 'battery', 'percent', 'saver')] + [(k, ctypes.c_uint32) for k in ('left', 'full')]
    s = Status()
    if not ctypes.windll.kernel32.GetSystemPowerStatus(ctypes.byref(s)): s.plugged = 1  # (it does not say: only the plan counts then)
    return ['Windows is set to save power (Settings, System, Power). Choose the plan "Balanced" and the power mode "Balanced" or "Best performance"'] * saving() + ['The PC runs on its battery, which slows the card and the processor. Plug the charger in'] * (s.plugged == 0) + ['The energy saver of Windows is on. Turn it off'] * (s.saver == 1)


ALONE = 'Local\\tequila-benchmark'


def alone():
    """Whether no other benchmark plays at this moment. The place is this script's until it ends."""
    return turn(ALONE, 0) is not None


def outside():
    """Stops if something outside Tequila would hold the frames back. Nothing of it is changed here: it belongs to the player."""
    fps, sync = driver_limits(); why = power()
    if fps: why.append(f'NVIDIA Control Panel, Manage 3D settings: "Max Frame Rate" is {fps} fps. Set it to Off')
    if sync: why.append('NVIDIA Control Panel, Manage 3D settings: "Vertical sync" is forced on. Set it to "Use the 3D application setting"')
    if limit := rivatuner_limit(): why.append(f'RivaTuner Statistics Server limits the frame rate to {limit:g}. Close it, or set "Framerate limit" to 0')
    if why: sys.exit('Something outside Tequila holds the frame rate back:\n  ' + '\n  '.join(why) + '\nNot started.')


def game_window(found):
    """Which of the game's windows [(area, class, window)] shows the game. On a screen of another shape than the picture a black
    window lies behind the game's, over the whole screen; brought to the front it covers the game, and frame generation ends."""
    return max(((area, h) for area, kind, h in found if kind != 'tequila-bars'), default=(0, None))[1]


JOB = None
def together():
    """Whatever this process starts from now on ends with it, however it ends: an error, Ctrl+C, a window that is closed. False: Windows did not want to."""
    global JOB
    from ctypes import wintypes as w
    class Limits(ctypes.Structure):
        _fields_ = [('a', ctypes.c_int64 * 2), ('flags', w.DWORD), ('b', ctypes.c_size_t * 2), ('c', w.DWORD), ('d', ctypes.c_size_t), ('e', w.DWORD * 2), ('io', ctypes.c_uint64 * 6), ('f', ctypes.c_size_t * 4)]
    k = ctypes.WinDLL('kernel32'); k.CreateJobObjectW.restype = k.GetCurrentProcess.restype = w.HANDLE
    k.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]; k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
    JOB = k.CreateJobObjectW(None, None); l = Limits(); l.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE; this process alone holds the job
    return bool(JOB and k.SetInformationJobObject(JOB, 9, ctypes.byref(l), ctypes.sizeof(l)) and k.AssignProcessToJobObject(JOB, k.GetCurrentProcess()))


def ffmpeg(): return program('ffmpeg')
def presentmon():
    # the one of RivaTuner has the version in its name
    return program('presentmon', *sorted((FILES86/'RivaTuner Statistics Server'/'Plugins'/'Client'/'PresentMonDataProvider').glob('PresentMon-*-x64*.exe'), key=lambda p: ('DLSS' in p.name, p.name), reverse=True))


def bash():
    """Git's own bash, not the one of WSL that may be in the PATH."""
    git = shutil.which('git'); near = [d/'bin'/'bash.exe' for d in Path(git).resolve().parents] if git else []
    return str(given('bash') or next((p for p in (*near, FILES/'Git'/'bin'/'bash.exe') if p.is_file()), None) or sys.exit('Git for Windows is missing (https://git-scm.com)'))


def source():
    """The source of Tequila, a git clone: the one this folder is in. Only versions.py needs it."""
    p = given('source') or ROOT.parent
    return p if (p/'.git').exists() else sys.exit(f'{p} is no git clone. Get one with\n  git clone https://github.com/recompdev/tequila\nand use the benchmark folder in it, or write `source = PATH` into {INI}')


def short(path):
    """A path as seen from the folder that holds the source, for messages: tequila\\benchmark\\run\\..."""
    try: return str(Path(path).resolve().relative_to(ROOT.parent.parent))
    except ValueError: return str(path)


DATA = data()
if __name__ == '__main__':
    sys.stdin = None  # only look, ask nothing
    print(f'{"folder":12} {ROOT}\n{"data":12} {DATA}\n{"settings":12} {INI if INI.exists() else "no benchmark.ini, not needed"}')
    for name, find, need in (('game', game, 'needed'), ('tequila', tequila, 'needed'), ('build', build, 'needed'), ('nvidia-smi', nvidia_smi, 'without it: no clock, temperature and memory of the card'),
                             ('presentmon', presentmon, 'without it: no pm.csv'), ('ffmpeg', ffmpeg, 'only for --record'), ('source', source, 'only for versions.py'), ('bash', bash, 'only for versions.py')):
        try: found = find()
        except SystemExit as why: found = None; need += f'. {str(why).splitlines()[0]}'
        print(f'{name:12} {found or "NOT FOUND (" + need + ")"}')
