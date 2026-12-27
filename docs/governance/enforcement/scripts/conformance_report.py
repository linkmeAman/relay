#!/usr/bin/env python3
"""Generate governance conformance report and code-level heuristic scan."""
import argparse
import ast
import re
import subprocess
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass
from pathlib import Path

HEADING_RE = re.compile(r'^### ([A-Z]+-\d{3}) — (\S.*)$')
FIELD_RE = re.compile(r'^- \*\*([^*]+):\*\*\s*(.*?)\s*$')
GATE_RE = re.compile(r'^G([0-8])$')
RUST_TEST_ATTR_RE = re.compile(r'^#\[(?:[a-zA-Z_]\w*::)*test\b')
RUST_FN_RE = re.compile(r'^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([a-zA-Z_]\w*)\b')
DART_TEST_RE = re.compile(r'''\b(?:test|testWidgets|group)\s*\(\s*(['"])(.*?)\1''')
SQL_WRITE_PATTERNS = (
    re.compile(r'\bINSERT\s+INTO\s+([a-z_][a-z0-9_]*)\b', re.IGNORECASE),
    re.compile(r'\bDELETE\s+FROM\s+([a-z_][a-z0-9_]*)\b', re.IGNORECASE),
    re.compile(r'\bUPDATE\s+([a-z_][a-z0-9_]*)\s+SET\b', re.IGNORECASE),
)
LOG_MACRO_NAMES = {'trace', 'debug', 'info', 'warn', 'error'}
SENSITIVE_RE = re.compile(r'\b(token|password|body|secret|key)\b', re.IGNORECASE)

# ARC-022 + CONTEXT §8 + ADR-031/ADR-034 (email_tokens and email_codes owned by auth; outbox_events owned by infrastructure/outbox) + ADR-059 (push_attempts and push_delivery_control, same owner)
TABLE_OWNERS = {
    'users': 'users',
    'devices': 'devices',
    'sessions': 'auth',
    'email_tokens': 'auth',
    'email_codes': 'auth',
    'conversations': 'conversations',
    'conversation_counters': 'conversations',
    'conversation_members': 'conversations',
    'contact_stops': 'conversations',
    'chat_reports': 'conversations',
    'messages': 'messaging',
    'user_events': 'sync',
    'user_event_counters': 'sync',
    'outbox_events': 'outbox',
    'push_attempts': 'outbox',
    'push_delivery_control': 'outbox',
}
# Postgres adapter file stems whose module owner differs from their filename stem.
POSTGRES_FILE_OWNERS = {
    'email_codes': 'auth',
    'chat_reports': 'conversations',
}
ARC019_REQUIRED = ('mod.rs', 'model.rs', 'error.rs', 'ports.rs', 'service.rs')
CE003_CRATES = ('relay-core', 'relay-network', 'relay-bridge', 'relay-protocol', 'relay-domain')
AUTOMATED_KINDS = {'ci', 'test', 'lint', 'deny'}
# Enforcement table mapping wired governance scripts (present + invoked in CI workflows)
# to the `Enforced by` tokens they satisfy.
CI_SCRIPT_ENFORCEMENT_MAP = {
    'check-protected-paths': ('prj-docs-readonly', 'bridge-codegen-check'),
    'check-sqlx-offline': ('sqlx-offline-query-check', 'sqlx-offline-check', 'sqlx-prepare-check'),
    'check-commit-messages': ('commit-lint',),
}
TEST_SCRIPT_ENFORCEMENT_MAP = {
    'check-protocol-fixtures': ('protocol-golden-fixtures',),
}
# An entry is allowed only if the call logs fixed literals or lives in a tests/ directory,
# so moving it cannot leak real data. Fields: path, macro, argument text, reason.
SEC001_VERIFIED_PROBES = (
    ('server/relay-server/src/telemetry/redact.rs', 'tracing::info', 'token = "secret-val" , "concurrent_event"',
     'Unit test purposefully logs a token field through RedactingMakeWriter to verify concurrent JSON log lines do not interleave.'),
    ('server/relay-server/tests/telemetry_redaction.rs', 'tracing::info',
     'password = password , access_token = % access_token , authorization = % format ! ( "Bearer {access_token}" ) , body = body , "telemetry_redaction_probe"',
     'Integration test purposefully logs synthetic secret-shaped fields through RedactingMakeWriter to verify redaction.'),
)


@dataclass(frozen=True)
class Rule:
    """Parsed governance rule entry."""

    rule_id: str
    title: str
    file_name: str
    line: int
    level: str
    enforced_by: tuple[str, ...]
    gate: str

    @property
    def gate_num(self) -> int:
        return int(self.gate[1:])


@dataclass(frozen=True)
class RustToken:
    """Lexical token from a Rust source file."""

    kind: str  # word, string, symbol, comment
    value: str
    line: int


def visible_lines(path: Path):
    """Yield (line_number, line_text) outside fenced markdown code blocks."""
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


