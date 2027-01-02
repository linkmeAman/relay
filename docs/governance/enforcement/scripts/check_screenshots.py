#!/usr/bin/env python3
"""Keep docs/screenshots/README.md, the gallery of the app's pages, complete.

The pictures are the whole-screen golden baselines, which Mobile CI compares with the
real app, so the gallery can't show an old design. This script lists them all and fails
when a page of a feature has no picture, in light and dark.
Rules: UIA-040, UID-040.

Usage: check_screenshots.py           fails when the gallery is out of date
       check_screenshots.py --write   writes the gallery
"""
import argparse
import html
import re
import sys
from pathlib import Path
from urllib.parse import quote

GALLERY = 'docs/screenshots/README.md'
FEATURES = 'apps/mobile/test/features'
PAGES = 'apps/mobile/lib/features'
SCREENS = 'presentation/goldens/screens'
SIZE = '392x800'
# Order and title of the sections; a feature that is not named here comes last.
SECTIONS = (
    ('auth', 'Sign-up and sign-in', ''),
    ('chat', 'Chats', ''),
    ('campfire', 'Campfire puzzles', ''),
    ('reminders', 'Reminders', ''),
    ('profile', 'You', ''),
    ('settings', 'Settings and looks', ''),
    ('devices', 'Devices', ''),
    ('taste', 'Memes', 'Switched off in public releases.'),
)
# A page `x_screen.dart` needs the picture `x`; these have another name for it.
PICTURES = {
    'campfire': 'campfire_board',
    'introduction': 'memes_introduction',
    'look': 'fresh_look',
    'report_sent': 'report_sent_blocked',
    'taste_deck': 'memes_deck',
    'taste_hub': 'memes_newcomer',
    'taste_join': 'memes_join_about',
    'taste_profile': 'memes_profile',
    'taste_settings': 'memes_settings',
    'your_taste': 'memes_yours',
}
# Pages without a picture, and why.
WITHOUT = {
    'licenses': 'the version and the packages would change it with every update of them',
}
LOOKS = ('fresh', 'sunset', 'pop')
# What the golden tests write into the file names of their pictures.
PLACEHOLDERS = {
    '${theme}': '(light|dark)',
    '${view.label}': r'\d+x\d+(_\w+)?',
    '${look.name}': f'({"|".join(LOOKS)})',
}
HEAD = '''# Pictures of the app

The pages of the Relay app, for reference, without the start and start-up error pages and the
list of licences. All names, messages and addresses are made up.

These are the golden baselines of the page tests: Mobile CI compares them with the real app, so
a picture here always shows the current design. Other sizes, large text and the open keyboard are
in the same folders.

This file is generated. After a change of the design run, from the repository root:

```sh
(cd apps/mobile && bash tool/linux-goldens.sh)
python3 docs/governance/enforcement/scripts/check_screenshots.py --write
```
'''


def title(name):
    return name.replace('_', ' ').capitalize()


def table(pictures):
    """Rows of four pictures; each one is a (title, path) pair."""
    lines = ['<table>']
    for i in range(0, len(pictures), 4):
        lines.append('<tr>')
        for words, path in pictures[i:i + 4]:
            words = html.escape(words)
            lines.append(f'<td align="center"><img src="../../{quote(path)}" width="180" '
                         f'alt="{words}"><br>{words}</td>')
        lines.append('</tr>')
    return lines + ['</table>', '']


