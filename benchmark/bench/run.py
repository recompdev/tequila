"""run.py [NAME] [--scene SCENE] [--build BUILD] [--compare RUN ...] [play.py options]
Plays one scene on one build and sums it up. The summary also goes to benchmark/run/NAME.log.

--scene SCENE       short (default), medium, long, or any folder in scenes/
--profile NAME      the console profile of the launcher: series-s (default), series-x, ps5-pro or ps5-pro-rt
--warm-up           play the scene once before, without counting it. By itself run.py does so the first time a build plays a scene
--no-warm-up        never do so: such a run may have hitches later ones do not have
--build BUILD       a build folder beside bench/ (default: `build` in benchmark.ini, else the newest)
--overlay KIND      small (default: one line with fps, frame time and load), full (with graphs) or off
--compare RUN ...   an earlier run (its name) to put beside this one; without it the summary is about this run alone
Everything else goes to play.py, e.g.: run.py perf-1 --scene short --ini upscaler_mode=performance

--frame-generation 2x   a test of generated frames (2x, 3x or 4x) instead. Compare it only with others of its kind
--mfg-unlocker          with it: loads the MFG Unlocker, without which an RTX 40 stays at 2x and an RTX 20 or 30 has FSR's frames. It is in no other test

Nothing holds the frames back: no V-Sync, no frame limit below 240, no Reflex, no generated frames. Options that would are refused."""
import csv, json, os, re, shutil, subprocess, sys, textwrap, time
from datetime import datetime
from pathlib import Path
import compare, tools
here = Path(__file__).resolve().parent; os.chdir(here); RESULTS = tools.ROOT/'run'
MINUTES = {'short': 2, 'medium': 6, 'long': 11}
log = None; said = []; NAME = r'[\w.-]+'  # of a part, as the game allows it
CONSOLE = r'(?m)^console +(Xbox .+)$'  # in the game's log
BESIDE = 5  # percent of the processor other programs may use before it is said; twice that, and the run is no longer compared
FEW, MANY = .05, .2  # part of the vehicles of a scene that are missing: from the first on it is said, from the second on the run is not compared (4 of 41 made no difference that shows)
CAPPED = 1.03  # half of the frames came within this much of the shortest time frame_rate allows: the limit decides, not the PC (measured: 1.01 at the limit, 1.38 and more away from it)


def say(*lines):
    """To the screen and to the result file."""
    text = '\n'.join(lines); print(text, flush=True); said.append(text)
    if log: log.write_text('\n'.join(said) + '\n', encoding='utf-8')


def result(name, **what):
    """What series.py and compare.py have to know of a run, in its folder."""
    (tools.DATA/'play'/name/'result.json').write_text(json.dumps(what, indent=1), encoding='utf-8')


def invalid(name, why, code=1):
    (tools.DATA/'play'/name/'invalid').touch(); result(name, valid=False, compare=False, why=why)
    say('', f'RESULT: NOT VALID. {why}', 'Do not use the numbers of this run. Please run it again.' if code == 1 else 'Do not run again before the driver works properly: restart the PC first.', f'Saved to: {tools.short(log)}'); sys.exit(code)


def option(a, name, many=False):
    for i, x in enumerate(a):
        if x.startswith(name + '='): a[i:i + 1] = [name, x[len(name) + 1:]]; break
    if name not in a: return [] if many else None
    i = a.index(name); j = i + 1
    while many and j < len(a) and not a[j].startswith('-'): j += 1
    if not many: j = i + 2
    got = a[i + 1:j]; del a[i:j]
    if not got or got[0].startswith('-') or not got[0]: sys.exit(f'{name} needs a value')
    return got if many else got[0]


seconds = tools.seconds


def table(path, head):
    """[(time, values)] of gpu.csv (no head, local time) or a csv with a head (unix time)."""
    out = []
    if not path.exists(): return out
    for l in path.read_text(encoding='utf-8', errors='replace').splitlines()[1 if head else 0:]:
        w = [x.strip() for x in l.split(',')]
        try: out.append((float(w[0]), [float(x) if x else None for x in w[1:]]) if head else (datetime.strptime(w[0], '%Y/%m/%d %H:%M:%S.%f').timestamp(), [tools.number(x) for x in w[1:7]] + [int(w[7], 16) if w[7].startswith('0x') else 0, int(w[9]) if len(w) > 9 else 0]))
        except (ValueError, IndexError): pass
    return out


def in_step(rows, beside):
    """nvidia-smi writes local time, and a shell may have told Python another one (TZ, as MSYS2 and Cygwin set it): hw.csv, written in the same seconds, says how many quarters of an hour lie between."""
    off = round((beside[-1][0] - rows[-1][0]) / 900) * 900 if rows and beside else 0
    return [(t + off, v) for t, v in rows] if off else rows