def parse_rules(gov_dir: Path) -> list[Rule]:
    """Parse all governance rules from numbered markdown files."""
    rules: list[Rule] = []
    for path in sorted(gov_dir.glob('[0-9][0-9]_*.md')):
        if path.name == '00_README.md':
            continue
        current_id = None
        current_title = ''
        current_line = 0
        fields: dict[str, str] = {}

        def flush():
            if current_id is None:
                return
            level = fields.get('Level', '')
            gate = fields.get('Gate', '')
            enforced = fields.get('Enforced by', '')
            if not (level and GATE_RE.fullmatch(gate) and enforced):
                return
            tokens = tuple(t.strip() for t in re.split(r'\s*;\s*', enforced) if t.strip())
            rules.append(Rule(
                rule_id=current_id,
                title=current_title,
                file_name=path.name,
                line=current_line,
                level=level,
                enforced_by=tokens,
                gate=gate,
            ))

        for number, line in visible_lines(path):
            if line.startswith('## '):
                flush()
                current_id = None
                fields = {}
            elif line.startswith('### '):
                flush()
                current_id = None
                fields = {}
                m = HEADING_RE.fullmatch(line)
                if m:
                    current_id, current_title = m.groups()
                    current_line = number
            else:
                m = FIELD_RE.fullmatch(line)
                if current_id is not None and m:
                    fields[m.group(1)] = m.group(2)
        flush()
    return rules


def norm_name(text: str) -> str:
    """Normalize hyphens and underscores for name matching."""
    return text.strip().lower().replace('_', '-')


def strip_yaml_comment(line: str) -> str:
    """Strip unquoted YAML # comments from a line."""
    quote = None
    for i, ch in enumerate(line):
        if ch in ('"', "'") and (i == 0 or line[i - 1] != '\\'):
            if quote is None:
                quote = ch
            elif quote == ch:
                quote = None
        elif ch == '#' and quote is None and (i == 0 or line[i - 1].isspace()):
            return line[:i]
    return line


def collect_ci_evidence(root: Path) -> tuple[set[str], list[str], set[str], set[str]]:
    """Collect workflow names, normalized workflow lines, commands, and wired script test tokens."""
    ci_exact: set[str] = set()
    workflow_lines: list[str] = []
    workflows_dir = root / '.github' / 'workflows'
    if workflows_dir.is_dir():
        for wf in sorted(workflows_dir.iterdir()):
            if wf.suffix not in ('.yml', '.yaml') or not wf.is_file():
                continue
            ci_exact.add(norm_name(wf.name))
            ci_exact.add(norm_name(wf.stem))
            ci_exact.add(f'{norm_name(wf.stem)}-workflow')
            for raw in wf.read_text(encoding='utf-8', errors='replace').splitlines():
                cleaned = strip_yaml_comment(raw).strip()
                if cleaned:
                    workflow_lines.append(cleaned.lower())

    for script_dir in (root / 'scripts', root / 'docs' / 'governance' / 'enforcement' / 'scripts'):
        if not script_dir.is_dir():
            continue
        for item in sorted(script_dir.iterdir()):
            if not item.is_file() or item.name.startswith('test_'):
                continue
            ci_exact.add(norm_name(item.name))
            ci_exact.add(norm_name(item.stem))

    wired_test_tokens: set[str] = set()
    for script_stem, tokens in CI_SCRIPT_ENFORCEMENT_MAP.items():
        if script_stem in ci_exact and ci_token_exists(script_stem, set(), workflow_lines):
            ci_exact.update(tokens)
    for script_stem, tokens in TEST_SCRIPT_ENFORCEMENT_MAP.items():
        if script_stem in ci_exact and ci_token_exists(script_stem, set(), workflow_lines):
            wired_test_tokens.update(t.lower().replace('-', '_') for t in tokens)

    joined_wf = '\n'.join(workflow_lines)
    if re.search(r'\bcargo\s+sqlx\s+migrate\s+run\b', joined_wf) and '--target-version' in joined_wf:
        ci_exact.add('postgres-migration-check')
    if re.search(r'\bcargo\s+sqlx\s+prepare\b', joined_wf) and '--check' in joined_wf:
        ci_exact.update(('sqlx-offline-query-check', 'sqlx-offline-check', 'sqlx-prepare-check'))

    return ci_exact, workflow_lines, _extract_workflow_commands(workflow_lines), wired_test_tokens


def _extract_workflow_commands(workflow_lines: list[str]) -> set[str]:
    """Extract normalized multi-word command tokens present in workflow lines."""
    cmds: set[str] = set()
    joined = '\n'.join(workflow_lines)
    if re.search(r'\bcargo\s+clippy\b', joined):
        cmds.add('clippy')
    if re.search(r'\bcargo\s+fmt\b', joined):
        cmds.add('rustfmt')
    if re.search(r'\bflutter\s+analyze\b', joined):
        cmds.add('flutter-analyze')
    return cmds


def ci_token_exists(name: str, ci_exact: set[str], workflow_lines: list[str]) -> bool:
    """Return True if a ci:<name> check is present in workflows or scripts."""
    target = norm_name(name)
    if target in ci_exact:
        return True
    hyphen_pat = re.compile(r'(?<![a-z0-9-])' + re.escape(target) + r'(?![a-z0-9-])')
    space_words = re.escape(target).replace(r'\-', r'\s+')
    space_pat = re.compile(r'(?<![a-z0-9])' + space_words + r'(?![a-z0-9])')
    for line in workflow_lines:
        if hyphen_pat.search(line.replace('_', '-')):
            return True
        if space_pat.search(re.sub(r'[-_]+', ' ', line)):
            return True
    return False


