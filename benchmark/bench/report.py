"""report.py SERIES | A-1 A-2 ... -- B-1 B-2 ...: what two versions or settings did with the hardware, as text for a pull request.
SERIES is what series.py or versions.py saved: series-0101-213455, or only 0101-213455. Otherwise the names of runs, as in compare.py.
Every number comes from the files of the runs. Runs that do not count are refused, and those a series threw away are named.

--primary MEASURE   the one that decides, chosen before the runs: fps (default), low, shown (with generated frames), vram, vrammean, gameram, game (its memory), perwatt.
                    All of them are of the game alone. Runs from before that was asked for have only cardvram, the memory of the whole card
                    One part of the scene instead of all of them: fps:city-walk
--of NAME           the variant to compare with the first, if the series has more than two
--title TEXT        the heading, e.g. "Frame generation 2x"
--pc                with the table of this PC (system.py)
--out FILE          writes it to a file as well
--check FILE        looks through a finished report for what must not be published: paths, names of this PC and its user, keys, and places nobody filled in
Examples: python report.py 0101-213455 --title "Frame generation 2x" --pc --out run/report-550.md
          python report.py base-1 base-2 -- new-1 new-2 --primary vram
          python report.py --check run/report-550.md"""
import argparse, json, os, re, subprocess, sys
from pathlib import Path
import compare, run, system, tools

# key: (what the table says, unit, decimals, what is better: 1 more, -1 less, 0 neither, the least spread runs of one build are taken to have).
# That spread is what runs of one build had on an RTX 4070 Ti (the median of 8 groups, 2027-01-02). It keeps two runs that happen to agree from making a difference of nothing.
# fps and 1 % low have none, so that they say the same as compare.py.
MEASURES = {
    'fps': ('fps', '', 1, 1, 0), 'low': ('1 % low, fps', '', 1, 1, 0), 'shown': ('fps on the screen, with generated frames', '', 0, 1, .9), 'longest': ('longest frame', 'ms', 0, -1, 3.7),
    'gamebusy': ('The game: graphics card', '%', 0, 0, .6), 'vram': ('The game: graphics memory, at most', 'GB', 2, -1, .05), 'vrammean': ('The game: graphics memory, mean', 'GB', 2, -1, .04), 'gamecpu': ('The game: processor', '%', 0, 0, .2),
    'gameshare': ('The game: part of all the card did', '%', 0, 0, .2), 'gameram': ('The game: memory in the RAM, at most', 'GB', 1, -1, .2), 'game': ('The game: memory reserved, at most', 'GB', 1, -1, .06),
    'busy': ('Whole PC: graphics card', '%', 0, 0, .6), 'clock': ('Graphics card clock', 'MHz', 0, 0, 2), 'power': ('Graphics card power', 'W', 0, 0, 1.3), 'perwatt': ('fps for 100 W of the card', '', 1, 1, .08), 'temp': ('Graphics card temperature, at most', 'C', 0, 0, .5),
    'cardvram': ('Whole PC: graphics memory, at most', 'GB', 2, -1, .05), 'cpu': ('Whole PC: processor', '%', 0, 0, .2), 'thread': ('Whole PC: busiest thread of the processor', '%', 0, 0, .4), 'ram': ('Whole PC: memory, at most', 'GB', 1, 0, .2)}
DECIDE = ('fps', 'low', 'shown', 'vram', 'vrammean', 'gameram', 'game', 'perwatt', 'cardvram')  # the others are neither good nor bad by themselves (fewer frames need less power), or too much chance (one long frame, other programs in the memory)
ALL = 'overall'
# What the first lines say, whichever measure decides: who saves memory at the same fps did not change nothing.
SPEED = {'fps': 'fps', 'low': '1 % low', 'shown': 'fps on the screen'}
HARDWARE = {'vram': "the game's graphics memory", 'game': "the game's memory", 'gamebusy': "the game's use of the card", 'power': 'power of the card', 'gamecpu': "the game's use of the processor"}
WHOLE = {'vram': ('cardvram', 'graphics memory (whole PC)'), 'gamebusy': ('busy', 'graphics card (whole PC)'), 'gamecpu': ('cpu', 'processor (whole PC)')}  # in place of what older runs did not ask for


