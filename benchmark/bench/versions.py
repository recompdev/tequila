"""versions.py A B [C ...]: measure versions of Tequila against each other in turn; the first is the base.
A version is a build that is there (build-c-1a2b3c4d5), a release (v1.1.0) or another tag, a commit, HEAD, a branch, main (as GitHub has it), or a PR (pr:450).
A PR is measured as main has it once it is merged, against main without it: versions.py pr:450. Several, all against main: versions.py main pr:450 pr:451
If it conflicts with main, it is measured alone, against the commit it branches off.
What has no build yet is built cleanly; versions from before the scenes get them added. The source folder, the original and other builds stay untouched.

--scene short|medium|long|...   default short
--profile NAME                  series-s (default), series-x, ps5-pro or ps5-pro-rt, as in the launcher
--times N                       runs of each version, default 2 (4 or more for differences below 2 %)
--ini, --set, --resolution, --frame-generation, --mfg-unlocker   for every run, as in run.py
--plan                          only show what would happen; builds and starts nothing
--build-only                    build, do not measure; one version is enough then
--reviewed SHA                  the code of a PR has been read. A PR is never built without it: it is foreign code that runs on this PC.
Examples: python versions.py HEAD --build-only
          python versions.py v1.1.0 HEAD --plan
          python versions.py pr:450 --reviewed 1a2b3c4d5 --times 4"""
import argparse, os, re, shutil, subprocess, sys
from pathlib import Path
import tools
from run import MINUTES
here = Path(__file__).resolve().parent; B = tools.DATA; PLAY = B/'play'; REPO = None if {'-h', '--help'} & set(sys.argv) else tools.source()
SCENES, FLIGHT, LAST = 'native/crates/tequila-pc/src/scene/mod.rs', 'Step::Fly', 'Step::LookOn'  # what the first and the last change that the benchmark needs brought into the scenes

