#!/usr/bin/env python3
"""Keep docs/screenshots/README.md, the gallery of the app's pages, complete.

The pictures are the whole-screen golden baselines, which Mobile CI compares with the
real app, so the gallery can't show an old design. This script lists them all.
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
HEAD = '''# Pictures of the app

Every page of the Relay app, for reference. All names, messages and addresses are made up.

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


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--write', action='store_true', help='write the gallery')
    parser.add_argument('--root', type=Path, default=Path.cwd())
    args = parser.parse_args()
    target = args.root / GALLERY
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