def measures(name):
    """{part: {measure: value}} of a run, and `overall`. A value nobody took is missing."""
    log = compare.find(name); play = log.parent; text = log.read_text(encoding='utf-8', errors='replace'); parts = run.measured(text); score = compare.read(name); out = {}
    hw = run.table(play/'hw.csv', True); _, gpu = run.played_on(run.in_step(run.table(play/'gpu.csv', False), hw), (re.search(r'(?m)^native +(.+?), driver', text) or ['', ''])[1]); shown = run.with_generated(text)
    for part, of in [*((p[0], [p]) for p in parts), (ALL, parts)]:
        inside = lambda rows: [v for p in of for t, v in rows if p[1] - p[3] <= t <= p[1]]
        g, h, s = inside(gpu), inside(hw), inside(shown); col = lambda rows, i: [r[i] for r in rows if len(r) > i]; gb = lambda v: v / 1024 if v else None
        m = dict(fps=score[part][0], low=score[part][1], longest=max(p[6] for p in of), shown=run.mean(s), busy=run.mean(col(g, 1)), clock=run.mean(col(g, 2)), power=run.mean(col(g, 5)), temp=run.most(col(g, 4)),
                 cardvram=gb(run.most(col(g, 0))), cpu=run.mean(col(h, 0)), thread=run.mean(col(h, 1)), ram=gb(run.most(col(h, 2))), vrammean=gb(run.mean(col(h, 7))))
        m['gamecpu'], m['gameram'], m['game'], m['vram'], m['gamebusy'], m['gameshare'] = run.by_game(h)
        if m['power']: m['perwatt'] = 100 * m['fps'] / m['power']
        out[part] = {k: v for k, v in m.items() if v is not None}
    return out


def margin(key, a, b):
    """As in compare.py, but no less than what runs of one build differ by anyway."""
    of = sum((v - compare.mean(g)) ** 2 for g in (a, b) for v in g); left = len(a) + len(b) - 2; spread = max((of / left) ** .5, MEASURES[key][4])
    return max(compare.margin(a, b), (compare.STUDENT[left] if left < len(compare.STUDENT) else 2.0) * spread * (1 / len(a) + 1 / len(b)) ** .5)


def judged(key, a, b):
    """(difference in percent, its margin or None, `better`, `worse`, `more`, `less`, `no clear difference` or ''); None without a base."""
    base = compare.mean(a)
    if not base: return None
    by = compare.mean(b) - base
    if min(len(a), len(b)) < 2: return 100 * by / base, None, ''
    m = margin(key, a, b); good = MEASURES[key][3]
    return 100 * by / base, 100 * m / base, 'no clear difference' if abs(by) <= m else ('better' if by * good > 0 else 'worse') if good else 'more' if by > 0 else 'less'


def series(given, of=None):
    """(names and runs of both sides, [what was thrown away]) of a saved series."""
    stamp = re.sub(r'^series-|\.log$', '', Path(given).name); file = run.RESULTS/f'series-{stamp}.log'
    if not file.is_file(): sys.exit(f'There is no {tools.short(file)}. Give the time of a series, as in series-0101-213455, or the names of runs: A-1 A-2 -- B-1 B-2')
    text = file.read_text(encoding='utf-8'); pairs = re.findall(r'(?m)^===== A: (.+?)   B: (.+)$', text)
    if not pairs: sys.exit(f'{tools.short(file)} compared nothing')
    if of and of not in [b for _, b in pairs]: sys.exit(f'--of {of}: the series has {", ".join(b for _, b in pairs)}')
    if len(pairs) > 1 and not of: sys.exit(f'The series has more than two variants: name one with --of ({", ".join(b for _, b in pairs)})')
    a, b = next(p for p in pairs if not of or p[1] == of); done = re.findall(rf'(?m)^(.+)-{re.escape(stamp)}-(\S+): done$', text)
    lost = [f'{n}-{stamp}-{i}: {why}' for n, i, why in re.findall(rf'(?m)^(.+)-{re.escape(stamp)}-(\S+): (?:thrown away, |(?=not valid|done, but))(.+)$', text) if n in (a, b)]
    return [(n, [f'{v}-{stamp}-{i}' for v, i in done if v == n]) for n in (a, b)], lost