def collect_lint_evidence(root: Path, wf_cmds: set[str]) -> set[str]:
    """Collect configured Rust, Cargo, cargo-deny, and Dart lint identifiers."""
    found: set[str] = set(wf_cmds)
    cargo_files = [root / 'Cargo.toml']
    for sub in ('crates', 'server', 'apps'):
        base = root / sub
        if base.is_dir():
            cargo_files.extend(sorted(base.glob('*/Cargo.toml')))
    for cargo_toml in cargo_files:
        if not cargo_toml.is_file():
            continue
        section = None
        for raw in cargo_toml.read_text(encoding='utf-8', errors='replace').splitlines():
            line = raw.split('#', 1)[0].strip()
            if not line:
                continue
            sec_m = re.fullmatch(r'\[([^\]]+)\]', line)
            if sec_m:
                section = sec_m.group(1).strip()
                if section in ('workspace.lints.clippy', 'lints.clippy'):
                    found.add('clippy')
                continue
            if section in ('workspace.lints.clippy', 'lints.clippy', 'workspace.lints.rust', 'lints.rust'):
                kv = re.match(r'^([a-zA-Z0-9_-]+)\s*=', line)
                if kv:
                    key = kv.group(1)
                    found.add(norm_name(key))
                    if section.endswith('clippy'):
                        found.add(f'clippy::{key}')
                        found.add(f'clippy::{norm_name(key)}')

    for cfg_name, token in (('rustfmt.toml', 'rustfmt'), ('clippy.toml', 'clippy')):
        if (root / cfg_name).is_file():
            found.add(token)

    for ao in (root / 'apps' / 'mobile' / 'analysis_options.yaml', root / 'analysis_options.yaml'):
        if not ao.is_file():
            continue
        for raw in ao.read_text(encoding='utf-8', errors='replace').splitlines():
            line = raw.split('#', 1)[0].strip()
            m = re.match(r'^([a-z][a-z0-9_]+)\s*:\s*true\s*$', line)
            if m:
                found.add(norm_name(m.group(1)))
            p = re.match(r'^-\s*([a-z][a-z0-9_]+)\s*$', line)
            if p:
                found.add(norm_name(p.group(1)))

    deny_toml = root / 'deny.toml'
    if deny_toml.is_file():
        for raw in deny_toml.read_text(encoding='utf-8', errors='replace').splitlines():
            line = raw.split('#', 1)[0].strip()
            sec_m = re.fullmatch(r'\[([^\]]+)\]', line)
            if sec_m:
                found.add(f'deny:{norm_name(sec_m.group(1))}')
    return found


def lint_token_exists(kind: str, name: str, lint_evidence: set[str]) -> bool:
    """Return True if a lint:<name> or deny:<name> check is configured."""
    target = norm_name(name)
    if kind == 'deny':
        return f'deny:{target}' in lint_evidence or target in lint_evidence
    return target in lint_evidence


def collect_test_evidence(root: Path) -> tuple[set[str], set[str]]:
    """Collect normalized Rust and Dart test function names and test file names."""
    fn_names: set[str] = set()
    file_names: set[str] = set()
    for sub in ('crates', 'server', 'apps'):
        base = root / sub
        if not base.is_dir():
            continue
        for path in sorted(base.rglob('*.rs')):
            if 'target' in path.parts:
                continue
            if 'tests' in path.parts:
                file_names.add(path.stem.lower().replace('-', '_'))
            has_test_attr = False
            for raw in path.read_text(encoding='utf-8', errors='replace').splitlines():
                stripped = raw.strip()
                if RUST_TEST_ATTR_RE.match(stripped):
                    has_test_attr = True
                    continue
                if has_test_attr:
                    m = RUST_FN_RE.match(stripped)
                    if m:
                        fn_names.add(m.group(1).lower())
                        has_test_attr = False
                    elif stripped and not stripped.startswith('#['):
                        has_test_attr = False

        for path in sorted(base.rglob('*_test.dart')):
            file_names.add(path.stem.lower().replace('-', '_'))
            text = path.read_text(encoding='utf-8', errors='replace')
            for m in DART_TEST_RE.finditer(text):
                fn_names.add(re.sub(r'[\s-]+', '_', m.group(2).strip().lower()))
    return fn_names, file_names


def test_token_exists(name: str, fn_names: set[str], file_names: set[str]) -> bool:
    """Return True if any test function or test file matches the normalized token."""
    target = name.strip().lower().replace('-', '_')
    return any(target in fn for fn in fn_names) or any(target in f for f in file_names)


def evaluate_rules(rules: list[Rule], root: Path) -> list[dict]:
    """Evaluate enforcement status for every parsed rule."""
    ci_exact, workflow_lines, wf_cmds, wired_test_tokens = collect_ci_evidence(root)
    lint_evidence = collect_lint_evidence(root, wf_cmds)
    test_fns, test_files = collect_test_evidence(root)
    test_files.update(wired_test_tokens)

    results = []
    for rule in rules:
        automated = []
        missing = []
        for token in rule.enforced_by:
            kind, _, val = token.partition(':')
            kind = kind.strip().lower()
            val = val.strip()
            if kind not in AUTOMATED_KINDS:
                continue
            automated.append(token)
            if kind == 'ci':
                ok = ci_token_exists(val, ci_exact, workflow_lines)
            elif kind in ('lint', 'deny'):
                ok = lint_token_exists(kind, val, lint_evidence)
            else:
                ok = test_token_exists(val, test_fns, test_files)
            if not ok:
                missing.append(token)

        if not automated:
            status = 'REVIEW-ONLY'
        elif not missing:
            status = 'ENFORCED'
        elif len(missing) < len(automated):
            status = 'PARTIAL'
        else:
            status = 'MISSING'

        results.append({
            'rule': rule,
            'status': status,
            'automated': automated,
            'missing': missing,
        })
    return results


