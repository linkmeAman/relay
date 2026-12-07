#!/usr/bin/env python3
"""Check governance rule headings, fields, decisions, and waivers."""
import re
import sys
from pathlib import Path

PREFIXES = dict(zip((f'{n:02}' for n in range(1, 14)),
                    ('DEC', 'ARC', 'SOL', 'BE', 'PRO', 'CE', 'UIA', 'UID', 'SEC', 'TST', 'OPS', 'REL', 'WF')))
FIELDS = ('Level', 'Rule', 'Why', 'Source', 'Enforced by', 'Gate')
HEADING = re.compile(r'^### ([A-Z]+)-(\d{3}) — (\S.*)$')
FIELD = re.compile(r'^- \*\*([^*]+):\*\*\s*(.*?)\s*$')
DECISIONS = '## New decisions introduced by this file'


def visible_lines(path):
    fence = None
    for number, line in enumerate(path.read_text(encoding='utf-8').splitlines(), 1):
        marker = re.match(r'^\s{0,3}(`{3,}|~{3,})', line)
        if marker:
            token = marker.group(1)
            if fence is None:
                fence = token
            elif token[0] == fence[0] and len(token) >= len(fence):
                fence = None
            continue
        if fence is None:
            yield number, line


def check(directory):
    errors = []
    rules = {}
    files = sorted(directory.glob('[0-9][0-9]_*.md'))

    def error(path, line, message):
        errors.append(f'{path}:{line}: {message}')

    for path in files:
        prefix = PREFIXES.get(path.name[:2])
        if prefix is None and path.name != '00_README.md':
            error(path, 1, 'unknown numbered file')
        lines = list(visible_lines(path))
        decisions = None
        current = None
        expected = 1

        def finish():
            if current is None:
                return
            found = current['fields']
            for field in FIELDS:
                if field not in found or not found[field][1]:
                    error(path, current['line'], f'{field} missing or empty')
            if list(found) != list(FIELDS):
                error(path, current['line'], 'fields must appear once in order')
            for field, allowed in [('Level', {'MUST', 'MUST NOT', 'SHOULD', 'SHOULD NOT'}),
                                   ('Gate', {f'G{n}' for n in range(9)})]:
                if field in found and found[field][1] not in allowed:
                    error(path, found[field][0], f'invalid {field}')
            if 'Source' in found and not re.search(r'doc 0|ADR-|GOV', found['Source'][1]):
                error(path, found['Source'][0], 'invalid Source')
            if 'Enforced by' in found:
                entries = re.split(r'\s*;\s*', found['Enforced by'][1])  # ';' only: review questions may contain commas
                if any(not re.match(r'^(?:ci|lint|test|review|gate-review|runtime):\s*\S', entry) for entry in entries):
                    error(path, found['Enforced by'][0], 'invalid Enforced by')
            rules[current['id']] = (found.get('Level', (0, ''))[1], path, current['line'],
                                    found.get('Source', (0, ''))[1])

        for number, line in lines:
            if line.startswith('## '):
                finish()
                current = None
                if line == DECISIONS:
                    decisions = number
                continue
            if line.startswith('### '):
                finish()
                current = None
                heading = HEADING.fullmatch(line)
                if heading:
                    name, digits, _ = heading.groups()
                    rule_id = f'{name}-{digits}'
                    if path.name == '00_README.md':
                        error(path, number, 'README must not contain rule headings')
                    elif prefix and name != prefix:
                        error(path, number, f'wrong prefix: {rule_id}')
                    if int(digits) != expected:
                        error(path, number, f'non-sequential ID: {rule_id}, expected {expected:03}')
                    expected += 1
                    if rule_id in rules:
                        error(path, number, f'duplicate ID: {rule_id}')
                    current = {'id': rule_id, 'line': number, 'fields': {}}
                elif re.match(r'^###\s+[A-Za-z]+-\d', line):
                    error(path, number, 'malformed rule heading')
                continue
            field = FIELD.fullmatch(line)
            if current is not None and field and field.group(1) in FIELDS:
                name, value = field.groups()
                if name in current['fields']:
                    error(path, number, f'duplicate {name} field')
                current['fields'][name] = (number, value)
        finish()
        if path.name != '00_README.md':
            if decisions is None:
                error(path, 1, 'missing New decisions introduced by this file section')
            else:
                section = []
                for number, line in lines:
                    if number <= decisions:
                        continue
                    if line.startswith('## '):
                        break
                    section.append(line)
                text = '\n'.join(section)
                for rule_id, (_, rule_path, number, source) in rules.items():
                    if rule_path == path and 'GOV' in source and not re.search(r'(?<![\w-])' + re.escape(rule_id) + r'(?![\w-])', text):
                        error(path, number, f'{rule_id} missing from New decisions section')

    waivers = directory / 'waivers.md'
    if waivers.exists():
        for number, line in visible_lines(waivers):
            if not line.strip().startswith('|'):
                continue
            rule_id = line.strip().strip('|').split('|', 1)[0].strip()
            if not rule_id or rule_id.lower() in ('rule id', '(none)') or re.fullmatch(r'[-: ]+', rule_id):
                continue
            if rule_id not in rules:
                error(waivers, number, f'unknown waived rule ID: {rule_id}')
            elif rule_id.startswith('SEC-') and rules[rule_id][0] in ('MUST', 'MUST NOT'):
                error(waivers, number, f'SEC MUST rule may not be waived: {rule_id}')
    return errors, len(rules), len(files)


def main():
    if len(sys.argv) != 2 or not Path(sys.argv[1]).is_dir():
        print('usage: python3 check_rules_format.py <governance_dir>')
        return 1
    errors, count, files = check(Path(sys.argv[1]))
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'rules OK: {count} rules in {files} files')
    return 0


if __name__ == '__main__':
    sys.exit(main())
