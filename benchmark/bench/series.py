"""series.py [--scene SCENE] [--times 2] "base" "NAME: OPTIONS for run.py" ...
Several variants one after another, unattended and in turn (A B, B A, A B ...). Runs that hang are repeated. At the end each variant beside the first.
The comparison also goes to benchmark/run/series-DATE.log, and with the use of the hardware and the PC to report-DATE-NAME.md (see report.py).
Example: python series.py --scene city-rain base "perf: --ini upscaler_mode=performance" "v1: --build build-v1.0.0" """
import argparse, json, os, re, subprocess, sys, time
from pathlib import Path
import tools
here = Path(__file__).resolve().parent; os.chdir(here)
p = argparse.ArgumentParser(allow_abbrev=False, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument('--scene', default='short'); p.add_argument('--times', type=int, default=2); p.add_argument('variant', nargs='+')
a = p.parse_args(); where = ['--scene', a.scene]
if a.times < 1: sys.exit('--times: at least 1')
want = tools.variants(a.variant)
if any(x.split('=')[0] == '--scene' for _, o in want for x in o): sys.exit('--scene stands before the variants: all of them are measured in the same one')
tools.pillow()
for _, options in want: tools.free(tools.given_to(options)); tools.generation(own := list(options)); tools.profile(tools.profile_in(own))
tools.outside(); stamp = time.strftime('%m%d-%H%M%S'); stop = False; runs = {n: [] for n, _ in want}
results = tools.ROOT/'run'; results.mkdir(parents=True, exist_ok=True); play = tools.DATA/'play'; play.mkdir(parents=True, exist_ok=True); out = open(results/f'series-{stamp}.log', 'w', encoding='utf-8')
def say(text): print(text, flush=True); out.write(text + '\n'); out.flush()
def known(run):
    try: return json.loads((play/run/'result.json').read_text(encoding='utf-8'))
    except (OSError, ValueError): return {}
for i in range(1, a.times + 1):
    if stop: break
    for n, options in want if i % 2 else want[::-1]:  # there and back: what gets slower with every run, as a PC that grows warm, then favours none
        run = f'{n}-{stamp}-{i}'
        try: r = subprocess.run([sys.executable, 'run.py', run, *where, *options], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8', errors='replace', env=dict(os.environ, PYTHONUTF8='1'))
        except KeyboardInterrupt: say(f'\n{run}: broken off. What was measured before it:'); stop = True; break
        with open(play/'series.log', 'a', encoding='utf-8') as f: f.write(r.stdout)
        lines = [l for l in r.stdout.splitlines() if l.strip()]; last = next((q for q in (f'{run}-w3', f'{run}-w2', run) if (play/q).exists()), run)
        if r.returncode:
            say(f'{last}: not valid. ' + next((l for l in reversed(lines) if l.startswith('RESULT')), lines[-1] if lines else 'run.py said nothing').removeprefix('RESULT: NOT VALID. '))
            if r.returncode == 3: say('The graphics driver reported a problem: the series ends here. Restart the PC before you measure again.'); stop = True; break
            continue
        fit = known(last).get('compare', True)
        if fit: runs[n].append(last)
        say(f'{last}: done' + ('' if fit else ', but not part of the comparison') + ''.join(f'\n  {l}' for l in lines if l.startswith('WARNING') or l.startswith('Warm-up') and 'played' in l))
for n, _ in want:  # a crash is part of the result, even if the run was repeated
    for q in sorted(q for q in play.iterdir() if q.name.startswith(f'{n}-{stamp}-')):
        if (q/'invalid').exists(): say(f"{q.name}: thrown away, " + ((re.findall(r'unhandled exception .*', (q/'outer.log').read_text(encoding='utf-8', errors='replace') if (q/'outer.log').exists() else '') or [known(q.name).get('why', '').split('\n')[0] or 'broken off'])[0]))
first = want[0][0]; compared = len(want) == 1 and bool(runs[first])
for n, _ in want[1:]:
    if not (runs[first] and runs[n]): say(f'\n{first} and {n}: no valid runs of both, nothing to compare'); continue
    compared = True
    o = subprocess.run([sys.executable, 'compare.py', *runs[first], '--', *runs[n]], capture_output=True, text=True, encoding='utf-8', env=dict(os.environ, PYTHONUTF8='1'))
    say(f'\n===== A: {first}   B: {n}\n' + (o.stdout + o.stderr).rstrip())
    full = results/f'report-{stamp}-{n}.md'; o = subprocess.run([sys.executable, 'report.py', stamp, '--of', n, '--pc', '--out', str(full)], capture_output=True, text=True, encoding='utf-8', env=dict(os.environ, PYTHONUTF8='1'))
    if o.returncode: say('\nNo report with the hardware: ' + (o.stderr.strip().splitlines() or ['no reason was given'])[-1]); continue
    say('\n' + '\n'.join(l.replace('**', '') for l in o.stdout.splitlines() if re.match(r'\*\*(Result|Speed|Hardware)\b.*\S ', l)) + f'\nFull report, for a pull request: {tools.short(full)}')
say(f'\nSaved to: {tools.short(out.name)}'); sys.exit(not compared)