def tokenize_rust(source: str) -> list[RustToken]:
    """Lex Rust source into tokens with line numbers, separating strings, comments, and lifetimes."""
    tokens: list[RustToken] = []
    n = len(source)
    i = 0
    line = 1
    while i < n:
        ch = source[i]
        if ch.isspace():
            if ch == '\n':
                line += 1
            i += 1
            continue
        if source.startswith('//', i):
            end = source.find('\n', i)
            if end == -1:
                end = n
            tokens.append(RustToken('comment', source[i:end], line))
            i = end
            continue
        if source.startswith('/*', i):
            start_line = line
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if source.startswith('/*', j):
                    depth += 1
                    j += 2
                elif source.startswith('*/', j):
                    depth -= 1
                    j += 2
                else:
                    if source[j] == '\n':
                        line += 1
                    j += 1
            tokens.append(RustToken('comment', source[i:j], start_line))
            i = j
            continue
        raw_m = re.match(r'b?r(#*)"', source[i:])
        if raw_m:
            start_line = line
            hashes = raw_m.group(1)
            j = i + raw_m.end()
            closing = '"' + hashes
            end = source.find(closing, j)
            if end == -1:
                end = n
            else:
                end += len(closing)
            val = source[i:end]
            line += val.count('\n')
            tokens.append(RustToken('string', val, start_line))
            i = end
            continue
        if ch == '"' or (ch == 'b' and i + 1 < n and source[i + 1] == '"'):
            start_line = line
            j = i + (2 if ch == 'b' else 1)
            while j < n:
                if source[j] == '\\':
                    if j + 1 < n and source[j + 1] == '\n':
                        line += 1
                    j += 2
                    continue
                if source[j] == '\n':
                    line += 1
                if source[j] == '"':
                    j += 1
                    break
                j += 1
            tokens.append(RustToken('string', source[i:j], start_line))
            i = j
            continue
        if ch == "'":
            char_m = re.match(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\n])'", source[i:])
            if char_m:
                tokens.append(RustToken('string', char_m.group(0), line))
                i += char_m.end()
                continue
            tokens.append(RustToken('symbol', ch, line))
            i += 1
            continue
        if ch.isalpha() or ch == '_':
            j = i + 1
            while j < n and (source[j].isalnum() or source[j] == '_'):
                j += 1
            tokens.append(RustToken('word', source[i:j], line))
            i = j
            continue
        tokens.append(RustToken('symbol', ch, line))
        i += 1
    return tokens


def scan_arc022(root: Path) -> list[str]:
    """Scan postgres adapter files for SQL writes outside their ARC-022 owning module."""
    pg_dir = root / 'server' / 'relay-server' / 'src' / 'infrastructure' / 'postgres'
    if not pg_dir.is_dir():
        return []
    findings: list[str] = []
    for path in sorted(pg_dir.glob('*.rs')):
        owner = POSTGRES_FILE_OWNERS.get(path.stem, path.stem)
        tokens = tokenize_rust(path.read_text(encoding='utf-8', errors='replace'))
        rel = path.relative_to(root).as_posix()
        for tok in tokens:
            if tok.kind != 'string':
                continue
            for pat in SQL_WRITE_PATTERNS:
                for m in pat.finditer(tok.value):
                    table = m.group(1).lower()
                    line = tok.line + tok.value[:m.start()].count('\n')
                    expected_owner = TABLE_OWNERS.get(table)
                    if expected_owner is None:
                        findings.append(f'{rel}:{line}: write to unmapped table `{table}` in `{path.name}`')
                    elif expected_owner != owner:
                        findings.append(
                            f'{rel}:{line}: table `{table}` belongs to `{expected_owner}`, written in `{path.name}`'
                        )
    return findings


def scan_arc019(root: Path) -> list[str]:
    """Check server module directories for required ARC-019 layout files."""
    modules_dir = root / 'server' / 'relay-server' / 'src' / 'modules'
    if not modules_dir.is_dir():
        return []
    findings: list[str] = []
    for entry in sorted(modules_dir.iterdir()):
        if not entry.is_dir():
            continue
        rel = entry.relative_to(root).as_posix()
        for req in ARC019_REQUIRED:
            if not (entry / req).is_file():
                findings.append(f'{rel}:1: missing `{req}` required by ARC-019')
    return findings