def config(name):
    try: return json.loads((compare.find(name).parent/'config.json').read_text(encoding='utf-8'))
    except (OSError, ValueError): return {}


def version(name):
    """What was played: how the build calls itself, the version of Tequila, its release and the commit it was built from."""
    text = compare.find(name).read_text(encoding='utf-8', errors='replace'); find = lambda p: (m := re.search(p, text)) and m[1].strip()
    label = find(r'TEQUILA-BUILD-ID:([^;]+)') or '?'; head = (re.search(r'-([0-9a-f]{7,40})$', label) or ['', ''])[1]; origin = ''
    if m := re.search(r'[\\/](build-[^\\/]+)[\\/]tequila\.exe', ' '.join(config(name).get('cmd', []))):
        if (f := tools.DATA/m[1]/'origin.txt').is_file(): origin = (re.search(r'commit (\w+)', tools.written(f)) or ['', ''])[1]
    made = []; at = origin  # versions.py writes into its own commits what they were made of
    while at and (m := re.match(r'(\w{9,}) (with the scenes of|merged into) (\w{9,})$', git('log', '-1', '--format=%s', at))):
        made.insert(0, m[2] + ' ' + m[3]); at = m[1] if m[2].startswith('with') else None; head = m[3] if at is None else m[1]; first = m[1]
    return dict(label=label, version=find(r'tequila build version="([^"]+)"') or '?', built=origin, made=f'{first} {", ".join(made)}' if made else '', tag=git('describe', '--tags', head) if head else '')


def git(*c):
    try: r = subprocess.run(['git', '-C', str(tools.ROOT), *c], stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=30)
    except (OSError, subprocess.TimeoutExpired): return ''
    return r.stdout.strip() if not r.returncode else ''


def options(name):
    """The options of a run that could tell it from another. Paths say whose PC it is: only their last part stays."""
    c = config(name); return {k: re.sub(r'.*[\\/]', '', v) if re.search(r'[\\/]', v) else v for kv in (*c.get('ini', []), *c.get('set', [])) if not kv.startswith('LARP_CACHE_DIR=') for k, _, v in [kv.partition('=')]} | {'profile': c.get('profile', 'series-s')}


def cell(v): return str(v).replace('|', '\\|').replace('\n', ' ')
def rows(head, body): return ['| ' + ' | '.join(head) + ' |', '|---|' + '---:|' * (len(head) - 1), *('| ' + ' | '.join(cell(c) for c in r) + ' |' for r in body)]
def leveled(head, body): return [l if i != 1 else '|' + '---|' * len(head) for i, l in enumerate(rows(head, body))]


def compared(key, a, b):
    """Two columns of values, and the difference."""
    _, unit, digits, *_ = MEASURES[key]; j = judged(key, a, b); line = lambda v: ' / '.join(f'{x:.{digits}f}' for x in v) + (f' {unit}' if unit else '')
    return [line(a), line(b), '?' if not j else f'{j[0]:+.1f} %' + (f' +/-{j[1]:.1f}' if j[1] is not None else ''), j[2] if j else '']