def gallery(root):
    base = root / FEATURES
    found = {p.name for p in base.glob('*') if (p / SCREENS).is_dir()}
    known = [s for s in SECTIONS if s[0] in found]
    rest = [(f, title(f), '') for f in sorted(found - {s[0] for s in SECTIONS})]
    lines = [HEAD]
    for feature, heading, note in known + rest:
        light, dark, looks = {}, {}, {}
        for path in sorted((base / feature / SCREENS).glob(f'*_{SIZE}.png')):
            name = path.name[:-len(f'_{SIZE}.png')]
            link = path.relative_to(root).as_posix()
            match = re.fullmatch(r'(light|dark)_(.+)', name)
            if match:
                (light if match[1] == 'light' else dark)[match[2]] = link
            else:
                looks[name] = link
        pictures = [(title(n), p) for n, p in looks.items()]
        for name in sorted(light.keys() | dark.keys()):
            for words, side in (('light', light), ('dark', dark)):
                if name in side:
                    pictures.append((f'{title(name)}, {words}', side[name]))
        if pictures:
            lines += [f'## {heading}', '']
            lines += [note, ''] if note else []
            lines += table(pictures)
    return '\n'.join(lines).rstrip('\n') + '\n'


def compares(test, scene, picture):
    """Whether a golden test has this scene, or writes this file name with known placeholders."""
    if re.search(rf"^\s*'{re.escape(scene)}':", test, re.MULTILINE):
        return True
    for written in re.findall(r"matchesGoldenFile\(\s*'screens/([^']+)'", test):
        parts = re.split(r'(\$\{[^}]*\}|\$\w+)', written)
        # An unknown placeholder stands for itself, so it fits no picture.
        if re.fullmatch(''.join(PLACEHOLDERS.get(p, re.escape(p)) for p in parts), picture):
            return True
    return False


def missing(root):
    """What the pictures lack: whole pages, their golden test, light, dark or one of the looks."""
    problems = []
    for page in sorted((root / PAGES).glob('*/presentation/screens/*_screen.dart')):
        feature, name = page.parts[-4], page.name[:-len('_screen.dart')]
        if name in WITHOUT:
            continue
        folder, picture = root / FEATURES / feature / SCREENS, PICTURES.get(name, name)
        if not any((folder / f'{start}{picture}_{SIZE}.png').is_file() for start in ('light_', '')):
            problems.append(f'{page.relative_to(root)} has no picture {picture}')
    for path in sorted((root / FEATURES).glob(f'*/{SCREENS}/*.png')):
        scene = re.sub(r'^(light|dark)_|_\d+x\d+(_\w+)?\.png$', '', path.name)
        tests = path.parents[1].glob('*_test.dart')
        if not any(compares(test.read_text(encoding='utf-8'), scene, path.name) for test in tests):
            problems.append(f'{path.relative_to(root)} belongs to no golden test')
        if not path.name.endswith(f'_{SIZE}.png'):
            continue
        side, _, rest = path.name.partition('_')
        family = next((f for f in (('light', 'dark'), LOOKS) if side in f), None)
        if family is None:
            problems.append(f'{path.relative_to(root)} needs a name with light_ or dark_')
        for other in family or ():
            if not path.with_name(f'{other}_{rest}').is_file():
                problems.append(f'{path.relative_to(root)} has no {other} counterpart')
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--write', action='store_true', help='write the gallery')
    parser.add_argument('--root', type=Path, default=Path.cwd())
    args = parser.parse_args()
    target = args.root / GALLERY
    problems = missing(args.root)
    if problems:
        print('\n'.join(problems), file=sys.stderr)
        print('Add the page to the golden tests of its feature (AGENTS.md, rule 10), or name its '
              'picture or the reason for none in check_screenshots.py.', file=sys.stderr)
        return 1
    wanted = gallery(args.root)
    count = wanted.count('<img ')
    if args.write:
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(wanted, encoding='utf-8')
        print(f'{GALLERY}: {count} pictures')
        return 0
    if not target.is_file() or target.read_text(encoding='utf-8') != wanted:
        print(f'{GALLERY} is out of date. Run: python3 '
              'docs/governance/enforcement/scripts/check_screenshots.py --write', file=sys.stderr)
        return 1
    print(f'screenshots OK: {count} pictures')
    return 0


if __name__ == '__main__':
    sys.exit(main())
