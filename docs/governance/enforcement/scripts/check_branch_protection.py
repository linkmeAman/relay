#!/usr/bin/env python3
"""Check PR gate names offline, or saved GitHub protection/repository JSON (WF-002/003/011)."""
import argparse
import json
import re
import sys
from pathlib import Path

from conformance_report import strip_yaml_comment

WORKFLOWS = ('rust-ci.yml', 'governance.yml', 'mobile-ci.yml', 'pr-labels.yml', 'audit.yml')
POLICY = Path('docs/governance/enforcement/branch-protection.json')
PROTECTION_FLAGS = {
    'enforce_admins': 'WF-002', 'required_linear_history': 'WF-003',
    'allow_force_pushes': 'WF-002', 'allow_deletions': 'WF-002',
}
MERGE_FLAGS = ('allow_squash_merge', 'allow_merge_commit', 'allow_rebase_merge')


def parse_workflow(source):
    """Read job names/dependencies and the PR trigger in the repository's block YAML style."""
    # shortcut: block mappings and inline/block needs lists only; extend with tests when workflow syntax changes.
    section, event, job, field = '', '', None, ''
    jobs, pr, filtered = {}, False, False
    for raw in source.splitlines():
        line = strip_yaml_comment(raw).rstrip()
        if not line.strip():
            continue
        if not line.startswith(' '):
            section = line.split(':', 1)[0].strip('"\'')
            job = None
        if section == 'on':
            match = re.match(r'^  ([\w-]+):', line)
            if match:
                event = match[1]
                pr |= event == 'pull_request'
            if event == 'pull_request' and re.match(r'^    (?:paths|branches)(?:-ignore)?:', line):
                filtered = True
        if section != 'jobs':
            continue
        match = re.fullmatch(r'  ([\w-]+):', line)
        if match:
            job = {'name': '', 'needs': [], 'matrix': False}
            jobs[match[1]] = job
            field = ''
        elif job is not None:
            match = re.fullmatch(r'    ([\w-]+):\s*(.*)', line)
            if match:
                field, value = match.groups()
                if field == 'name':
                    job['name'] = value.strip('"\'')
                elif field == 'needs':
                    job['needs'] = [v.strip().strip('"\'') for v in value.strip('[]').split(',') if v.strip()]
                elif field == 'strategy' and value:
                    raise ValueError(f'inline strategy mapping is unsupported: {value}')
            elif field == 'needs' and re.match(r'^      - ', line):
                job['needs'].append(line[8:].strip().strip('"\''))
            elif field == 'strategy' and re.match(r'^      matrix:', line):
                job['matrix'] = True
            elif field == 'strategy' and re.match(r'^      \{', line):
                raise ValueError('inline strategy mapping is unsupported')
    if not pr or filtered or not jobs:
        raise ValueError('expected unfiltered pull_request trigger and block jobs mapping')
    return jobs


def check_static(policy, workflows):
    """Downstream gates cover their dependencies (including shards and changes helpers)."""
    names, errors = [], []
    for filename, source in workflows.items():
        jobs = parse_workflow(source)
        covered = {need for job in jobs.values() for need in job['needs']}
        for job_id, job in jobs.items():
            if job_id in covered:
                continue
            if not job['name'] or '${{' in job['name'] or job['matrix']:
                errors.append(f'WF-011: {filename}/{job_id} needs a stable display name and aggregate for matrix jobs')
            else:
                names.append(job['name'])
    if len(names) != len(set(names)):
        errors.append('WF-011: duplicate gate display names')
    contexts = set(policy['required_contexts'])
    errors.extend(f'WF-011: PR gate missing from manifest: {name}' for name in sorted(set(names) - contexts))
    errors.extend(f'WF-011: manifest context has no PR gate: {name}' for name in sorted(contexts - set(names)))
    return errors


def check_live(policy, protection, repository):
    """Compare read-only GitHub API responses with the manifest; extra required checks are allowed."""
    errors = []
    if not isinstance(protection, dict) or 'required_pull_request_reviews' not in protection:
        errors.append('WF-002: main branch protection is missing or unreadable')
        protection = {}
    reviews = protection.get('required_pull_request_reviews')
    if not isinstance(reviews, dict):
        errors.append('WF-002: pull requests must be required')
    else:
        approvals = reviews.get('required_approving_review_count')
        if isinstance(approvals, bool) or not isinstance(approvals, int) or approvals < 1:
            errors.append('WF-002: required_approving_review_count must be an integer >= 1')
    for key, rule in PROTECTION_FLAGS.items():
        if (protection.get(key) or {}).get('enabled') is not policy[key]:
            errors.append(f'{rule}: {key} must be {policy[key]}')
    for key in MERGE_FLAGS:
        if repository.get(key) is not policy[key]:
            errors.append(f'WF-003: {key} must be {policy[key]}')
    checks = protection.get('required_status_checks') or {}
    contexts = set(checks.get('contexts') or [])
    contexts.update(check['context'] for check in checks.get('checks', []) if 'context' in check)
    errors.extend(f'WF-011: context is not required: {name}'
                  for name in policy['required_contexts'] if name not in contexts)
    return errors


def read_json(path):
    return json.load(sys.stdin) if str(path) == '-' else json.loads(path.read_text(encoding='utf-8'))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path('.'))
    parser.add_argument('--manifest', type=Path, help='defaults to branch-protection.json under --root')
    parser.add_argument('--live', action='store_true', help='check API JSON instead of workflow names')
    parser.add_argument('--protection', type=Path, help='branch protection JSON file, or - for stdin')
    parser.add_argument('--repository', type=Path, help='repository settings JSON file, or - for stdin')
    args = parser.parse_args()
    if args.live and (args.protection is None or args.repository is None):
        parser.error('--live requires --protection and --repository')
    if not args.live and (args.protection is not None or args.repository is not None):
        parser.error('API inputs require --live')
    if str(args.protection) == str(args.repository) == '-':
        parser.error('only one API input can use stdin')
    try:
        policy = read_json(args.manifest or args.root / POLICY)
        if policy['branch'] != 'main' or policy['required_pull_request_reviews'] is not True:
            raise ValueError('manifest must require pull requests on main')
        for key in (*PROTECTION_FLAGS, *MERGE_FLAGS):
            if not isinstance(policy[key], bool):
                raise ValueError(f'manifest {key} must be boolean')
        contexts = policy['required_contexts']
        if (not isinstance(contexts, list) or not contexts or
                any(not isinstance(c, str) or not c.strip() for c in contexts) or len(set(contexts)) != len(contexts)):
            raise ValueError('manifest required_contexts must be unique nonempty strings')
        if args.live:
            errors = check_live(policy, read_json(args.protection), read_json(args.repository))
        else:
            workflows = {name: (args.root / '.github/workflows' / name).read_text(encoding='utf-8')
                         for name in WORKFLOWS}
            errors = check_static(policy, workflows)
    except (OSError, UnicodeError, ValueError, KeyError, TypeError, AttributeError) as exc:
        print(f'WF-011: branch-protection input error: {exc}')
        return 1
    if errors:
        print('\n'.join(errors))
        return 1
    mode = 'live JSON' if args.live else 'static'
    print(f'branch protection {mode} OK: {len(contexts)} contexts checked')
    return 0


if __name__ == '__main__':
    sys.exit(main())
