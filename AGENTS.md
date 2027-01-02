# Relay — AI Agent Instructions

Relay is a reliable, performance-conscious, real-time communication platform for Android and iOS, built with a reusable Rust application core and a Rust backend (`prj-docs/01_project_plan.md` §1). The initial product is a one-to-one messaging application with multi-device support per user, while keeping the architecture open for group conversations, desktop clients, media, and voice/video without building them early.

## Hard rules

1. **Read the governance index first:** Read `docs/governance/00_README.md` and every rule file relevant to your change before editing any file.
2. **`MUST` and `MUST NOT` rules are binding:** Do not merge or report work ready while violating a `MUST` or `MUST NOT` rule; `SHOULD` / `SHOULD NOT` deviations require a written reason in the PR.
3. **Cite rule IDs in commits and PRs:** Reference the governing rule IDs relevant to your change in commit messages and pull request descriptions.
4. **Never edit source docs or generated bridge code:** Do not modify `prj-docs/` or generated `flutter_rust_bridge` outputs (`apps/mobile/lib/bridge/generated/`, `crates/relay-bridge/src/frb_generated.rs`).
5. **Never accept ADRs or add waivers:** AI agents may draft ADRs and rules, but only the project owner may set an ADR status to `Accepted` or grant/record waivers in `docs/governance/waivers.md`.
6. **Never log sensitive data (`SEC-001`):** Logs, traces, and metrics must never contain message bodies, auth or push tokens, or cryptographic keys.
7. **Never weaken or delete tests to pass:** Fix the implementation or test setup instead of skipping, weakening, or removing assertions.
8. **`Proposed` ADRs are not decisions (`DEC-001`):** Every architecture-significant change requires an `Accepted` ADR in `docs/adr/` before code or dependencies build on it; never build on `Proposed` or undecided items.
9. **Run governance checks before reporting done:** Execute the governance check commands documented in `docs/governance/enforcement/README.md` and verify they pass.
10. **Keep the app pictures current, without being asked:** Every change of how the app looks updates its pictures in the same PR: add or change the whole-screen goldens for each new or changed page (392x800 in light and dark; critical pages also 360x640 and 200 % text), render them with `apps/mobile/tool/linux-goldens.sh`, look at them, and run `python3 docs/governance/enforcement/scripts/check_screenshots.py --write` for the gallery `docs/screenshots/README.md`. Test every changed page with 200 % text (`UID-011`, ADR-073). Name the changed pages in the PR. Only invented names, messages and addresses and our own drawings, never real accounts or memes from elsewhere (`UIA-040`, `UID-040`).
11. **Propose an ADR where docs are silent:** Do not invent technology, scope, endpoints, or defaults not in `prj-docs/` or `docs/adr/`; draft a `Proposed` ADR in `docs/adr/` instead.

## Where things live

| Path | Purpose |
|---|---|
| `prj-docs/` | Source-of-truth project plan, architecture/ADRs 001–020, tech stack, and repo structure (read-only). |
| `docs/governance/` | Governance rulebook (`00_README.md`, `01_`–`13_*.md`) and waiver register (`waivers.md`). |
| `docs/adr/` | ADR template (`ADR-000-template.md`) and decision records (`ADR-021+`; `Accepted` ADRs take precedence). |
| `docs/screenshots/` | Gallery of every page of the app, generated from the whole-screen goldens. |
| `docs/governance/enforcement/` | Check scripts, lint/deny configs, CI workflow/PR template, and `README.md` with check commands. |