def _scan_ce003_file(path: Path, root: Path) -> list[str]:
    """Scan one Rust source file for unwrap/expect/panic! outside #[cfg(test)] blocks."""
    tokens = [t for t in tokenize_rust(path.read_text(encoding='utf-8', errors='replace'))
              if t.kind not in ('comment', 'string')]
    findings: list[str] = []
    rel = path.relative_to(root).as_posix()
    brace_depth = 0
    cfg_test_depths: list[int] = []
    pending_cfg_test = False

    i = 0
    count = len(tokens)
    while i < count:
        tok = tokens[i]
        if tok.kind == 'symbol' and tok.value == '#' and i + 1 < count and tokens[i + 1].value == '[':
            attr_words = []
            j = i + 2
            bracket_depth = 1
            while j < count and bracket_depth > 0:
                if tokens[j].value == '[':
                    bracket_depth += 1
                elif tokens[j].value == ']':
                    bracket_depth -= 1
                else:
                    attr_words.append(tokens[j].value)
                j += 1
            if attr_words == ['cfg', '(', 'test', ')']:
                pending_cfg_test = True
            i = j
            continue

        if tok.value == '{':
            brace_depth += 1
            if pending_cfg_test:
                cfg_test_depths.append(brace_depth)
                pending_cfg_test = False
            i += 1
            continue
        if tok.value == '}':
            if cfg_test_depths and brace_depth == cfg_test_depths[-1]:
                cfg_test_depths.pop()
            brace_depth = max(0, brace_depth - 1)
            i += 1
            continue
        if tok.value == ';' and pending_cfg_test:
            pending_cfg_test = False

        if not cfg_test_depths:
            if (tok.value == '.' and i + 2 < count and tokens[i + 1].kind == 'word'
                    and tokens[i + 1].value in ('unwrap', 'expect') and tokens[i + 2].value == '('):
                findings.append(f'{rel}:{tokens[i + 1].line}: `.{tokens[i + 1].value}()` in production code')
            elif (tok.kind == 'word' and tok.value == 'panic' and i + 2 < count
                  and tokens[i + 1].value == '!' and tokens[i + 2].value in ('(', '[', '{')):
                findings.append(f'{rel}:{tok.line}: `panic!` in production code')
        i += 1
    return findings


def _test_module_files(paths: list[Path]) -> set[Path]:
    """Find external modules guarded by test and their external descendants."""
    edges: dict[Path, list[tuple[Path, bool]]] = {}
    for path in paths:
        tokens = [t for t in tokenize_rust(path.read_text(encoding='utf-8', errors='replace'))
                  if t.kind != 'comment']
        values = [t.value for t in tokens]
        directory = path.parent if path.name in ('lib.rs', 'main.rs', 'mod.rs') else path.parent / path.stem
        edges[path] = []

        def requires_test(expr: list[str]) -> bool:
            if expr == ['test']:
                return True
            if len(expr) < 3 or expr[:2] != ['all', '('] or expr[-1] != ')':
                return False
            depth = 0
            start = 2
            for i in range(2, len(expr) - 1):
                if expr[i] == '(':
                    depth += 1
                elif expr[i] == ')':
                    depth -= 1
                elif expr[i] == ',' and depth == 0:
                    if requires_test(expr[start:i]):
                        return True
                    start = i + 1
            return requires_test(expr[start:-1])

        def walk(start: int, module_dir: Path, attr_dir: Path, inherited_test: bool) -> int:
            i = start
            attrs: list[list[str]] = []
            while i < len(values):
                if values[i] == '}':
                    return i + 1
                if values[i:i + 2] == ['#', '[']:
                    j, depth = i + 2, 1
                    while j < len(values) and depth:
                        depth += (values[j] == '[') - (values[j] == ']')
                        j += 1
                    attrs.append(values[i + 2:j - 1])
                    i = j
                    continue
                if values[i] == 'pub':
                    i += 1
                    if i < len(values) and values[i] == '(':
                        while i < len(values) and values[i] != ')':
                            i += 1
                        i += 1
                    continue
                if values[i] == 'mod' and i + 2 < len(values) and tokens[i + 1].kind == 'word':
                    name, end = values[i + 1], values[i + 2]
                    test = inherited_test or any(
                        len(a) >= 3 and a[:2] == ['cfg', '('] and a[-1] == ')'
                        and requires_test(a[2:-1]) for a in attrs
                    )
                    override = next((a[2] for a in attrs if len(a) == 3 and a[:2] == ['path', '=']), None)
                    if end == ';':
                        if override is not None:
                            try:
                                raw = re.fullmatch(r'r(\#*)"(.*)"\1', override, re.DOTALL)
                                target = attr_dir / (raw.group(2) if raw else ast.literal_eval(override))
                            except (ValueError, SyntaxError, TypeError):
                                target = None
                            candidates = [target] if target is not None else []
                        else:
                            candidates = [module_dir / (name + '.rs'), module_dir / name / 'mod.rs']
                        edges[path].extend((target.resolve(), test) for target in candidates if target.is_file())
                        i += 3
                        attrs = []
                        continue
                    if end == '{':
                        i = walk(i + 3, module_dir / name, module_dir / name, test)
                        attrs = []
                        continue
                if values[i] == '{':
                    i = walk(i + 1, module_dir, attr_dir, inherited_test)
                else:
                    i += 1
                attrs = []
            return i

        walk(0, directory, path.parent, False)

    test_files = {target for declarations in edges.values() for target, test in declarations if test}
    pending = list(test_files)
    while pending:
        for target, _ in edges.get(pending.pop(), []):
            if target not in test_files:
                test_files.add(target)
                pending.append(target)
    # A file also reached through a production declaration must still be scanned.
    pending = [path for path in paths if path not in test_files]
    visited = set(pending)
    while pending:
        for target, test in edges.get(pending.pop(), []):
            if not test:
                test_files.discard(target)
                if target not in visited:
                    visited.add(target)
                    pending.append(target)
    return test_files


def scan_ce003(root: Path) -> list[str]:
    """Scan specified client/shared crates for unwrap/expect/panic! outside tests."""
    root = root.resolve()
    findings: list[str] = []
    for crate in CE003_CRATES:
        src_dir = root / 'crates' / crate / 'src'
        if not src_dir.is_dir():
            continue
        paths = sorted(path.resolve() for path in src_dir.rglob('*.rs'))
        test_files = _test_module_files(paths)
        for path in paths:
            if path.name == 'frb_generated.rs' or path in test_files:
                continue
            findings.extend(_scan_ce003_file(path, root))
    return findings