def brief(what, names, have, col):
    """One line on several measures: those that differ with their values, then the others by name. '' without any."""
    clear, level, open_ = [], [], []
    for k, n in names.items():
        if not have(k) or not (j := judged(k, *col(k))): continue
        _, unit, digits, *_ = MEASURES[k]; a, b = (f'{compare.mean(v):.{digits}f}' for v in col(k)); change = f'{n} {j[0]:+.1f} % ({a} to {b}{" " + unit if unit else ""}{", " + j[2] if j[2] in ("better", "worse") else ""})'
        (open_ if j[1] is None else level if j[2] == 'no clear difference' else clear).append(n if j[2] == 'no clear difference' else change)
    say = [*([', '.join(clear)] if clear else []), *([f'No clear difference: {", ".join(level)}'] if level else []), *([f'Not decided, one run of a side: {", ".join(open_)}'] if open_ else [])]
    return f'**{what}:** {". ".join(say)}.' if say else ''


def report(sides, lost=(), primary='fps', title='', pc=False):
    """The lines of the report."""
    (na, ra), (nb, rb) = sides; key, _, part = primary.partition(':'); part = part or ALL
    for n, r in sides:
        if not r: sys.exit(f'There is no run of {n} that counts')
    if twice := sorted({r for r in ra + rb if (ra + rb).count(r) > 1}): sys.exit(f'The same run twice: {", ".join(twice)}')
    facts = {r: compare.about(r) for r in ra + rb}  # refuses what is not valid
    if out := [f'{r}: {f["warnings"][0]}' for r, f in facts.items() if f['warnings']]: sys.exit('These runs must not be compared:\n' + '\n'.join(out))
    if len({f['scene'] for f in facts.values()}) > 1: sys.exit('The runs are of different scenes')
    got = {r: measures(r) for r in ra + rb}; names = [p for p in got[ra[0]] if all(p in g for g in got.values())]
    if any(set(g) != set(got[ra[0]]) for g in got.values()): sys.exit('The runs measured different parts')
    if part not in names: sys.exit(f'--primary {primary}: the scene has {", ".join(p for p in names if p != ALL)}')
    have = lambda k, p: all(k in got[r][p] for r in ra + rb); col = lambda rs, k, p: [got[r][p][k] for r in rs]
    if not have(key, part): sys.exit(f'--primary {primary}: not every run has a value for that' + ('. It is there only with --frame-generation' if key == 'shown' else '. They are from before the game alone was asked for: --primary cardvram has the whole card' if key in ('vram', 'vrammean') else ''))
    va, vb = version(ra[0]), version(rb[0]); oa, ob = options(ra[0]), options(rb[0]); first = facts[ra[0]]
    for rs, v, n in ((ra, va, na), (rb, vb, nb)):
        if any(version(r)['label'] != v['label'] or facts[r]['exe'] != facts[rs[0]]['exe'] for r in rs): sys.exit(f'The runs of {n} are of different builds')
        if any(options(r) != options(rs[0]) for r in rs): sys.exit(f'The runs of {n} had different options')
    by, m, word = judged(key, col(ra, key, part), col(rb, key, part)) or (0, None, ''); what = MEASURES[key][0] + (f' in {part}' if part != ALL else '')
    say = {'better': 'better', 'worse': 'worse', 'no clear difference': 'no clear difference', '': 'not decided'}[word]
    o = [f'### {title or f"{nb} against {na}"}', '', f'**Result on this PC: {say}.** {cell(nb)} against {cell(na)}, {what}: {by:+.1f} %' + (f' +/-{m:.1f} (95 %), {len(ra)} and {len(rb)} runs.' if m is not None else '. One run of a side says nothing about chance: two of each at least.')]
    if word == 'no clear difference': o.append(f'With this many runs a difference below about {m:.1f} % cannot be seen. That does not mean there is none.')
    use = dict((k, n) if k not in WHOLE or have(k, ALL) else WHOLE[k] for k, n in HARDWARE.items())
    for l in (brief(w, names_, lambda k: have(k, ALL), lambda k: (col(ra, k, ALL), col(rb, k, ALL))) for w, names_ in (('Speed', SPEED), ('Hardware', use))): o += ['', l] if l else []
    differs = sorted({k for k in oa | ob if oa.get(k) != ob.get(k)}); same = va['label'] == vb['label'] and facts[ra[0]]['exe'] == facts[rb[0]]['exe']
    o += ['', '**What was compared**', '', *leveled(['', na, nb], [['Version of Tequila', va['version'], vb['version']], ['Build', va['label'], vb['label']], *([['Made of', va['made'] or '?', vb['made'] or '?']] if va['made'] or vb['made'] else []),
          *([['Nearest release of its base', va['tag'] or '?', vb['tag'] or '?']] if va['tag'] or vb['tag'] else []), ['Commit of the build', va['built'][:9] or '?', vb['built'][:9] or '?'], *([k, oa.get(k, 'not set'), ob.get(k, 'not set')] for k in differs)]), '']
    if same: o += ['Both are the same build: only what the table names differs.' if differs else 'Both are the same build with the same options: any difference is chance.', '']
    elif differs: o += ['Build **and** options differ, so this does not say which of them made the difference.', '']
    starts = sorted((config(r).get('start', ''), n) for n, rs in sides for r in rs)
    o += leveled(['Played with', ''], [['Scene', f'{first["scene"]} ({", ".join(p for p in names if p != ALL)})'], ['Profile', tools.PROFILES.get(first['profile'], '?')], ['Picture', first['upscaler']], ['Frame limits', {'none': 'none: no V-Sync, no frame limit, no Reflex, no generated frames'}.get(first['limiter'], first['limiter'])],
          ['Runs', ', '.join(n for _, n in starts)], ['Played', ' to '.join(dict.fromkeys(s[:16].replace('T', ' ') for s in (starts[0][0], starts[-1][0])))], ['Benchmark', git('log', '-1', '--format=%h', '--', '.') + (', changed since' if git('status', '--porcelain', '--', 'bench') else '') or '?']])
    notes = [f'The two sides had a different {w}.' for w in ('profile', 'upscaler', 'display', 'driver', 'limiter') if len({f[w] for f in facts.values()}) > 1]
    o += ['', '**Frames**', '', *rows(['', na, nb, 'Difference', ''], [[f'{p}, {MEASURES[k][0]}', *compared(k, col(ra, k, p), col(rb, k, p))] for p in names for k in ('fps', 'low', 'shown', 'longest') if have(k, p)])]
    o += ['', '**Hardware**', '', *rows(['', na, nb, 'Difference', ''], [[MEASURES[k][0] + (f', {p}' if p != ALL else ''), *compared(k, col(ra, k, p), col(rb, k, p))] for k in list(MEASURES)[4:] for p in ([*names] if k == 'busy' or k == 'gamebusy' else [ALL]) if have(k, p)])]
    if gone := [MEASURES[k][0].lower() for k in ('busy', 'power', 'cardvram', 'ram') if not have(k, ALL)]: notes.append(f'Not measured on this PC: {", ".join(gone)}.')
    if gone := [n for k, (_, n) in WHOLE.items() if not have(k, ALL)]: notes.append(f'Not known for the game alone, so it stands for everything that ran: {", ".join(gone)}.')
    o += ['', f'+/- is what chance alone may make (t-test at 95 %). Only **{what}** decides, as it was chosen for that: of this many lines one or the other differs by chance.' + ' **The game** is what it used by itself, as Windows counts it: for the card that is less than what nvidia-smi says of the whole PC, unless it is at its limit, as nvidia-smi counts short pauses too. **Whole PC** has Windows and every other program in it.']
    if lost: o += ['', '**Thrown away**', '', *('- ' + cell(re.sub(r'[A-Za-z]:[\\/]\S+', '(path)', l)) for l in lost)]
    if pc:
        sheet = system.facts(); o += ['', '**The PC**', '', system.table(sheet)]; now = next((v for k, v in sheet if k == 'Graphics driver'), '')
        if first['driver'] and first['driver'] not in now: notes.append(f'The runs had the driver {first["driver"]}, the PC has another one now.')
    if notes: o += ['', '**Please note**', '', *(f'- {n}' for n in notes)]
    return o