def by_game(rows):
    """What the game alone used, of rows of hw.csv: (percent of the processor, GB in the RAM, GB reserved, GB of graphics memory, percent of the card as Windows counts it, how much of all the card did that is). None: not known, as in runs from before it was asked for."""
    col = lambda i: [r[i] for r in rows if len(r) > i and r[i] is not None]; gb = lambda v: v / 1024 if v else None
    both = [(r[8], r[9]) for r in rows if len(r) > 9 and r[8] is not None and r[9]]
    return mean(col(6)), gb(most(col(4))), gb(most(col(5))), gb(most(col(7))), mean(col(8)), min(100, 100 * sum(a for a, _ in both) / sum(b for _, b in both)) if both else None


def other_programs(path, parts):
    """(percent of the processor other programs used while the parts were measured, [(percent, name)] of the three that used most)."""
    total = []; by = {}
    if path.exists():
        for w in csv.reader(path.read_text(encoding='utf-8', errors='replace').splitlines()):
            try: t, all_, one = float(w[0]), float(w[1]), float(w[3])
            except (ValueError, IndexError): continue
            if any(end - long <= t <= end for end, long in parts): total.append(all_); by[w[2]] = by.get(w[2], 0) + one
    return mean(total), sorted(((v / len(total), n) for n, v in by.items() if n), reverse=True)[:3]


def mean(v): v = [x for x in v if x is not None]; return sum(v) / len(v) if v else None
def most(v): return max((x for x in v if x is not None), default=None)
def shown(v, form, unit): return f'{v:{form}} {unit}' if v is not None else f'? {unit}'


def played_on(rows, name):
    """The values of the card the game ran on: the one the log names; of several with that name the busiest."""
    by = {}
    for r in rows: by.setdefault(r[1][7], []).append(r)
    same = [n for n in by if n in tools.cards() and tools.cards()[n][0].lower() == (name or '').lower()] or list(by)
    best = max(same, key=lambda n: mean([r[1] for _, r in by[n]]) or 0, default=0); return best, by.get(best, [])


def measured(text):
    """[(part, its end, frames, seconds, fps, 1 % low, longest ms, median ms)] of a game's log."""
    return [(m[2], seconds(m[1]), int(m[3]), float(m[4]), float(m[5]), float(m[6]), float(m[8]), float(m[7])) for m in re.finditer(
        r'(?m)^(\S+Z) .*scene: score (?!all:)([\w.-]+): (\d+) frames in ([\d.]+) s, ([\d.]+) fps, 1% low ([\d.]+),.*?median ([\d.]+) ms.*?longest ([\d.]+) ms', text)]


def with_generated(text):
    """[(time, fps on the screen with the generated frames)] of a game's log."""
    return [(seconds(t), float(v)) for t, v in re.findall(r'(?m)^(\S+Z) .*render::frames: .*?; ([\d.]+) fps with generated ones', text)]


