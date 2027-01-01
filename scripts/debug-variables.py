#!/usr/bin/env python3
"""Lists every LARP_* and TEQUILA_* variable the game reads, for the launcher's Debug tab.

    python scripts/debug-variables.py

Writes launcher/src/debug-variables.json from the names in the source and the comments about them.
Run it before a release; the tab takes a variable that is not in the list too.
"""
import collections
import json
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'launcher', 'src', 'debug-variables.json')
NAME = r'(?:LARP|TEQUILA)_[A-Z0-9_]*[A-Z0-9]'
# Between the launcher, the game and the build: nobody sets these by hand.
INSIDE = {'TEQUILA_BUILD_ID', 'TEQUILA_CLASSIC', 'TEQUILA_HOME', 'TEQUILA_NATIVE_DIR', 'TEQUILA_NATIVE_EMBED_DIR'}
SKIP = {'target', 'tests', 'examples', 'benches', 'node_modules', 'third-party'}


def read(*path):
    with open(os.path.join(ROOT, *path), encoding='utf-8', errors='replace') as file:
        return file.read()


def sources(folder):
    for at, folders, files in os.walk(os.path.join(ROOT, folder)):
        folders[:] = sorted(f for f in folders if f not in SKIP)
        for name in sorted(files):
            if name.endswith('.rs') and 'test' not in name:
                yield os.path.join(at, name)


def shared():
    """What the native version has of the classic one's: crates by its Cargo.toml, files by `#[path]`."""
    for crate in re.findall(r'path = "\.\./(crates/[^"]+)"', read('native', 'Cargo.toml')):
        yield from sources(crate)
    for source in sources('native/crates'):
        for path in re.findall(r'^[ \t]*#\[path = "([^"]+)"\]', without_tests(read(source)), re.M):
            path = os.path.normpath(os.path.join(os.path.dirname(source), path))
            if not path.startswith(os.path.join(ROOT, 'native')):
                yield path


def without_tests(text):
    """Without the test modules, which stand at a file's end."""
    return re.split(r'^#\[cfg\(test\)\]\s*\nmod \w+ \{', text, maxsplit=1, flags=re.M)[0]


def plain(comment):
    text = re.sub(r'^[ \t]*//[/!]? ?', '', comment, flags=re.M)
    text = re.sub(r'-{3,}[^-\n]*-{3,}|-{3,}', '', text)
    return re.sub(r'\s+', ' ', text).strip()


def sentence(text, start, end):
    """The sentence around a name."""
    before = [m.end() for m in re.finditer(r'[.;:]\)?\s+(?=[`A-Z(])', text[:start])]
    after = re.search(r'[.;]\)?(?=\s|$)', text[end:])
    last = end + after.end() if after else len(text)
    first = before[-1] if before else 0
    if last - first < 50:
        first = before[-2] if len(before) > 1 else 0
    return tidy(text[first:last])


def tidy(text):
    text = re.sub(r'\[`([^`]*)`\](\([^)]*\))?', r'\1', text).replace('`', '').strip(' ;')
    if text.count('(') < text.count(')'):
        text = re.sub(r'\)(?=\W*$)', '', text)
    if text.count('(') > text.count(')'):
        text = text[1:] if text.startswith('(') else text + ')'
    return text if len(text) <= 300 else text[:297].rsplit(' ', 1)[0] + ' …'


def owned():
    """What the launcher sets itself: `is_managed_larp_env` refuses these."""
    process = read('launcher', 'src-tauri', 'src', 'process.rs')
    keys = process.split('const MANAGED_LARP_ENV_KEYS')[1].split('];')[0]
    names = set(re.findall(rf'"({NAME})"', keys))
    settings = read('crates', 'larp-game', 'src', 'settings.rs')
    owned_names = names | set(re.findall(rf'env: Some\(\s*"({NAME})"', settings))
    for included in re.findall(r'include!\("([^"]+)"\)', settings):
        extra = read('crates', 'larp-game', 'src', included)
        owned_names |= set(re.findall(rf'\bSome\(\s*"({NAME})"', extra))
    return owned_names


def main():
    engines, about, example = collections.defaultdict(set), {}, {}
    for engine, files in (('native', sources('native/crates')), ('native', shared()), ('classic', sources('crates')), ('classic', sources('apps'))):
        for source in files:
            text = without_tests(read(source))
            code = re.sub(r'^[ \t]*//.*$', '', text, flags=re.M)
            for name in re.findall(rf'"({NAME})"', code):
                engines[name].add(engine)
            for block in re.finditer(r'(?:^[ \t]*//[/!]?.*\n)+', text, re.M):
                words = plain(block[0])
                for m in re.finditer(rf'`({NAME})(?:=([^`]*))?`', words):
                    says = sentence(words, m.start(), m.end())
                    # With its value first, then the one nearest to a line and a half.
                    score = (m[2] is not None, -abs(len(says) - 140))
                    if m[1] not in about or score > about[m[1]][0]:
                        about[m[1]] = (score, says)
                    if m[2] and re.fullmatch(r'[\w.+-]+', m[2]):
                        example.setdefault(m[1], m[2])
                # Else the comment right above the code that reads it.
                below = text[block.end():block.end() + 500].split('\n\n')[0]
                for name in re.findall(rf'"({NAME})"', below):
                    first = re.split(r'(?<=[.;])\s', words, maxsplit=1)[0]
                    if name not in about and len(first) > 15:
                        about[name] = ((False, -1000), tidy(first))

    skip = owned() | INSIDE
    rows = []
    for name in sorted(set(engines) - skip):
        row = {'name': name, 'in': '+'.join(sorted(engines[name], reverse=True))}
        if name in about:
            row['about'] = about[name][1]
        if name in example:
            row['value'] = example[name]
        rows.append(row)
    with open(OUT, 'w', encoding='utf-8', newline='\n') as file:
        file.write('[\n' + ',\n'.join(json.dumps(row, ensure_ascii=False) for row in rows) + '\n]\n')
    print(f'{len(rows)} variables, {sum("about" in row for row in rows)} with a description')


if __name__ == '__main__':
    main()