p = argparse.ArgumentParser(allow_abbrev=False, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument('version', nargs='+'); p.add_argument('--scene', default='short'); p.add_argument('--times', type=int, default=2); p.add_argument('--profile', default='series-s', choices=tools.PROFILES)
p.add_argument('--ini', action='append', default=[]); p.add_argument('--set', action='append', default=[]); p.add_argument('--resolution'); p.add_argument('--frame-generation'); p.add_argument('--mfg-unlocker', action='store_true')
p.add_argument('--plan', action='store_true'); p.add_argument('--build-only', action='store_true'); p.add_argument('--reviewed', action='append', default=[])
a = p.parse_args()
a.version = [re.sub(r'(?i)^(?:pr:\s*|#|https://github\.com/recompdev/tequila/pull/)(\d+)(?:/\S*)?$', r'pr:\1', tools.folder(s)) for s in a.version]  # also the address of a PR, and a build as the Tab key writes it
# What run.py would refuse is refused here, before anything is built for many minutes.
options = [x for o, vs in (('--ini', a.ini), ('--set', a.set), ('--resolution', [a.resolution]), ('--frame-generation', [a.frame_generation])) for v in vs if v for x in (o, v)] + ['--mfg-unlocker'] * a.mfg_unlocker
if a.resolution and not re.fullmatch(r'[1-9]\d{2,4}x[1-9]\d{2,4}', a.resolution): sys.exit(f'--resolution {a.resolution}: want WIDTHxHEIGHT, e.g. 2560x1440')
if not a.plan and not a.build_only: tools.pillow()  # before minutes of building, not after
tools.free(tools.given_to(options)); tools.generation(list(options)); tools.profile(a.profile)

def run(*c, env=None):  # (a password that is asked for would be waited for, unseen, for ever)
    return subprocess.run(['git', '-C', str(REPO), *c], stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding='utf-8', errors='replace', env=dict(env or os.environ, GIT_TERMINAL_PROMPT='0', GCM_INTERACTIVE='never'))
def git(*c, env=None):
    r = run(*c, env=env)
    if r.returncode: sys.exit(f'git {" ".join(c)}:\n{r.stdout}{r.stderr}')
    return r.stdout.strip()
def commit(name): r = run('rev-parse', '-q', '--verify', name + '^{commit}'); return r.stdout.strip() if not r.returncode else None
def has(c, word): return run('grep', '-q', '-F', '-e', word, c, '--', SCENES).returncode == 0
def brought(word):
    """The commit that brought a word into the scenes of this source, a merge as a whole."""
    return next(reversed(git('log', '--first-parent', f'-S{word}', '--format=%H', 'HEAD', '--', SCENES).split()), None) or sys.exit(f'{REPO}: no {word} in {SCENES}, use a checkout that contains the benchmark')


def made(tree, c, text, *parents):
    """A commit of a tree, with the date of commit c, so that the same input gives the same commit."""
    who = {f'GIT_{r}_{k}': v for r in ('AUTHOR', 'COMMITTER') for k, v in (('NAME', 'benchmark'), ('EMAIL', 'benchmark@localhost'), ('DATE', git('show', '-s', '--format=%ct', c) + ' +0000'))}
    return git('commit-tree', tree, *(x for q in parents for x in ('-p', q)), '-m', text, env=dict(os.environ, **who))


def extended(c):
    """Commit c with the scenes on top, if it is from before they were there. Only in the git database, no checkout. Same input, same commit."""
    if has(c, LAST): return c, 'its own scenes'
    # As they are now, with everything corrected in them since, where nothing else comes along: c has all of main that is in this source.
    now = git('log', '--first-parent', '-1', '--format=%H', 'HEAD', '--', 'native', 'crates'); base = main and run('merge-base', now, main).stdout.strip()
    if base and not has(base, LAST) and run('merge-base', '--is-ancestor', base, c).returncode == 0:
        r = run('merge-tree', '--write-tree', '--name-only', '--no-messages', c, now)
        if not r.returncode: return made(r.stdout.split()[0], c, f'{c[:9]} with the scenes of {now[:9]}', c), f'scenes of {now[:9]}'
    last = brought(LAST); first = git('rev-parse', (last if has(c, FLIGHT) else brought(FLIGHT)) + '^1')
    r = run('merge-tree', '--write-tree', '--name-only', '--no-messages', f'--merge-base={first}', c, last)
    if r.returncode: sys.exit(f'{c[:9]}: changes the same places as the scenes do, needs merging by hand:\n' + '\n'.join(sorted(set(r.stdout.split()[1:]))))
    return made(r.stdout.split()[0], c, f'{c[:9]} with the scenes of {last[:9]}', c), f'scenes of {last[:9]}'

def merged(c, main):
    """(commit, []) of main with c merged into it, only in the git database; (None, the files in conflict) if that needs a hand. Same input, same commit."""
    if git('merge-base', main, c) == main: return c, []
    r = run('merge-tree', '--write-tree', '--name-only', '--no-messages', main, c)
    if r.returncode: return None, sorted(set(r.stdout.split()[1:]))
    return made(r.stdout.split()[0], c, f'{c[:9]} merged into {main[:9]}', main, c), []


def built(name, c, note, head=None):
    """The entry of a commit: its folder, and whether it still has to be built."""
    try: x, ext = extended(c)
    except SystemExit as e: sys.exit(f'{note}: {e}')
    short = git('rev-parse', '--short=9', x); folder = f'build-{name}-{short}'
    return dict(name=name, folder=folder, commit=x, label=f'{name}-{(head or c)[:9]}', note=f'{note}, {ext}', todo=not (B/folder/'origin.txt').exists())

if a.times < 1: p.error('--times: at least 1')
built_from = re.compile(r'(?:native|crates|apps|shaders|third-party|\.cargo)/|Cargo|rust-toolchain')  # the files a build consists of
# `main` and the PRs are those of the original, also in a clone of an own fork, where `origin` is that and has neither.
remotes = {k.split('.')[1]: v for k, v in (l.split(' ', 1) for l in run('config', '--get-regexp', r'^remote\.[^.]+\.url$').stdout.splitlines() if ' ' in l)}
HOME = next((r for r, url in remotes.items() if re.search(r'[:/]recompdev/tequila(?:\.git)?/?$', url)), 'origin')
if HOME != 'origin': print(f'main and pull requests are those of the remote {HOME} ({remotes[HOME]})')
if any(not s.startswith('build-') for s in a.version):
    if run('rev-parse', '--is-shallow-repository').stdout.strip() == 'true': sys.exit(f'{REPO} was cloned without its history, which is needed here. Get it with\n  git fetch --unshallow')
    if tuple(map(int, re.findall(r'\d+', run('--version').stdout)[:2])) < (2, 40): sys.exit('Git 2.40 or newer is needed (https://git-scm.com)')
    if (r := run('fetch', '-q', HOME, '--tags')).returncode: print(f'Nothing new could be fetched, what is here already is used:\n  {(r.stderr.strip().splitlines() or ["git said nothing"])[-1]}')
if len(a.version) == 1 and not a.build_only and not a.version[0].startswith('pr:'): sys.exit('One version alone is no comparison (only a PR brings its own base).')
main = commit(f'refs/remotes/{HOME}/main')
if not main and any(s == 'main' or s.startswith('pr:') for s in a.version): sys.exit(f'{REPO} has no {HOME}/main to measure against. Get it with\n  git fetch {HOME} main:refs/remotes/{HOME}/main')
def known(s):
    """The commit of a name: a release or another tag, a branch here or of a remote, a commit."""
    return main if s == 'main' else commit(s) if re.fullmatch(r'HEAD|refs/\S+|v\d[\w.-]*|[0-9a-f]{7,40}', s) else commit(f'refs/heads/{s}') or commit(f'refs/remotes/{s}') or commit(f'refs/tags/{s}')
todo = []
for s in a.version:
    if s == f'{HOME}/main': s = 'main'
    if s.startswith('build-') and ((B/s).exists() or not known(s)):
        if not (B/s/'tequila.exe').exists(): sys.exit(f'{B/s} does not exist. Available: ' + ', '.join(sorted(q.name for q in B.glob('build-*'))))
        whose = re.search(r'commit (\w+)', tools.written(B/s/'origin.txt')) if (B/s/'origin.txt').exists() else None; todo.append(dict(name=s[6:], folder=s, note='existing build', commit=whose[1] if whose else s, todo=False)); continue
    if m := re.fullmatch(r'pr:(\d+)', s):
        n = m[1]; ref = f'refs/bench/pr-{n}'; r = run('fetch', '-q', HOME, f'+refs/pull/{n}/head:{ref}'); head = commit(ref)
        if r.returncode: sys.exit(f'PR {n} could not be fetched: {(r.stderr.strip().splitlines() or ["git said nothing"])[-1]}')
        base = git('merge-base', main, head); diff = f'{base}..{head}'
        if head == base: sys.exit(f'PR {n} is in main already; give it as a commit.')
        files = git('diff', '--name-only', diff).splitlines()
        if not any(built_from.match(f) and not f.endswith('.md') for f in files): sys.exit(f'PR {n} changes nothing the game is built from ({", ".join(sorted({f.split("/")[0] for f in files})[:6])}): there is nothing to measure.')
        if not any(f.startswith('native/') for f in files): print(f'NOTE: PR {n} changes nothing in native/, only code it may share. It may make no difference here: this benchmark plays the Native engine.')
        x, conflicts = merged(head, main)
        if not x and len(a.version) > 1: sys.exit(f'PR {n} conflicts with main in {", ".join(conflicts)}. Its author has to bring it up to date. Alone (versions.py pr:{n}) it can be measured against the commit it branches off, if the scenes fit there.')
        if not x:
            try: extended(head), extended(base)
            except SystemExit: sys.exit(f'PR {n} cannot be measured: it conflicts with main in {", ".join(conflicts)}, and the scenes do not fit the commit it branches off. Its author has to merge main into it.')
            print(f'NOTE: PR {n} conflicts with main in {", ".join(conflicts)}: it is measured as it is, against the commit it branches off.')
        if len(a.version) == 1: todo.append(built('main', main, 'main') if x else built('base', base, f'base of PR {n}'))
        e = built(f'pr{n}', x or head, f'PR {n}' + (' merged into main' if x and x != head else ''), head); todo.append(e)
        ok = any(len(g) >= 7 and head.startswith(g.lower()) for g in a.reviewed)
        print(f'PR {n} at {head[:9]}, against {base[:9]}:\n{git("diff", "--stat=110", diff)}')
        risky = [f for f in files if re.search(r'(^|/)(build\.rs|prebuild\.rs|Cargo\.(toml|lock)|rust-toolchain\S*)$|\.cargo/|\.(ps1|bat|cmd|sh|py|dll|exe|lib)$', f)]
        if risky: print('Runs while building, or brings foreign parts. Read these with special care:\n  ' + '\n  '.join(risky))
        if e['todo'] and not ok: e['stop'] = f'PR {n} has not been reviewed. Read it: git -C {REPO.as_posix()} diff {base[:9]} {head[:9]}\nThen call again with --reviewed {head[:9]}. If the PR changes, it has to be reviewed again.'
        continue
    c = known(s)
    if not c: sys.exit(f'{s}: no build, release, commit or PR (pr:NUMBER). Newest releases: ' + ', '.join(git('tag', '--sort=-creatordate').split()[:4]))
    e = built(s if s == 'main' or re.fullmatch(r'v\d[\w.-]*', s) else 'c', c, git('show', '-s', '--format=%h %s', c)); todo.append(e)
    if e['name'] == 'c' and not re.fullmatch(r'HEAD|[0-9a-f]{7,40}', s): e['name'] = re.sub(r'[^\w.-]+', '-', s).strip('.-')[:tools.LONG].strip('.-') or 'c'  # a branch is called by its name
    if s == 'main' and (mine := commit('refs/heads/main')) and git('merge-base', mine, main) != mine: print(f'NOTE: main is the one of {HOME}. Your own main has commits that are not in it; refs/heads/main measures those.')
    if c == commit('HEAD') and (open_ := [l[3:] for l in run('status', '--porcelain', '--untracked-files=normal').stdout.splitlines() if built_from.match(l[3:].strip('"'))]): print(f'NOTE: {len(open_)} changed files are not committed and so not in this build: {", ".join(open_[:3])}{" ..." if len(open_) > 3 else ""}')
if len({e['commit'] for e in todo}) != len(todo): sys.exit('The same version twice: ' + ', '.join(f"{e['folder']} ({e['commit'][:9]})" for e in todo))
if not (here/'scenes'/a.scene/'scene.txt').exists(): sys.exit(f'There is no scene {a.scene}')
print('\nPlan:')
for e in todo: print(f"  {e['folder']}: {'will be built' if e['todo'] else 'is there'} ({e['note']})")
print(f'  {"build only" if a.build_only else f"measure {a.scene}, {a.times} runs each, in turn; run.py plays one warm-up first where a build needs it"}', flush=True)
new = [e for e in todo if e['todo']]; need = 10 + 6 * len(new); at = next(q for q in (B, *B.parents) if q.exists()); space = shutil.disk_usage(at).free / 2**30
cold = [e for e in todo if not (B/f"cache-{e['folder']}"/f'warm-{a.scene}').exists()]; fresh = [e for e in cold if not any((B/f"cache-{e['folder']}").glob('warm-*'))]
many = 6 * len(new) + (0 if a.build_only else 4 * len(fresh) + MINUTES.get(a.scene, 3) * (len(cold) + a.times * len(todo)))  # 4: a new build converts the shaders
print(f'  about {many} minutes' + (f', {len(new)} builds of them. Do not touch the PC while it measures' if new and not a.build_only else ''), flush=True)
if new and space < need: print(f'Only {space:.0f} GB are free on the disk of {B}, {need} are needed for {len(new)} builds and their shaders'); sys.exit(0 if a.plan else 1)
if stop := [e['stop'] for e in todo if 'stop' in e]: print('\n' + '\n'.join(stop)); sys.exit(0 if a.plan else 1)
if a.plan: sys.exit()

if busy := tools.running(): sys.exit(f'{", ".join(busy)} is running. Close it first.')
failed = []
for e in todo:
    if not e['todo']: continue
    PLAY.mkdir(parents=True, exist_ok=True); log = PLAY/f"build-log-{e['folder'][6:]}.log"; print(f"building {e['folder']} (log: {tools.short(log)})", flush=True)
    git('update-ref', f"refs/heads/bench/{e['folder'][6:]}", e['commit'])  # keeps the commit and takes it along into the fresh copy
    with open(log, 'w', encoding='utf-8') as f:
        if subprocess.run([tools.bash(), (here/'build-clean.sh').as_posix(), REPO.as_posix(), e['commit'], (B/e['folder']).as_posix(), e['label'], tools.tequila().as_posix()], stdout=f, stderr=subprocess.STDOUT).returncode:
            failed.append(e); print(f"{e['folder']}: the build failed\n" + '\n'.join(log.read_text(encoding='utf-8', errors='replace').splitlines()[-25:]), flush=True)
    git('update-ref', '-d', f"refs/heads/bench/{e['folder'][6:]}", e['commit'])  # the build is there, its origin.txt names the commit; or it failed
if a.build_only: sys.exit(bool(failed))
if failed and (todo[0] in failed or len(todo) - len(failed) < 2): sys.exit('Nothing is measured: ' + ', '.join(e['folder'] for e in failed) + ' could not be built.')
todo = [e for e in todo if e not in failed]
env = dict(os.environ, PYTHONUTF8='1')
quoted = ' '.join(f'"{x}"' if re.search(r'\s', x) else x for x in options)
code = subprocess.run([sys.executable, 'series.py', '--scene', a.scene, '--times', str(a.times), *(f"{e['name'] if [x['name'].lower() for x in todo].count(e['name'].lower()) == 1 else e['folder'][6:]}: --build {e['folder']} --profile {a.profile} {quoted}" for e in todo)], cwd=here, env=env).returncode
if failed: print('Not measured, as the build failed: ' + ', '.join(e['folder'] for e in failed))
sys.exit(code or bool(failed))