def summary(name, build, scene, text, looked, overlay, asked, fg=None, unlocker=False, profile='series-s', warmed='', again=True, crashed=(), short=(), extra=()):
    play = tools.DATA/'play'/name; warn = []; never = []; generated = bool(re.search(r'generated frames [1-9]', looked))  # never: these warnings take the run out of every comparison
    find = lambda pattern: (m := re.search(pattern, text)) and m[1].strip()
    settings = dict(re.findall(r'(\w+)=([^,\s]+)', find(r'(?m)^settings .*?options set: (.*)$') or ''))
    parts = measured(text)
    inside = lambda rows, end, long: [v for t, v in rows if end - long <= t <= end]
    which, gpu = played_on(in_step(table(play/'gpu.csv', False), hw := table(play/'hw.csv', True)), find(r'(?m)^native +(.+?), driver'))
    card = [r for p in parts for r in inside(gpu, p[1], p[3])]; pc = [r for p in parts for r in inside(hw, p[1], p[3])]
    up = tools.upscaler(text); wait = tools.waited(text); cold = tools.cold(text)
    say('', '=' * 78, f'TEQUILA BENCHMARK   {scene}   {time.strftime("%Y-%m-%d %H:%M")}', '=' * 78,
        f'Build       {find(r"TEQUILA-BUILD-ID:([^;]+)") or "?"}   (folder {build})',
        f'Graphics    {(graphics := find(r"(?m)^native +(.+?), driver") or "?")}, driver {tools.driver_number(graphics, find(r", driver ([0-9.]+)") or "?")}',
        f'Processor   {find(r"the PC: (.+?), [0-9]+ threads") or "?"}',
        f'Memory      {find(r"; ([0-9.]+ GiB) of memory") or "?"}',
        f'Upscaler    {up["line"]}   (what the game drew > what it made of it)',
        f'Screen      {up["screen"] or "?"}' + (f', the picture of {up["output"]} in the middle of it. --resolution {up["screen"]} measures the whole screen' if up['screen'] and up['screen'] != up['output'] else ''),
        'Picture     ' + ', '.join(f'{label} {settings[k]}' for k, label in (('ray_reconstruction', 'ray reconstruction'), ('frame_generation', 'frame generation'), ('reflex', 'reflex')) if k in settings),
        f'Profile     {tools.PROFILES[profile]}   (--profile {profile}; the game ran as {find(CONSOLE) or "?"})',
        f'Display     {overlay}   (compare only runs with the same display)',
        f'Warm-up     {warmed}', 'Shaders     ' + ('the log does not say whether a frame waited for one' if wait is None else f'{"NOT " if cold else ""}all there: {wait[0]} ms waited for them in the measured parts, {wait[1]} drawings left out meanwhile' if any(wait) else 'all there, no measured frame waited for one'))
    if crashed: say(f'Repeated    the game hung, crashed or lost the scene in {", ".join(crashed)}, this is the next attempt')
    wide = max(len(p[0]) for p in parts) + 2
    say('', f'{"PART":{wide}}{"SECONDS":>8}{"FPS":>8}{"1% LOW":>8}{"LONGEST FRAME":>15}{"CARD BUSY":>11}{"CARD CLOCK":>12}{"CARD TEMP":>11}')
    for n, end, frames, long, fps, low, worst, _ in parts:
        g = inside(gpu, end, long)
        say(f'{n:{wide}}{long:8.0f}{fps:8.1f}{low:8.1f}{worst:12.0f} ms' + (f'{shown(mean([r[1] for r in g]), "9.0f", "%")}{shown(mean([r[2] for r in g]), "8.0f", "MHz")}{shown(mean([r[4] for r in g]), "9.0f", "C")}' if g else ''))
    total = sum(p[3] for p in parts); all_fps = sum(p[2] for p in parts) / total
    say('-' * (wide + 73), f'{"OVERALL":{wide}}{total:8.0f}{all_fps:8.1f}{sum(p[5] * p[3] for p in parts) / total:8.1f}{max(p[6] for p in parts):12.0f} ms')
    if card:
        _, top, full = tools.cards().get(which, ('', None, None)); gb = lambda v: v / 1024 if v is not None else None
        say('', f'Graphics card   {shown(mean([r[1] for r in card]), ".0f", "%")} busy, {shown(mean([r[2] for r in card]), ".0f", "MHz")}, {shown(mean([r[5] for r in card]), ".0f", "W")}, at most {shown(most([r[4] for r in card]), ".0f", "C")}')
        held = lambda bits: mean([bool(r[6] & bits) for r in card]) > .3
        why = 'it was too hot' if held(0x20 | 0x40) else 'it reached its power limit' if held(0x4 | 0x80) else 'neither heat nor the power limit explains it; another program or a driver state may hold it there. Close overlays and recording tools, or restart the PC'
        slow = [r[2] for r in card if top and r[1] is not None and r[2] is not None and r[1] > 80 and r[2] < .78 * top]  # working hard, and still far below its clock
        if len(slow) > .05 * len(card): never.append(f'The graphics card ran at only {mean(slow):.0f} MHz for {100 * len(slow) / len(card):.0f} % of the time (it can reach up to {top:.0f} MHz): {why}. The fps are lower than this PC can do. Do not compare this run with others.')
    else: say('', 'Graphics card   no values (' + ('nvidia-smi gave none' if tools.nvidia_smi() else 'nvidia-smi was not found') + ')')
    if pc:
        own = dict(zip(('processor', 'memory', 'reserved', 'graphics memory', 'graphics card', 'share'), by_game(pc))); line = {'processor': '.0f', 'memory': '.1f', 'graphics memory': '.1f', 'graphics card': '.0f'}
        say('Game alone      ' + (', '.join(f'{k} {own[k]:{d}} {"%" if d == ".0f" else "GB"}' + (f' ({own["reserved"]:.1f} GB reserved)' if k == 'memory' and own['reserved'] else f' as Windows counts it, {own["share"]:.0f} % of all its work' if k == 'graphics card' and own['share'] is not None else '') for k, d in line.items() if own[k] is not None) or 'no values'))
        if gone := [k for k in line if own[k] is None]: say(f'                not known for the game alone: {", ".join(gone)}. Whole PC has it with all other programs')
        first = hw[0][1]; was = lambda v: f' ({v / 1024:.1f} GB before the game)' if v else ''
        say(f'Whole PC        processor {mean([r[0] for r in pc]):.0f} %, its busiest thread {mean([r[1] for r in pc]):.0f} %, memory {max(r[2] for r in pc) / 1024:.1f} GB{was(first[2] if not first[4] else 0)}' + (f', graphics memory {shown(gb(most([r[0] for r in card])), ".1f", "GB")} of {shown(gb(full), ".1f", "GB")}{was(gpu[0][1][0] if not first[4] else 0)}' if card else ''))
    busy, who = other_programs(play/'others.csv', [(p[1], p[3]) for p in parts])
    if busy is not None:
        named = ', '.join(f'{n} {v:.1f} %' for v, n in who if v >= .1); say(f'Other programs  {busy:.1f} % of the processor' + (f' (most: {named})' if named else ''))
        if busy > BESIDE: (never if busy > 2 * BESIDE else warn).append(f'Other programs used {busy:.0f} % of the processor ({named}). That costs fps where the processor sets the pace. Close them and run again.')
    if rest := json.loads((play/'config.json').read_text(encoding='utf-8')).get('card_before', {}).get(str(which)):
        taken = rest[0] * rest[1] / top if card and top else 0; say(f'Before the game  the card was {rest[0]:.0f} % busy at {rest[1]:.0f} MHz' + (f', {taken:.0f} % of what it can do' if taken >= 1 else ', as good as idle'))
        if taken > BESIDE: (never if taken > 2 * BESIDE else warn).append(f'Another program kept the graphics card {rest[0]:.0f} % busy at {rest[1]:.0f} MHz before the game started: a video, a recording, a wallpaper that moves? Close it and run again.')
    holds = held_back(text, settings, generated, fg, unlocker)
    say('', 'WHAT COULD HOLD THE FRAMES BACK', *limits(text, settings, generated, fg, unlocker))
    for file, flags in tools.own_limits(): say(f'  Your own {file} has {", ".join(flags)}. That counts for your game, not for this run: the benchmark does not use the file')
    warn += profiled(profile, settings, asked)
    if (ran := find(CONSOLE)) and not ran.endswith(tools.PROFILES[tools.profile(profile)[0]]): invalid(name, f'The game ran as {ran}, and the profile {profile} is another console.')
    if holds: invalid(name, f'This run is not what it should be: {"; ".join(holds)}. The fps are not those this PC can do.')
    if fg:
        shown_ = with_generated(text)
        say('', f'FRAME GENERATION {fg}{" with the MFG Unlocker" if unlocker else ""}', *(f'  {p[0]:<16}{p[4]:.0f} fps rendered, {v:.0f} shown' for p in parts if (v := mean([v for t, v in shown_ if p[1] - p[3] <= t <= p[1]])) is not None))
        each = [(float(x), int(n)) for x, n in re.findall(r'Streamline showed ([\d.]+) pictures to each of (\d+) frames', text)]; got = sum(x * n for x, n in each) / max(1, sum(n for _, n in each))
        if each and got < .9 * int(fg[0]): never.append(f'{fg} was asked for, but only {got:.1f} pictures were shown to each frame.' + ('' if unlocker else ' The card may need --mfg-unlocker for that.'))
    if unlocker and tools.menu_opened(play/'unlocker.log'): never.append('The menu of the MFG Unlocker was open over the game. It covers the scene and costs frames. Do not compare this run with others, and do not press its key (Backspace) during a run.')
    if cold: (warn if again else never).append(f'This run was not warm, {cold}. ' + ('So it was in the run before, and this build may always do it. 1% LOW and LONGEST FRAME show it.' if again else 'Play it again, without --no-warm-up.'))
    if asks(settings) and (without := aside(text, parts)): never.append(f'Ray Reconstruction was asked for, but not at work in {", ".join(without)}: the game puts it aside when the memory of the card is short. Do not compare this run with others.')
    if (away := float((re.search(r'behind another window (\d+) s', looked) or [0, 0])[1])) > 3: never.append(f'The game was behind another window for {away:.0f} s. Do not compare this run with others.')
    if held := re.findall(r'walk: the player is more than .*? behind at ([\d.]+) s', text) or re.findall(r'walk: the player is more than()', text): never.append('Something held the player up on the way' + (f' at {held[0]} s' if held[0] else '') + ': this run did not see what others see. Do not compare it with others.')
    for file, missing, all_, took in short:
        if missing > FEW * all_: (never if missing > MANY * all_ else warn).append(f'{missing} of {all_} vehicles of {file} never appeared: the processor and the card had less to do in that part.')
        if took > 20: say(f'Traffic         the game took {took:.0f} s to make that of {file}, usually it takes 2 to 8. Nothing is measured meanwhile')
    if recorded := [o for o in extra if o in ('--record', '--burst') or 'LARP_CAPTURE' in o]: never.append(f'Pictures were written during this run ({", ".join(recorded)}), which costs frames. Do not compare it with others.')
    took = {k.lower() for k in settings}  # the game lists what it understood, a mistyped name or value is missing there
    if settings and (lost := [kv for kv in asked if kv.split('=')[0].strip().lower() not in took and kv.split('=')[-1].strip().lower() != 'default']):
        never.append(f'The game did not take {", ".join(lost)}: there is no such setting, or not this value. What was measured is the setting it has otherwise. Do not compare this run with others.')
    limit = tools.number(settings.get('frame_rate', ''))
    if limit and (at := [p[0] for p in parts if p[7] <= CAPPED * 1000 / limit]): warn.append(f'{", ".join(at)}: most frames are at the limit of frame_rate={limit:g}, the highest Tequila knows. A gain cannot be seen there: take a higher --resolution for all variants.')
    for p in parts:
        if p[6] > 200: warn.append(f'{p[0]}: one frame took {p[6]:.0f} ms, a visible hitch.')
    say('', 'FPS             frames the game renders each second, ' + ('without the generated ones, which take time from them' if fg else 'with no V-Sync, frame limit, Reflex or generated frames'),
        '1% LOW          fps during the slowest 1 % of frames: the closer to FPS, the smoother. OVERALL: the mean of the parts by their length',
        'LONGEST FRAME   the worst single hitch',
        'CARD BUSY       near 100 %: the graphics card sets the pace of that part. Well below: the processor does, and a faster card would change little. It is the whole card',
        'GAME ALONE      what the game itself used, as Windows counts it. WHOLE PC: with Windows and every other program. Processor and card are means, memory the most.\n                For Windows the card is busy while it works, for CARD BUSY (nvidia-smi) also in short pauses between: that is more, unless the card is at its limit')
    warn = never + warn; result(name, valid=True, compare=not never, warnings=warn, profile=profile, upscaler=up, warm_up=warmed, waited_for_shaders=wait, crashed=list(crashed))
    say('', f'RESULT: VALID{", WITH WARNINGS" if warn else ""}. Every part was measured completely.', *(f'WARNING: {w}' for w in warn),
        'Runs of the same build differ by about 1 to 2 %. For a comparison, run each build at least twice.')
    say('', f'Pictures: {tools.short(play / "shots")}', f'Saved to: {tools.short(log)}')