def unfit(text):
    """[(line, what is wrong)] of a report that is to be published."""
    me = [x for x in (os.environ.get('USERNAME'), os.environ.get('COMPUTERNAME')) if x and len(x) > 2]; out = []
    wrong = [(r'(?<![A-Za-z])[A-Za-z]:\\+(?!\.\.\.)[^\s`|]+|\\\\[\w.-]+\\\w+|(?<![\w/.])/(?:home|Users)/\w+', 'a path of this PC'), (r'(?:ghp|gho|ghs|ghu|github_pat)_\w{10,}|(?i:bearer)\s+\w{16,}', 'a key'), (r'\bGPU-[0-9a-f]{8}-[0-9a-f-]+', 'the serial number of a card'), (r'[\w.+-]+@[\w-]+\.[a-z]{2,}', 'an address of mail'),
             (r'\{\{.*?\}\}|<[A-Z][A-Z ]+>', 'a place nobody filled in'), (r'(?i)\b(?!tequila(?:-native)?\.exe|python\.exe|cargo\.exe)[\w-]+\.exe\b', 'the name of another program'), *((rf'(?i)(?<![\w/@-]){re.escape(x)}(?![\w-])', 'a name of this PC or its user') for x in me)]
    for n, line in enumerate(text.splitlines(), 1): out += [(n, what) for p, what in wrong if re.search(p, line)]
    return out


