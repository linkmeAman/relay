# Branch protection drift (WF-002, WF-003, WF-011)

`branch-protection.json` is the expected classic protection policy for `main`.
The `Branch protection` governance job checks its contexts against gate display
names on every PR and weekly, and blocks on manifest errors. PR and reusable-workflow runs warn that live settings were not verified; they never expose the token to PR code. The weekly scheduled run checks live settings and fails if the token, protection, or settings are missing or invalid. A green PR check does not establish live compliance: the owner must verify it before merge under WF-002, WF-003 and WF-011.
The conformance detector recognizes the `branch-protection` job ID; its
ENFORCED label proves CI wiring, not that the live settings currently comply.

The tiny reader supports the block YAML used in `rust-ci.yml`, `governance.yml`,
`mobile-ci.yml` and `pr-labels.yml` (the `WF-010`/`PRO-005` label gate), with inline or block `needs` lists. Jobs referenced by a
downstream gate are covered by that gate, including Rust test shards, Flutter
static/test shards, and the `changes` helper. Terminal matrix jobs must gain a
stable aggregate gate. A new or renamed terminal job requires a manifest update;
workflow PR path/branch filters are rejected. This checks names and dependency
coverage, not the correctness of an aggregate's shell assertions or job `if` logic.

All five previously unrequired contexts remain in the manifest. PostgreSQL
migrations and conformance run on every PR; conformance report generation is blocking. The Android/iOS cross-compilation and bridge drift jobs
run real commands on mobile changes but skip other PRs via `changes`; they are
still included. Requiring their contexts alone does not make skipped jobs run,
nor make conformance failures blocking. Those existing limits need owner review.
The new `Branch protection` gate and the PR label gate
(`pr-label-check (WF-010) and pr-label-compat (PRO-005)`) are additional contexts to require.

Create a fine-grained PAT in GitHub Settings → Developer settings → Personal
access tokens: select only this repository, grant repository **Administration:
read-only**, and store it under repository Actions secrets as
`BRANCH_PROTECTION_TOKEN`. The default `GITHUB_TOKEN` cannot read protection;
fork PRs do not receive this secret. No token value belongs in files or logs.

Read-only owner verification (run from the repository root with suitable `gh` auth):

```sh
gh api repos/{owner}/{repo}/branches/main/protection > /tmp/relay-protection.json
gh api repos/{owner}/{repo} > /tmp/relay-repository.json
python3 docs/governance/enforcement/scripts/check_branch_protection.py --live \
  --protection /tmp/relay-protection.json --repository /tmp/relay-repository.json
```

Either JSON input may be `-` for stdin. Missing/unreadable protection fails;
extra live required contexts are retained and allowed.

First create classic protection for `main` in repository Settings → Branches: require pull requests with at least one approval, require status checks listed in `branch-protection.json`, require linear history, apply the rule to administrators, and prevent force pushes and deletion. In Settings → General → Pull Requests, enable squash merging and disable merge and rebase merging. Verify all settings with the live command above; do not merge until it passes. Configure the read-only secret above, then inspect the next weekly Governance run for a successful live audit.

For an existing protection rule, owner remediation — **verify before running**, after the new job has reported on
a PR. This is a write operation using the owner's Administration **write**
credential, separate from the CI read-only token. The
[REST add-contexts endpoint](https://docs.github.com/en/rest/branches/branch-protection#add-status-check-contexts)
uses POST with a `contexts` array and adds to existing contexts. Endpoint shape
and permission were checked against GitHub's REST docs on 2026-12-16.

```sh
gh api -X POST repos/{owner}/{repo}/branches/main/protection/required_status_checks/contexts \
  -f 'contexts[]=PostgreSQL Migrations and SQLx Offline Check' \
  -f 'contexts[]=Governance conformance report' \
  -f 'contexts[]=Rust mobile cross-compile' \
  -f 'contexts[]=Rust mobile cross-compile (macOS)' \
  -f 'contexts[]=Bridge codegen drift' \
  -f 'contexts[]=Branch protection' \
  -f 'contexts[]=pr-label-check (WF-010) and pr-label-compat (PRO-005)'
```

Re-fetch both JSON files and rerun live validation after the owner adds contexts.