def asks(settings): return settings.get('ray_reconstruction', 'off') != 'off'


def aside(text, parts):
    """The parts in which Ray Reconstruction did not make the pictures, at their start or later. Empty also if the log does not say."""
    state = [(seconds(t), on == 'true') for t, on in re.findall(r'(?m)^(\S+Z) .*active_preset=\w+ active_rr=(\w+)', text)]; out = []
    for p in parts:
        begin = p[1] - p[3]; before = [on for t, on in state if t <= begin][-1:]
        if state and not all(before + [on for t, on in state if begin < t <= p[1]]): out.append(p[0])
    return out


def profiled(profile, settings, asked):
    """Says with which settings the game played, as its own log has them. Returns what has to be warned of."""
    _, want, out = tools.profile(profile); listed = lambda d: textwrap.wrap(', '.join(f'{k}={v}' for k, v in d.items()), 110, initial_indent='    ', subsequent_indent='    ', break_on_hyphens=False)
    changed = [k for k in dict.fromkeys(kv.partition('=')[0].strip().lower() for kv in asked) if k in want]; lost = [k for k in want if settings and k not in settings and k not in changed]
    say('', f'PROFILE {profile}: the launcher\'s {tools.PROFILES[profile]}', f'  The game runs as Xbox {tools.PROFILES[tools.profile(profile)[0]]}' + ('. Everything it has a setting for is at its own default, except what stands at "Picture"' if not want else f', with these {len(want) - len(lost)} settings:'),
        *listed({k: settings.get(k, v) for k, v in want.items() if k not in lost}))
    if changed: say('  Of these your options changed: ' + ', '.join(f'{k} (the profile has {want[k]})' for k in changed))
    if out: say('  Left out, as it limits frames or adds generated ones: ' + ', '.join(f'{k}={v}' for k, v in out.items() if settings.get(k) != v))
    if mine := tools.own_profile(): say(f'  Your own game: {mine[0]}' + ('' if mine[1] == profile else f'. This run does not show how fast that is: --profile {mine[1]}'))
    return [f'This version of the game does not know {len(lost)} of the {len(want)} settings of the profile: {", ".join(lost)}. It played without them.'] if lost else []


