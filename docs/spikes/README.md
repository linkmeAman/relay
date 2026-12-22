# Week 3 risk spikes

Three time-boxed spikes retire the highest Week 3 risks before `relay-core` /
`relay-bridge` production code starts (DEC-018). Each spike runs in a throwaway
branch and commits written spike notes. Gate G1 requires REL-010..REL-013 and
ADR-018 confirmed or superseded as `Accepted` (DEC-019); a failed spike halts
affected work until re-planned (DEC-020).

Sources: doc 01 §4 Week 3 (`prj-docs/01_project_plan.md:94-100`);
REL-010 (`docs/governance/12_release_gates.md:97`), REL-011 (`:105`),
REL-012 (`:113`), REL-013 (`:121`).

| Spike | Goal (doc 01 Week 3) | Exit criteria |
|---|---|---|
| bridge | Flutter calls an async Rust function; event stream on physical Android + iOS device/simulator | REL-010 |
| push | Register FCM + APNs tokens; deliver one notification to a real device | REL-011 |
| build | Rust cross-compiles for Android + iOS in CI, incl. SQLCipher | REL-012 |
| runtime | choose Tokio ownership model behind `EngineRuntime` | REL-013 |

## Notes template (DEC-018)

Every spike commit must include written notes with:

1. Goal + exit criteria copied from doc 01 Week 3 and REL-010..REL-013 (rule IDs cited)
2. Hypotheses to test
3. Step-by-step procedure an agent or the owner can run
4. Owner-only steps (physical devices, Apple/Google developer accounts, APNs key, FCM project)
5. Risks and fallbacks (e.g. `flutter_rust_bridge`-owned vs `EngineRuntime`-owned runtime per ADR-018 / CE-005)
6. Time box (hours, not days) and time spent
7. Result: PASS / FAIL; run logs and artifacts linked
8. Facts not verified are marked `verify` — versions, flags, and portal flows are never invented

Per-spike plans: [bridge-spike.md](bridge-spike.md), [push-spike.md](push-spike.md), [build-spike.md](build-spike.md).

## Written spike notes (WF-004, DEC-018)

- **Bridge (`origin/spike/bridge@65fcb44`):** [bridge-agent-results.md](notes/bridge-agent-results.md), [bridge-device-run.md](notes/bridge-device-run.md), [bridge-owner-steps.md](notes/bridge-owner-steps.md) (screenshots: `docs/spikes/notes/img/android-01-launch.png` .. `android-05-relaunch.png`)
- **Build (`origin/spike/build@8708519`):** [build-agent-results.md](notes/build-agent-results.md), [build-owner-steps.md](notes/build-owner-steps.md)
- **Push (`origin/spike/push@566ca8e`):** [push-agent-results.md](notes/push-agent-results.md), [push-owner-steps.md](notes/push-owner-steps.md)

`verify`: gate G1 review tooling and `docs/gates/G1.md` linkage are captain-owned; not verified here.