def scan_sec001(
    root: Path,
    verified_probes: list[str] | None = None,
    stale_errors: list[str] | None = None,
) -> list[str]:
    """Heuristically scan tracing/log macro calls mentioning sensitive keywords."""
    probe_map = {(f, ' '.join(args.split())): (macro, reason) for f, macro, args, reason in SEC001_VERIFIED_PROBES}
    matched: set[tuple[str, str]] = set()
    findings: list[str] = []
    for sub in ('crates', 'server', 'apps'):
        base = root / sub
        if not base.is_dir():
            continue
        for path in sorted(base.rglob('*.rs')):
            if 'target' in path.parts or path.name == 'frb_generated.rs':
                continue
            text = path.read_text(encoding='utf-8', errors='replace')
            tokens = [t for t in tokenize_rust(text) if t.kind != 'comment']
            rel = path.relative_to(root).as_posix()
            file_calls: list[tuple[int, str, str, str, str]] = []
            i = 0
            n = len(tokens)
            while i < n:
                tok = tokens[i]
                if (tok.kind == 'word' and tok.value in LOG_MACRO_NAMES
                        and i + 2 < n and tokens[i + 1].value == '!' and tokens[i + 2].value in ('(', '[', '{')):
                    # Verify prefix is unqualified, tracing::, or log::
                    prefix_ok = True
                    if i >= 2 and tokens[i - 1].value == ':' and tokens[i - 2].value == ':':
                        if i >= 3 and tokens[i - 3].kind == 'word' and tokens[i - 3].value not in ('tracing', 'log'):
                            prefix_ok = False
                    if prefix_ok:
                        macro_path = tok.value
                        if i >= 3 and tokens[i - 1].value == tokens[i - 2].value == ':' and tokens[i - 3].kind == 'word':
                            macro_path = f'{tokens[i - 3].value}::{tok.value}'
                        open_ch = tokens[i + 2].value
                        close_ch = {'(': ')', '[': ']', '{': '}'}[open_ch]
                        depth = 1
                        j = i + 3
                        arg_parts = []
                        while j < n and depth > 0:
                            val = tokens[j].value
                            if val == open_ch:
                                depth += 1
                            elif val == close_ch:
                                depth -= 1
                            if depth > 0:
                                arg_parts.append(val)
                            j += 1
                        arg_text = ' '.join(arg_parts)
                        m = SENSITIVE_RE.search(arg_text)
                        if m:
                            file_calls.append((tok.line, tok.value, macro_path, m.group(1).lower(), ' '.join(arg_text.split())))
                        i = j
                        continue
                i += 1
            arg_counts = Counter(norm_arg for *_, norm_arg in file_calls)
            for line, macro_name, macro_path, keyword, norm_arg in file_calls:
                expected_macro, reason = probe_map.get((rel, norm_arg), (None, None))
                if macro_path == expected_macro and arg_counts[norm_arg] == 1:
                    matched.add((rel, norm_arg))
                    if verified_probes is not None:
                        verified_probes.append(
                            f'`{rel}:{line}` (`{macro_name}!` mentions `{keyword}`) — {reason}'
                        )
                else:
                    findings.append(
                        f'{rel}:{line}: `{macro_name}!` arguments mention `{keyword}`'
                    )
    if stale_errors is not None:
        server_exists = (root / 'server' / 'relay-server' / 'Cargo.toml').is_file()
        for f, _, expected, _ in SEC001_VERIFIED_PROBES:
            expected_norm = ' '.join(expected.split())
            if (server_exists or (root / f).is_file()) and (f, expected_norm) not in matched:
                stale_errors.append(f'stale SEC-001 probe entry: `{f}` (`{expected_norm}`)')
    return findings


