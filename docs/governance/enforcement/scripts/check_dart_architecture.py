#!/usr/bin/env python3
"""Check CONTEXT §5.3 / E3 reviewer decisions (ADR-021 layer and token policy).

Source boundaries: prj-docs/02_architecture_and_decisions.md:34-38 and
prj-docs/04_repository_structure.md:28-41. The settled contract adds the layers.
"""
import argparse
import posixpath
import re
import sys
from pathlib import Path

BANNED = {
    'get_it': 'ADR-021 requires explicit Riverpod composition, not a service locator',
    'flutter_bloc': 'ADR-021 selects flutter_riverpod for UI state',
    'bloc': 'ADR-021 selects flutter_riverpod for UI state',
    'provider': 'ADR-021 selects flutter_riverpod for UI state',
    'http': 'all networking belongs in Rust (CONTEXT §5.3)',
    'dio': 'all networking belongs in Rust (CONTEXT §5.3)',
    'web_socket_channel': 'all networking belongs in Rust (CONTEXT §5.3)',
}
NUMBER = r'(?:0[xX][0-9a-fA-F]+|(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?)'
TOKEN = re.compile(
    r'(?P<space>\s+)|(?P<comment>//[^\n]*)|(?P<block>/\*)|'
    r'''(?P<string>r?(?:"""(?:\\.|(?!""").)*"""|'''
    r"'''(?:\\.|(?!''').)*'''|'(?:\\.|[^'\\])*'|\"(?:\\.|[^\"\\])*\"))|"
    r'(?P<word>[a-zA-Z_$][\w$]*)|(?P<number>' + NUMBER + r')|(?P<symbol>\S)',
    re.DOTALL,
)
COMMENT_MARKER = re.compile(r'/\*|\*/')
LITERAL_ARGUMENT = re.compile(r'(?:\w+:)?[+-]?' + NUMBER)


def scan(source):
    # shortcut: lexical checks do not resolve aliases or interpolation; use Dart analysis for semantic checks.
    tokens, allowed = [], set()
    offset, line = 0, 1
    while offset < len(source):
        match = TOKEN.match(source, offset)
        value, kind = match.group(), match.lastgroup
        end = match.end()
        if kind == 'block':
            depth = 1
            end = len(source)
            for marker in COMMENT_MARKER.finditer(source, match.end()):
                depth += 1 if marker.group() == '/*' else -1
                if depth == 0:
                    end = marker.end()
                    break
            value = source[offset:end]
        elif kind == 'comment' and re.fullmatch(r'//\s*governance:allow[ \t]+\S.*', value):
            allowed.add(line)
        elif kind not in ('space', 'comment'):
            tokens.append((value, line, kind))
        line += value.count('\n')
        offset = end
    return tokens, allowed


def import_errors(source, uri, package):
    feature = source[1] if len(source) >= 3 and source[0] == 'features' else None
    layer = source[2] if feature and len(source) >= 4 else None
    if uri.startswith('package:'):
        imported_package, _, target = uri[8:].partition('/')
        if imported_package in BANNED:
            return [('banned-package', f'{imported_package}: {BANNED[imported_package]}')]
        if layer in ('application', 'data') and imported_package == 'flutter' and target in (
                'material.dart', 'widgets.dart', 'cupertino.dart'):
            return [('non-ui-flutter', f'{layer} must not import Flutter widget libraries')]
        if imported_package != package:
            return []
    elif ':' in uri:
        return []
    else:
        target = posixpath.join(*source[:-1], uri)
    target = tuple(posixpath.normpath(target).split('/'))
    target_feature = target[1] if len(target) >= 3 and target[0] == 'features' else None
    target_layer = target[2] if target_feature and len(target) >= 4 else None
    errors = []
    if layer == 'presentation':
        if target_layer == 'data':
            errors.append(('presentation-data', 'presentation must not import data'))
        if target[0] in ('bridge', 'services'):
            errors.append((f'presentation-{target[0]}', f'presentation must not import {target[0]}/'))
    if layer in ('application', 'data') and target_layer == 'presentation':
        errors.append(('non-ui-presentation', f'{layer} must not import presentation'))
    if feature and target_feature and feature != target_feature:
        errors.append(('cross-feature', f'feature {feature} must not import feature {target_feature}'))
    if source[0] in ('core', 'services') and target[0] in ('features', 'app'):
        errors.append((f'{source[0]}-dependency', f'{source[0]}/ must not import {target[0]}/'))
    if target[0] == 'bridge' and not (layer == 'data' or source == ('main.dart',) or source[0] == 'app'):
        errors.append(('bridge-boundary', 'only feature data/, main.dart, and app/ may import bridge/'))
    return errors


def numeric_insets(values, start):
    depth, argument = 0, []
    for value in values[start:]:
        if depth == 0 and value in (',', ')'):
            if LITERAL_ARGUMENT.fullmatch(''.join(argument)):
                return True
            if value == ')':
                return False
            argument = []
            continue
        if value in ('(', '[', '{'):
            depth += 1
        elif value in (')', ']', '}'):
            depth -= 1
        argument.append(value)
    return False


def check(directory, package='relay_mobile'):
    errors, count = [], 0
    for path in sorted(directory.rglob('*.dart')):
        source = path.relative_to(directory).parts
        if source[:2] == ('bridge', 'generated') or path.name.endswith(('.g.dart', '.freezed.dart')):
            continue
        count += 1
        tokens, allowed = scan(path.read_text(encoding='utf-8'))
        values = [value for value, _, _ in tokens]

        def error(line, rule, message):
            errors.append(f'{path}:{line}: {rule}: {message}')

        directive_line = None
        for index, (value, line, kind) in enumerate(tokens):
            if kind == 'word' and value in ('import', 'export'):
                directive_line = line
            elif value == ';':
                directive_line = None
            elif directive_line is not None and kind == 'string':
                uri = value.removeprefix('r')[1:-1]
                for rule, message in import_errors(source, uri, package):
                    error(directive_line, rule, f'{message}: {uri}')

            if source[:2] == ('core', 'ui') or line in allowed or kind != 'word':
                continue
            following = values[index + 1:index + 5]
            raw = (value == 'Colors' and following[:1] == ['.'] or
                   value == 'TextStyle' and following[:1] == ['('] or
                   value == 'Color' and following[:1] == ['('] and
                   len(following) > 1 and following[1].lower().startswith('0x'))
            if value == 'EdgeInsets' and len(following) == 4 and following[0] == '.' and following[2] == '(':
                raw = following[1] in ('all', 'symmetric', 'only', 'fromLTRB') and numeric_insets(values, index + 4)
            if raw:
                error(line, 'design-token', f'{value} literal must use core/ui/ tokens or a same-line '
                      '// governance:allow <reason>')
    return errors, count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path, help='apps/mobile/lib directory')
    parser.add_argument('--package', default='relay_mobile', help='local Dart package name')
    args = parser.parse_args()
    if not args.directory.is_dir():
        parser.error(f'not a directory: {args.directory}')
    try:
        errors, count = check(args.directory, args.package)
    except (OSError, UnicodeError) as exc:
        print(f'{args.directory}:1: read-error: {exc}')
        return 1
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'dart architecture OK: {count} files checked')
    return 0


if __name__ == '__main__':
    sys.exit(main())