def held_back(text, settings, generated, fg=None, unlocker=False):
    """What held the frames back after all, by the game's own log."""
    want = {k: tools.FREE_INI[k] for k in ('frame_rate', 'frame_generation', 'reflex')}
    if fg: want['frame_generation'] = fg; del want['reflex']
    why = [f'{k}={settings.get(k, "not taken")}' for k in want if settings and settings.get(k) != want[k]]
    if fg and not generated: why.append('no generated frames were seen')
    there = bool(tools.UNLOCKED.search(text))
    if there and not unlocker: why.append('the MFG Unlocker was loaded although nobody asked for it')
    if unlocker and not there: why.append('the MFG Unlocker was not loaded' + (f' ({no[1]})' if (no := re.search(r'MFG Unlocker: not loaded: (.+)', text)) else ''))
    if generated and not fg: why.append('there were generated frames')
    if any('not held by' not in l for l in re.findall(r'PC renderer: screen: \d+ frames shown.*', text)): why.append('the presents waited for the screen (V-Sync)')
    ticks = [(int(n), int(m)) for n, m in re.findall(r'tick hold since the last line: (\d+) of (\d+) ticks held', text)]
    if not fg and sum(n for n, _ in ticks) > .05 * sum(m for _, m in ticks): why.append('Tequila let the frames begin later (tick hold)')
    return why


def limits(text, settings, generated, fg=None, unlocker=False):
    """Every limiter and how it was in this run, by the game's own log: a line each, with !! where it held the frames back."""
    presents = re.findall(r'PC renderer: screen: \d+ frames shown.*', text); ticks = [(int(n), int(m)) for n, m in re.findall(r'tick hold since the last line: (\d+) of (\d+) ticks held', text)]
    n, m = sum(n for n, _ in ticks), sum(m for _, m in ticks); is_ = lambda k: settings.get(k, 'not in the log')
    wait = any('not held by' not in l for l in presents)
    rows = [('V-Sync', 'on, the presents waited for the screen' if wait else 'off' if presents else 'not in the log', wait),
            ('Frame limit', f'frame_rate={is_("frame_rate")}' + (', the highest there is' if is_('frame_rate') == tools.FREE_INI['frame_rate'] else ''), is_('frame_rate') != tools.FREE_INI['frame_rate']),
            ('Frame generation', is_('frame_generation') + (', generated frames were seen' if generated else ''), is_('frame_generation') != (fg or 'off') or generated != bool(fg)),
            ('MFG Unlocker', 'loaded' if tools.UNLOCKED.search(text) else 'not loaded', bool(tools.UNLOCKED.search(text)) != unlocker),
            ('Reflex', is_('reflex') + (', frame generation needs it' if fg and is_('reflex') != 'off' else ''), not fg and is_('reflex') != 'off'),
            ('Delayed frames', f'{n} of {m}' + (', by Reflex' if fg and n else '') if m else 'none', not fg and n > .05 * m),
            ('NVIDIA, RivaTuner', 'no frame limit, V-Sync not forced (looked at before the start)', False)]
    return [f'{"!!" if bad and settings else "  "}{what:<18}{how}' for what, how, bad in rows]


