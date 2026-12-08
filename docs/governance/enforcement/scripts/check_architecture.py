#!/usr/bin/env python3
"""Check cargo metadata against the Relay crate dependency boundaries."""
import json
import sys

# docs/governance/02_architecture.md, crate dependency matrix and ARC-013/014/043 (ADR-025).
ALLOWED = {
    'relay-domain': set(),
    'relay-protocol': {'relay-domain'},
    'relay-observability': set(),
    'relay-storage': {'relay-domain', 'relay-observability'},
    'relay-sync': {'relay-domain', 'relay-protocol', 'relay-observability'},
    'relay-network': {'relay-domain', 'relay-protocol', 'relay-observability'},
    'relay-core': {'relay-domain', 'relay-protocol', 'relay-storage', 'relay-sync', 'relay-network', 'relay-observability'},
    'relay-bridge': {'relay-core'},
    'relay-crypto': {'relay-domain'},
    'relay-server': {'relay-domain', 'relay-protocol', 'relay-observability'},
    'relay-cli': {'relay-domain', 'relay-protocol', 'relay-network'},
}
OWNERS = {
    'axum': {'relay-server'},
    'tower-http': {'relay-server'},
    'sqlx': {'relay-server'},
    'redis': {'relay-server'},
    'reqwest': {'relay-server', 'relay-network'},
    'rusqlite': {'relay-storage'},
    'flutter_rust_bridge': {'relay-bridge'},
    'tokio-tungstenite': {'relay-network'},
}
FORBIDDEN = {
    'relay-domain': {'tokio', 'tower', 'tauri'},
    'relay-protocol': {'tokio', 'tower', 'tauri'},
    'relay-sync': {'tokio'},
}


def check(metadata):
    members = set(metadata['workspace_members'])
    packages = [p for p in metadata['packages'] if p['id'] in members]
    names = {p['name'] for p in packages}
    graph = {p['name']: set() for p in packages}
    errors = []
    for package in packages:
        name = package['name']
        if name.startswith('relay-') and name not in ALLOWED:
            errors.append(f'{name}: forbidden dependency {name} (add it to the matrix via ADR)')
        for dep in package['dependencies']:
            target = dep['name']
            if dep['kind'] == 'dev' and not (target in names or target.startswith('relay-')):
                continue  # dev-deps are exempt from external bans, never from the internal matrix
            if target in names:
                graph[name].add(target)
            if name in ALLOWED and (target in ALLOWED or target in names or target.startswith('relay-')):
                if target not in ALLOWED[name]:
                    errors.append(f'{name}: forbidden dependency {target} (not in internal dependency matrix)')
            elif target in OWNERS and name not in OWNERS[target]:
                owners = ', '.join(sorted(OWNERS[target]))
                errors.append(f'{name}: forbidden dependency {target} (exclusive to {owners})')
            elif target in FORBIDDEN.get(name, set()):
                errors.append(f'{name}: forbidden dependency {target} (forbidden external dependency)')

    visited, active = set(), set()

    def visit(name):
        visited.add(name)
        active.add(name)
        for target in sorted(graph[name]):
            if target in active:
                errors.append(f'{name}: forbidden dependency {target} (internal dependency cycle)')
            elif target not in visited:
                visit(target)
        active.remove(name)

    for name in sorted(graph):
        if name not in visited:
            visit(name)
    return errors, len(packages)


def main():
    if len(sys.argv) > 1:
        with open(sys.argv[1], encoding='utf-8') as source:
            metadata = json.load(source)
    else:
        metadata = json.load(sys.stdin)
    errors, count = check(metadata)
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'architecture OK: {count} crates checked')
    return 0


if __name__ == '__main__':
    sys.exit(main())