def main():
    p = argparse.ArgumentParser(allow_abbrev=False, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for o in ('--of', '--title', '--out', '--check'): p.add_argument(o)
    p.add_argument('--primary', default='fps'); p.add_argument('--pc', action='store_true'); p.add_argument('runs', nargs='*')
    argv = sys.argv[1:]; at = argv.index('--') if '--' in argv else None; later = []
    if at is not None:  # argparse would swallow the `--`
        later = argv[at + 1:]; cut = next((i for i, x in enumerate(later) if x.startswith('--')), len(later)); later, argv = later[:cut], argv[:at] + later[cut:]
    a = p.parse_args(argv)
    if a.check:
        if a.runs or later: sys.exit('--check looks at a finished file, give it alone')
        if not Path(a.check).is_file(): sys.exit(f'There is no {a.check}')
        bad = unfit(tools.written(Path(a.check))); print('\n'.join(f'line {n}: {what}' for n, what in bad) or 'Nothing found that must not be published. Read it once yourself all the same.'); sys.exit(bool(bad))
    if a.primary.partition(':')[0] not in DECIDE: sys.exit(f'--primary {a.primary}: one of {", ".join(DECIDE)}, and behind a colon a part of the scene')
    if at is not None and not (a.runs and later): sys.exit('Runs are missing beside the `--`: report.py A-1 A-2 -- B-1 B-2')
    if at is None and len(a.runs) != 1: sys.exit('Give one series, or the runs of both sides with `--` between them. See report.py -h')
    if at is not None and a.of: sys.exit('--of goes with a series')
    side = lambda rs: (re.sub(r'(?:-\d{4}-\d{6})?-\d+(?:-w\d)?$', '', Path(rs[0]).stem) or rs[0], rs)
    sides, lost = ([side(a.runs), side(later)], []) if at is not None else series(a.runs[0], a.of)
    if sides[0][0] == sides[1][0]: sides = [(f'{n} {x}', r) for (n, r), x in zip(sides, 'AB')]
    text = '\n'.join(report(sides, lost, a.primary, a.title or '', a.pc)) + '\n'; print(text, end='')
    if a.out: Path(a.out).write_text(text, encoding='utf-8', newline='\n'); print(f'\nSaved to: {tools.short(a.out)}')


if __name__ == '__main__': main()