def standard(profile='series-s'):
    """What every run is played with, unless it says otherwise, and the settings of its profile. DLSS needs an RTX card of NVIDIA."""
    ini = {'upscaler': 'dlss' if any('RTX' in card for card, *_ in tools.cards().values()) else 'fsr', 'upscaler_mode': 'balanced'} | tools.profile(profile)[1]
    return ['--set', 'LARP_DLSS_PRESET=5', *(x for k, v in ini.items() for x in ('--ini', f'{k}={v}'))]


def menu():
    """Start-Benchmark.cmd without anything behind it."""
    print("""
  TEQUILA BENCHMARK

  1  Short    1 minute measured,  about 2 minutes in all
  2  Medium   3 minutes measured, about 6 minutes in all
  3  Long     7 minutes measured, about 11 minutes in all
  4  Another scene
  5  Another console profile (now Series S; then choose the scene)
""")
    want = {'1': 'short', '2': 'medium', '3': 'long'}; profile = 'series-s'; names = list(tools.PROFILES)
    try:
        while v := input('Your choice (empty: stop): ').strip().strip('"').lower():
            if v == '5':
                print('\n' + '\n'.join(f'  {i}  {tools.PROFILES[n]}' for i, n in enumerate(names, 1)) + '\n'); v = input('Number of the profile: ').strip().strip('"').lower()
                profile = names[int(v) - 1] if v in '1234' and v else v if v in names else profile; print(f'Profile: {tools.PROFILES[profile]}'); continue
            if v == '4': subprocess.run([sys.executable, 'scenes.py', 'list']); v = input('Name of the scene: ').strip().strip('"')
            v = want.get(v, v)
            if v in scenes(): return ['--scene', v, '--profile', profile]
            print(f'There is no scene {v}.')
    except EOFError: pass
    sys.exit(1)


def scenes(): return sorted(p.parent.name for p in here.glob('scenes/*/scene.txt'))


def parts_of(scene, steps):
    """The names of what a scene measures; a scene that would end without a usable result is not started."""
    names = re.findall(r'^\s*(?:measure|zone)\s+(\S+)', steps, re.M)
    if not names: sys.exit(f'The scene {scene} measures nothing: it has no `measure NAME SECONDS`')
    if bad := sorted({n for n in names if names.count(n) > 1 or n == 'all'}): sys.exit(f'The scene {scene} measures {", ".join(bad)} more than once (`all` is the sum of them): the parts could not be told apart')
    return names


def warm_mark(build, scene):
    """The file that says that a build has played a scene. A scene can be a path too, which is no name for a file."""
    return tools.DATA/f'cache-{build}'/('warm-' + re.sub(r'[^\w.-]+', '_', scene))


def named(scene, steps):
    """[(file, its vehicles)] of every `traffic` of a scene. A file that is not there, or a scene in a form the game does not read, would cost minutes before it is said."""
    folder = here/'scenes'/scene; b = (folder/'scene.txt').read_bytes()
    try: assert not b.startswith(b'\xef\xbb\xbf') and b.decode('utf-8') is not None
    except (AssertionError, UnicodeDecodeError): sys.exit(f'{folder/"scene.txt"}: the game reads only UTF-8 without a mark at its beginning (BOM). Save it like that; the Notepad of Windows calls it "UTF-8"')
    files = re.findall(r'(?m)^\s*(traffic|walk|drive)\s+(?!off\b)(\S+)', steps)
    if gone := sorted({f for _, f in files if not (folder/f).is_file()}): sys.exit(f'The scene {scene} names {", ".join(gone)}, and that is not in {folder}')
    return [(f, len(re.findall(r'(?m)^car ', (folder/f).read_text(encoding='utf-8', errors='replace')))) for what, f in files if what == 'traffic']


def room(build, warm):
    """A disk that runs full in the middle costs the run, and the shaders converted so far."""
    first = not any((tools.DATA/f'cache-{build}').glob('warm-*')); need = 10 if first else 2; at = next(p for p in (tools.DATA, *tools.DATA.parents) if p.exists()); free = shutil.disk_usage(at).free / 2**30
    if free < need: sys.exit(f'Only {free:.1f} GB are free on the disk of {tools.DATA}, {need} are needed{" for the first run of a build (converted shaders)" if first else ""}')
    if first: print('The first run of this build: the game converts its shaders, that takes some minutes more, with v2.0.0 about a quarter of an hour.' + ('' if warm else ' This run will not count.'), flush=True)