def scan_protected_diff(root: Path, base_ref: str) -> tuple[list[str], str | None]:
    """Check git diff vs base_ref for changes to prj-docs/ or generated bridge files."""
    inside = subprocess.run(
        ['git', '-C', str(root), 'rev-parse', '--is-inside-work-tree'],
        capture_output=True,
        text=True,
    )
    if inside.returncode != 0:
        return [], 'not a git repository'
    res = subprocess.run(
        ['git', '-C', str(root), 'diff', '--name-only', f'{base_ref}...HEAD'],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        first_line = ((res.stderr or res.stdout).strip().splitlines() or [f'git diff exited {res.returncode}'])[0]
        return [], first_line
    findings: list[str] = []
    for rel in sorted(line.strip() for line in res.stdout.splitlines() if line.strip()):
        if rel.startswith('prj-docs/'):
            findings.append(f'{rel}:1: `prj-docs/` modified vs `{base_ref}` (WF-031/WF-033)')
        elif rel.startswith('apps/mobile/lib/bridge/generated/') or rel == 'crates/relay-bridge/src/frb_generated.rs':
            findings.append(
                f'{rel}:1: generated bridge file changed vs `{base_ref}` — verify codegen-only (ARC-038/WF-026)'
            )
    return findings, None


def render_report(
    evaluated: list[dict],
    current_gate: str,
    base_ref: str,
    scans: dict[str, list[str]],
    git_note: str | None,
    verified_probes: list[str] | None = None,
) -> str:
    """Render docs/governance/CONFORMANCE.md markdown content."""
    gate_num = int(current_gate[1:])
    lines = [
        '# Governance Conformance Report',
        '',
        '> Generated file — do not edit by hand.',
        '> Regenerate: `python3 docs/governance/enforcement/scripts/conformance_report.py`',
        '',
        f'- **Current gate:** `{current_gate}` (rules with `Gate > {current_gate}` are reported as deferred and not counted as gaps)',
        f'- **Protected-path diff base:** `{base_ref}`',
        f'- **Total rules scanned:** {len(evaluated)}',
        '',
        '## Summary by file and status',
        '',
        f'| File | Active (<= {current_gate}) | ENFORCED | PARTIAL | MISSING | REVIEW-ONLY | Future (> {current_gate}) | Total |',
        '|---|---:|---:|---:|---:|---:|---:|---:|',
    ]

    by_file: dict[str, list[dict]] = defaultdict(list)
    for item in evaluated:
        by_file[item['rule'].file_name].append(item)

    totals = Counter()
    for fname in sorted(by_file):
        items = by_file[fname]
        active = [it for it in items if it['rule'].gate_num <= gate_num]
        future = len(items) - len(active)
        counts = Counter(it['status'] for it in active)
        row = (
            len(active),
            counts['ENFORCED'],
            counts['PARTIAL'],
            counts['MISSING'],
            counts['REVIEW-ONLY'],
            future,
            len(items),
        )
        for k, v in zip(('active', 'ENFORCED', 'PARTIAL', 'MISSING', 'REVIEW-ONLY', 'future', 'total'), row):
            totals[k] += v
        lines.append(
            f'| `{fname}` | {row[0]} | {row[1]} | {row[2]} | {row[3]} | {row[4]} | {row[5]} | {row[6]} |'
        )
    lines.append(
        f"| **Total** | **{totals['active']}** | **{totals['ENFORCED']}** | **{totals['PARTIAL']}** | "
        f"**{totals['MISSING']}** | **{totals['REVIEW-ONLY']}** | **{totals['future']}** | **{totals['total']}** |"
    )

    gate_counts = Counter(it['rule'].gate for it in evaluated)
    lines.extend([
        '',
        '### Gate distribution',
        '',
        '| Gate | Scope | Rules |',
        '|---|---|---:|',
    ])
    for g in sorted(gate_counts):
        scope = f'Active (<= {current_gate})' if int(g[1:]) <= gate_num else f'Deferred (> {current_gate})'
        lines.append(f'| `{g}` | {scope} | {gate_counts[g]} |')

    # Build backlog (active <= current_gate)
    lines.extend(['', f'## Build backlog (Gate <= {current_gate})', ''])
    lines.extend([f'### Missing / partial automated checks (MUST / MUST NOT, Gate <= {current_gate})', ''])

    by_missing: dict[str, list[dict]] = defaultdict(list)
    should_missing: dict[str, list[dict]] = defaultdict(list)
    review_only_must: dict[str, list[dict]] = defaultdict(list)

    for it in evaluated:
        rule = it['rule']
        if rule.gate_num > gate_num:
            continue
        is_must = rule.level in ('MUST', 'MUST NOT')
        if it['status'] in ('MISSING', 'PARTIAL'):
            target = by_missing if is_must else should_missing
            for chk in it['missing']:
                target[chk].append(it)
        elif it['status'] == 'REVIEW-ONLY' and is_must:
            review_only_must[rule.file_name].append(it)

    if not by_missing:
        lines.append('- None.')
    else:
        ordered = sorted(by_missing.items(), key=lambda kv: (-len(kv[1]), kv[0]))
        for check_name, items in ordered:
            noun = 'rule' if len(items) == 1 else 'rules'
            lines.append(f'#### `{check_name}` ({len(items)} {noun})')
            for it in sorted(items, key=lambda x: (x['rule'].gate_num, x['rule'].rule_id)):
                r = it['rule']
                lines.append(f'- **{r.rule_id}** ({r.level}, {r.gate}, {it["status"]}) — {r.title}')
            lines.append('')

    if should_missing:
        lines.extend([f'### Missing / partial automated checks (SHOULD / SHOULD NOT, Gate <= {current_gate})', ''])
        for check_name, items in sorted(should_missing.items(), key=lambda kv: (-len(kv[1]), kv[0])):
            noun = 'rule' if len(items) == 1 else 'rules'
            lines.append(f'#### `{check_name}` ({len(items)} {noun})')
            for it in sorted(items, key=lambda x: (x['rule'].gate_num, x['rule'].rule_id)):
                r = it['rule']
                lines.append(f'- **{r.rule_id}** ({r.level}, {r.gate}, {it["status"]}) — {r.title}')
            lines.append('')

    lines.extend([f'### Review-only binding rules (MUST / MUST NOT, Gate <= {current_gate}, REVIEW-ONLY)', ''])
    if not review_only_must:
        lines.append('- None.')
    else:
        for fname in sorted(review_only_must):
            items = review_only_must[fname]
            noun = 'rule' if len(items) == 1 else 'rules'
            lines.append(f'#### `{fname}` ({len(items)} {noun})')
            for it in sorted(items, key=lambda x: (x['rule'].gate_num, x['rule'].rule_id)):
                r = it['rule']
                ev = '; '.join(r.enforced_by)
                lines.append(f'- **{r.rule_id}** ({r.level}, {r.gate}) — {r.title} (`{ev}`)')
            lines.append('')

    # Code-level violation scan
    lines.extend([
        '## Code-level violation scan (heuristics)',
        '',
        '> Note: These checks use lexical/structural heuristics rather than full Rust compiler AST resolution.',
        '',
    ])
    scan_titles = [
        ('arc022', '(a) ARC-022 — PostgreSQL table ownership (`infrastructure/postgres/*.rs`)'),
        ('arc019', '(b) ARC-019 — Server module layout (`server/relay-server/src/modules/*/`)'),
        ('ce003', '(c) CE-003 — `unwrap`/`expect`/`panic!` outside `#[cfg(test)]` in client/shared crates'),
        ('sec001', '(d) SEC-001 — Tracing/log macro arguments mentioning `token|password|body|secret|key`'),
        ('protected', f'(e) Protected files (`prj-docs/` and generated bridge) changed vs `{base_ref}`'),
    ]
    for key, title in scan_titles:
        lines.append(f'### {title}')
        if key == 'protected' and git_note:
            lines.append(f'- Skipped (`{git_note}`).')
        elif not scans[key]:
            lines.append('- None.')
        else:
            for item in scans[key]:
                lines.append(f'- `{item}`')
        lines.append('')

    lines.extend(['## Verified redaction probes (SEC-001)', ''])
    lines.extend([f'- {item}' for item in verified_probes] if verified_probes else ['- None.'])
    lines.append('')

    return '\n'.join(lines).rstrip() + '\n'


def run(
    root: Path,
    gov_dir: Path | None = None,
    output: Path | None = None,
    gate: str = 'G2',
    base_ref: str = 'origin/main',
    strict: bool = False,
) -> tuple[int, str, dict]:
    """Execute rule conformance evaluation and violation scans."""
    gov = gov_dir or (root / 'docs' / 'governance')
    rules = parse_rules(gov)
    evaluated = evaluate_rules(rules, root)

    protected, git_note = scan_protected_diff(root, base_ref)
    verified_probes: list[str] = []
    stale_errors: list[str] = []
    scans = {
        'arc022': scan_arc022(root),
        'arc019': scan_arc019(root),
        'ce003': scan_ce003(root),
        'sec001': scan_sec001(root, verified_probes, stale_errors),
        'protected': protected,
    }

    report = render_report(evaluated, gate, base_ref, scans, git_note, verified_probes)
    if output is not None:
        if str(output) == '-':
            sys.stdout.write(report)
        else:
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(report, encoding='utf-8')

    gate_num = int(gate[1:])
    active = [it for it in evaluated if it['rule'].gate_num <= gate_num]
    counts = Counter(it['status'] for it in active)
    active_must_gaps = sum(
        1 for it in active
        if it['rule'].level in ('MUST', 'MUST NOT') and it['status'] in ('MISSING', 'PARTIAL')
    )
    violation_count = sum(len(v) for v in scans.values())

    summary = {
        'total_rules': len(evaluated),
        'active_rules': len(active),
        'deferred_rules': len(evaluated) - len(active),
        'enforced': counts['ENFORCED'],
        'partial': counts['PARTIAL'],
        'missing': counts['MISSING'],
        'review_only': counts['REVIEW-ONLY'],
        'active_must_gaps': active_must_gaps,
        'violations': violation_count,
        'verified_probes': len(verified_probes),
        'stale_probe_errors': stale_errors,
    }
    exit_code = 1 if (stale_errors or (strict and (active_must_gaps > 0 or violation_count > 0))) else 0
    return exit_code, report, summary


def main() -> int:
    default_root = Path(__file__).resolve().parents[4]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=default_root, help='repository root directory')
    parser.add_argument('--governance-dir', type=Path, default=None, help='docs/governance directory')
    parser.add_argument('--output', type=Path, default=None, help='output path (default: <gov>/CONFORMANCE.md, or -)')
    parser.add_argument('--gate', default='G2', help='current target gate (G0..G8)')
    parser.add_argument('--base-ref', default='origin/main', help='git base ref for protected-path diff scan')
    parser.add_argument('--strict', action='store_true', help='exit non-zero if active MUST/MUST NOT gaps or violations exist')
    args = parser.parse_args()

    if not GATE_RE.fullmatch(args.gate):
        parser.error(f'invalid --gate: {args.gate} (expected G0..G8)')
    root = args.root.resolve()
    gov_dir = (args.governance_dir or (root / 'docs' / 'governance')).resolve()
    if not gov_dir.is_dir():
        parser.error(f'governance directory not found: {gov_dir}')

    if args.output is None:
        output = gov_dir / 'CONFORMANCE.md'
    elif str(args.output) == '-':
        output = Path('-')
    else:
        output = args.output

    code, _, summary = run(root, gov_dir, output, args.gate, args.base_ref, args.strict)
    for err in summary['stale_probe_errors']:
        print(f'error: {err}', file=sys.stderr)
    if str(output) != '-':
        print(
            f"conformance ({args.gate}): {summary['total_rules']} rules "
            f"(active={summary['active_rules']}: enforced={summary['enforced']}, "
            f"partial={summary['partial']}, missing={summary['missing']}, "
            f"review-only={summary['review_only']}; deferred={summary['deferred_rules']}; "
            f"violations={summary['violations']}; verified_probes={summary['verified_probes']})"
        )
    return code


if __name__ == '__main__':
    sys.exit(main())