def watched(command):
    """Runs play.py and says meanwhile how far it is. What it said, and its exit code."""
    out = []; p = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8', errors='replace', env=dict(os.environ, PYTHONUTF8='1'))
    try:
        for l in p.stdout:
            out.append(l)
            if 'scene: the world is up' in l: print(f'{l[:7]}  the world is there, the scene begins', flush=True)
            elif m := re.match(rf'(.{{7}}).*scene: score (?!all:)({NAME}): .*? ([\d.]+) fps', l): print(f'{m[1]}  {m[2]}: {m[3]} fps', flush=True)
        return ''.join(out), p.wait()
    except KeyboardInterrupt:
        try: p.wait(15)  # it got the Ctrl+C as well, and takes the game along
        except subprocess.TimeoutExpired: p.kill()
        raise


def main():
    global log
    a = sys.argv[1:]
    if a == ['--menu']: a = menu()
    if {'-h', '--help'} & set(a): sys.exit(__doc__)
    tools.pillow()
    warm, never = (bool(a.count(o)) for o in ('--warm-up', '--no-warm-up')); a = [x for x in a if x not in ('--warm-up', '--no-warm-up')]
    if warm and never: sys.exit('--warm-up and --no-warm-up are both there. Take one')
    asked_for = option(a, '--scene'); scene = asked_for or 'short'; build = option(a, '--build'); profile = tools.profile_in(a); beside = option(a, '--compare', many=True)
    overlay = option(a, '--overlay') or 'small'; file = here/'scenes'/scene/'scene.txt'
    if not file.exists(): sys.exit(f'There is no scene {scene}. Available: ' + ', '.join(scenes()))
    if not asked_for and a and a[0] in scenes(): sys.exit(f'{a[0]} is a scene. To play it: --scene {a[0]}, and a name for the run if you like')
    build = tools.name(tools.folder(build or tools.build()), 'The build')
    if not (tools.DATA/build/'tequila.exe').exists(): sys.exit(f'There is no build {build}. Available: ' + ', '.join(tools.builds()))
    steps = tools.written(file); parts = parts_of(scene, steps); cars = named(scene, steps); at = [float(x) for x in re.findall(r'^at ([\d.]+)', steps, re.M)]
    first = name = tools.name(a.pop(0) if a and not a[0].startswith('-') else time.strftime(scene + '-%Y%m%d-%H%M%S'))
    used = lambda n: (tools.DATA/'play'/n).exists() or (RESULTS/f'{n}.log').exists() and 'RESULT: VALID' in tools.written(RESULTS/f'{n}.log')
    if had := next((n for n in (name, f'{name}-w2', f'{name}-w3', f'{name}-warm', f'{name}-warm-w2', f'{name}-warm-w3') if used(n)), None): sys.exit(f'There is a run {had} already, its result stays as it is. Take another name')  # (-w2 and -w3: where a crashed run is repeated, -warm: its warm-up)
    for b in beside: compare.about(b), compare.read(b)  # (said now, not after the run)
    tools.free(tools.given_to(a)); made = tools.generation(a); tools.outside()
    base = ['--minutes', '30', '--overlay', overlay, '--profile', profile, '--set', f'LARP_CACHE_DIR={tools.DATA / ("cache-" + build)}']  # every build keeps its own shaders
    base += standard(profile) + made
    RESULTS.mkdir(parents=True, exist_ok=True)
    tools.game(); tools.tequila()  # what is missing is asked for here, play.py cannot
    if '--no-save' not in a and not tools.save(): sys.exit(f'There is no save. Play the prologue once in the ordinary Tequila ({tools.tequila()}) and save, or name a Tequila that has one in benchmark.ini (tequila = FOLDER)')
    mark = warm_mark(build, scene); warm = warm or not never and not mark.exists()
    room(build, warm)
    print(f'Running {scene} on {build} as {tools.PROFILES[profile]}: about {(1 + warm) * (MINUTES.get(scene) or round((max(at, default=0) + 150) / 60))} minutes{", warm-up and measurement" if warm else ""}. Please do not touch the PC until the result appears.', flush=True)
    def played(first, again):
        """Plays the scene, and once more after a hang, or after a run that was not warm if `again`. (name of the last run, what it said, whether it was repeated as not warm, the runs that hung or crashed before it)"""
        global log
        name = first; repeated = False; crashed = []; gone = 0
        for attempt in (1, 2, 3):
            log = RESULTS/f'{name}.log'; said.clear(); here_ = tools.DATA/'play'/name
            try: out, code = watched([sys.executable, 'play.py', name, build, str(file), *base, *a])
            except KeyboardInterrupt:
                if here_.exists(): (here_/'invalid').touch()
                sys.exit('\nBroken off. The game was closed, this run does not count.')
            end = next((l for l in out.splitlines() if l.startswith('END:')), ''); clean = end.endswith('none'); why = ''
            # The title itself hangs now and then while it makes traffic (v1.0.0 most of all): that says nothing of the speed, so once more. Not after a driver event.
            left = int(m[1]) if (m := re.search(r'ended by itself \| exit (\d+)', end)) else 0
            if clean and (end.startswith('END: HANG') or left >= 0xC0000000): why = end; crashed.append(name); say(end, 'RESULT: NOT VALID. The game hung or crashed.' + (' Trying once more.' if attempt < 3 else ''))
            # Now and then it does not make a vehicle it was asked for. Once more only: a mistake in a scene of one's own would be there every time.
            elif clean and not gone and attempt < 3 and (m := re.match(r'END: (the scene was lost: .+?) \| exit', end)): gone = 1; why = m[1]; crashed.append(name); say(f'RESULT: NOT VALID. In the middle {why}. Trying once more.')
            elif clean and again and not repeated and attempt < 3 and 'ended by itself | exit 0' in end and (cold := tools.cold((here_/'outer.log').read_text(encoding='utf-8', errors='replace'))):
                why = f'It was not warm, {cold}'; repeated = True; say(f'RESULT: NOT VALID. {why}. That was a warm-up, now once more.')
            if not why or attempt == 3: break
            (here_/'invalid').touch(); result(name, valid=False, compare=False, why=why); name = f'{first}-w{attempt + 1}'
        if not (tools.DATA/'play'/name).exists(): log = None; sys.exit('Not started: ' + next((l for l in reversed(out.splitlines()) if l.strip()), 'no reason was given'))
        if code or not end: invalid(name, 'The game could not be started or watched:\n' + out[-1500:])
        if not end.endswith('driver events: none'): invalid(name, code=3, why=f'The graphics driver reported a problem during the run.\n{end}')
        if 'ended by itself | exit 0' not in end:
            panic = re.findall(r'(?m)^.*panicked at .*(?:\n.+)?', (tools.DATA/'play'/name/'outer.log').read_text(encoding='utf-8', errors='replace')); invalid(name, f'The game did not end the way it should: {end[5:].split(" | ")[0]}' + (', with the exit code ' + m[1] if (m := re.search(r'itself \| exit (\d+)', end)) else '') + '.' + (f'\n{panic[-1].strip()}' if panic else '') + f'\n{end}')
        return name, out, repeated, crashed

    if warm:
        print('First the warm-up: the same scene once, so that all shaders are there. It does not count.', flush=True)
        name, *_ = played(f'{first}-warm', False); wait = tools.waited((tools.DATA/'play'/name/'outer.log').read_text(encoding='utf-8', errors='replace'))
        result(name, valid=False, compare=False, why='It was the warm-up of another run', waited_for_shaders=wait); mark.parent.mkdir(parents=True, exist_ok=True); mark.touch()
        print('The warm-up is done' + (f': the game waited {wait[0]} ms for shaders in it' if wait else '') + '. Now the run that counts.', flush=True)
        warmed = f'played before this run, not counted ({name})'
    else: warmed = 'left out (--no-warm-up)' if never else f'not needed, this build has played {scene} before'
    name, out, repeated, crashed = played(first, not never)
    if repeated: warmed = f'played before this run, not counted ({first}: it waited for shaders)'
    text = (tools.DATA/'play'/name/'outer.log').read_text(encoding='utf-8', errors='replace')
    want, got = len(parts), len(re.findall(rf'scene: score (?!all:){NAME}:', text))
    if got != want: invalid(name, f'Only {got} of {want} parts were measured.')
    # (The game counts those of the part before as well, which wait out of sight: what is missing is the difference, and it is missing among those of this part.)
    came = [(float(s), int(n), int(m)) for s, n, m in re.findall(r'traffic: after ([\d.]+) s (\d+) of (\d+) vehicles are there', text)]
    if len(came) < len(cars): invalid(name, f'The traffic of {len(cars) - len(came)} of {len(cars)} parts never appeared.')
    short = [(f, m - n, all_ or m, s) for (f, all_), (s, n, m) in zip(cars, came)]
    if few := [s for s in short if s[1] > .5 * s[2]]: invalid(name, f'Most of the traffic of a part never appeared: {few[0][1]} of the {few[0][2]} vehicles of {few[0][0]} were missing.')
    summary(name, build, scene, text, out, overlay, [v for o, v in zip(a, a[1:]) if o == '--ini'] + [v[6:] for v in a if v.startswith('--ini=')], made[1].split('=')[1] if made else None, '--mfg-unlocker' in a, profile, warmed, not never, crashed, short, [x if x.startswith('--') else f'--set {x}' for x in a if x.split('=')[0] in ('--record', '--burst') or x.upper().startswith('LARP_CAPTURE')])
    mark.parent.mkdir(parents=True, exist_ok=True); mark.touch()
    if beside:
        o = subprocess.run([sys.executable, 'compare.py', *beside, '--', name], capture_output=True, text=True, encoding='utf-8', env=dict(os.environ, PYTHONUTF8='1'))
        say('', f'COMPARISON   A: {", ".join(beside)}   B: this run', (o.stdout + o.stderr).rstrip())


if __name__ == '__main__': main()
