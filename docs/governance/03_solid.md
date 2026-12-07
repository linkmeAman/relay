# SOLID rules applied to Relay

**Scope** — Rust server modules and client-engine crates, plus the Flutter presentation, application, data and platform-adapter layers. Rules apply from their stated gate to implementations present then or added later; they do not require unused scaffolding. Source fields include repository file:line locators; GOV identifies the final G03 reviewer decisions and additions to the source documents. Examples are illustrative sketches, not compilable API requirements. See `02_architecture.md` (ARC rules) and `07_ui_structure.md` (UIA rules) for dependency boundaries.

## Single responsibility

### SOL-001 — Keep one reason to change per Rust module or crate
- **Level:** MUST
- **Rule:** Each Rust server module and engine crate MUST have one responsibility matching its domain boundary or the crate roles in doc 04 §3; a change serving an unrelated responsibility belongs in its owning module or crate.
- **Why:** Keeps transport, persistence, synchronization and domain changes within their owners.
- **Source:** doc 04 §3 (`prj-docs/04_repository_structure.md:166`); ADR-004 (`prj-docs/02_architecture_and_decisions.md:130`); GOV
- **Enforced by:** review:Does each changed module or crate have one stated responsibility consistent with doc 04 §3?
- **Gate:** G0

### SOL-002 — Give each service method one use case
- **Level:** MUST
- **Rule:** Each server or engine application-service method MUST implement one named use case; the persistence, event and outbox steps of one send remain one atomic use case rather than separate externally committed operations.
- **Why:** Separates unrelated actions without breaking the send transaction.
- **Source:** doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:40`); ADR-005 (`prj-docs/02_architecture_and_decisions.md:136`); GOV
- **Enforced by:** review:Can each service method be named as one use case, with all send effects committed atomically?
- **Gate:** G2

### SOL-003 — Keep business rules out of transport handlers
- **Level:** MUST NOT
- **Rule:** HTTP and WebSocket handlers MUST NOT implement business rules or SQL; their work is limited to parsing and validating transport input, obtaining authenticated context, calling a module's application facade and mapping its result. Authoritative business authorization remains in the use case.
- **Why:** Every transport reaches the same authorization and domain behavior.
- **Source:** doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:40`); doc 02 §7 (`prj-docs/02_architecture_and_decisions.md:326`); GOV
- **Enforced by:** review:Do handlers only validate transport input, supply authenticated context, call a facade and map results?
- **Gate:** G2

### SOL-004 — Keep Dart widgets focused on rendering
- **Level:** MUST NOT
- **Rule:** Flutter widgets MUST NOT execute domain rules, persistence or networking; they render view state and delegate user actions to application notifiers.
- **Why:** Rebuilds cannot repeat durable operations or duplicate Rust domain logic.
- **Source:** doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:32`); ADR-021; GOV
- **Enforced by:** review:Do widgets render state and delegate actions without domain, database or network work?
- **Gate:** G6

### SOL-005 — Separate Dart state from data mapping
- **Level:** MUST
- **Rule:** Dart application notifiers MUST own UI state and action coordination, while feature data repositories map bridge DTOs to immutable feature models and re-query after engine change notifications. Ordering, deduplication, receipts and sync remain in Rust.
- **Why:** SQLite remains the state source instead of a second Dart domain model.
- **Source:** doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:32`); ADR-021; GOV
- **Enforced by:** review:Do notifiers own UI state and repositories own bridge mapping and re-querying, with domain operations in Rust?
- **Gate:** G6

### SOL-006 — Keep handwritten files small
- **Level:** SHOULD
- **Rule:** Handwritten Rust and Dart files SHOULD stay at or below 400 lines; a larger file needs a written PR reason identifying its single responsibility.
- **Why:** Makes mixed responsibilities visible without splitting generated output.
- **Source:** GOV
- **Enforced by:** review:Are handwritten files at most 400 lines, or does the PR explain each exception?
- **Gate:** G0

### SOL-007 — Keep handwritten functions small
- **Level:** SHOULD
- **Rule:** Handwritten Rust functions and Dart functions or methods SHOULD stay at or below 60 lines; a larger function needs a written PR reason explaining why its use case remains one responsibility.
- **Why:** Encourages readable use cases without fragmenting an atomic operation.
- **Source:** GOV
- **Enforced by:** review:Are functions at most 60 lines, or does the PR explain each exception?
- **Gate:** G0

Relay example (Rust use cases and Dart rendering):
```text
HTTP handler -> MessagingService::send(authenticated_context, command)
MessagingService::send -> one transaction: message + user events + outbox
Engine send use case -> persist pending send before submission
Dart ChatScreen -> ChatNotifier -> ChatRepository -> bridge operation
```

## Open/closed

### SOL-008 — Extend wake delivery through WakeBus
- **Level:** MUST
- **Rule:** Server wake delivery MUST use the `WakeBus` trait so changing the implementation leaves calling use cases unchanged apart from composition-root wiring. Ship in-process first, use Redis when a second backend instance is needed, and add NATS only when durable consumers or replay across services justify it.
- **Why:** Adds the next transport without requiring a broker or new caller logic early.
- **Source:** ADR-009 (`prj-docs/02_architecture_and_decisions.md:173`); GOV
- **Enforced by:** review:Do use cases depend on WakeBus, with implementation selection confined to wiring and the ADR-009 trigger documented?
- **Gate:** G3

### SOL-009 — Extend push delivery through PushSender
- **Level:** MUST
- **Rule:** Server push callers MUST depend on a `PushSender` trait with APNs and FCM adapters; provider-specific behavior belongs in those implementations, with selection wired at the composition root.
- **Why:** Provider APIs do not spread into messaging or outbox use cases.
- **Source:** ADR-011 (`prj-docs/02_architecture_and_decisions.md:191`); GOV
- **Enforced by:** review:Can APNs and FCM implementations serve the same PushSender caller without provider branches in the use case?
- **Gate:** G6

### SOL-010 — Register retention jobs through one trait list
- **Level:** MUST
- **Rule:** Scheduled retention work MUST implement `RetentionJob` and run through a list of that trait's implementations; adding a job changes its implementation and registration, not the scheduling loop. Each job remains batched, idempotent and observable.
- **Why:** Extends cleanup behavior without a growing scheduler switch or lost safeguards.
- **Source:** doc 03 §7 (`prj-docs/03_technology_stack.md:387`); GOV
- **Enforced by:** review:Does a new cleanup job implement RetentionJob and register in the list while retaining batching, idempotency and metrics?
- **Gate:** G7

### SOL-011 — Preserve additive protocol compatibility
- **Level:** MUST
- **Rule:** Additive protocol changes in Rust server and engine MUST leave the version unchanged for new optional fields and new event types; clients ignore unknown fields and unknown event types. Breaking changes bump the version and retain the documented current/previous-version support window.
- **Why:** Older clients can coexist with additive server releases.
- **Source:** doc 03 §3 (`prj-docs/03_technology_stack.md:133`)
- **Enforced by:** review:Do server and engine compatibility fixtures cover unknown fields, unknown event types and current/previous-version support?
- **Gate:** G2

### SOL-012 — Leave growing public Rust enums extensible
- **Level:** MUST
- **Rule:** Public Rust enums expected to grow, including event types and error codes, MUST use `#[non_exhaustive]`; callers outside the defining crate handle the fallback case. Wire decoding still implements SOL-011 independently of this Rust attribute.
- **Why:** New variants do not force exhaustive-match changes in every consumer.
- **Source:** doc 04 §3 (`prj-docs/04_repository_structure.md:172`); GOV
- **Enforced by:** review:Do growing public enums have non_exhaustive and downstream fallback handling as well as tolerant wire decoding?
- **Gate:** G0

### SOL-013 — Extend Dart platform adapters behind interfaces
- **Level:** MUST
- **Rule:** Dart platform-specific push, secure-storage and lifecycle integrations MUST sit behind explicit interfaces; substituting an implementation changes composition-root wiring without changing calling feature code.
- **Why:** Platform changes stay outside feature state and rendering.
- **Source:** doc 02 §7 (`prj-docs/02_architecture_and_decisions.md:326`); ADR-021; GOV
- **Enforced by:** review:Can a platform implementation be substituted through wiring while feature callers keep the same interface?
- **Gate:** G6

Relay example (Rust extension points and Dart substitution):
```text
WakeBus <- InProcessWakeBus | RedisWakeBus | NatsWakeBus (only at ADR-009 trigger)
PushSender <- APNs adapter | FCM adapter
retention_jobs: list of RetentionJob implementations
Dart secure-storage interface <- platform adapter | contract-tested fake
```

## Liskov substitution

### SOL-014 — Run shared contracts for every Rust port implementation
- **Level:** MUST
- **Rule:** Every implemented server or engine port MUST have one shared contract suite that every implementation passes; run the same `WakeBus` suite against in-process and Redis implementations when each exists. Require ordering or durability only where the port promises it, not from WakeBus hints.
- **Why:** A replacement preserves the actual port contract rather than accidental adapter behavior.
- **Source:** ADR-009 (`prj-docs/02_architecture_and_decisions.md:173`); doc 01 §6 (`prj-docs/01_project_plan.md:191`); GOV
- **Enforced by:** review:Does the test report show the same port contract suite passing for every implemented adapter?
- **Gate:** G2

### SOL-015 — Hold test doubles to the same contracts
- **Level:** MUST
- **Rule:** Fakes and other test doubles implementing Rust or Dart ports MUST pass the same shared contract suite as production implementations; a fake that ignores a port's promised ordering is invalid.
- **Why:** Tests cannot certify behavior that a real adapter would reject or implement differently.
- **Source:** GOV
- **Enforced by:** review:Are all port fakes included in the shared suite, including documented ordering and failure cases?
- **Gate:** G2

### SOL-016 — Do not strengthen port preconditions
- **Level:** MUST NOT
- **Rule:** A Rust or Dart port implementation MUST NOT require inputs, initialization order or caller privileges beyond the port's documented preconditions; cases accepted by the contract stay accepted by every implementation.
- **Why:** Callers remain valid when an adapter changes.
- **Source:** GOV
- **Enforced by:** review:Does the shared suite exercise valid boundary inputs against every implementation without adapter-only caller requirements?
- **Gate:** G2

### SOL-017 — Do not weaken port guarantees
- **Level:** MUST NOT
- **Rule:** A Rust or Dart implementation MUST NOT weaken its port's documented outputs, ordering, atomicity, idempotency or error guarantees; shared contract tests cover each guarantee that the port promises.
- **Why:** Substitution preserves correctness, including failure behavior and durable writes.
- **Source:** GOV
- **Enforced by:** review:Does every documented postcondition and error guarantee have shared contract evidence for every implementation?
- **Gate:** G2

### SOL-018 — Run contracts for Dart repositories and adapters
- **Level:** MUST
- **Rule:** Each implemented Dart feature-repository or platform-adapter interface MUST have a shared contract suite run against every implementation, including bridge-backed repositories and fakes; it covers model mapping and error behavior promised by that interface.
- **Why:** Provider overrides preserve feature-visible behavior.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Do Dart contract results cover every implementation registered in production or test provider overrides?
- **Gate:** G6

Relay example (the same contract checks substitutions):
```text
Rust WakeBus contract -> in-process adapter, Redis adapter, fake (when present)
Rust engine storage-port contract -> SQLite adapter, fake
Dart chat-repository contract -> bridge repository, fake repository
Only assert each port's documented guarantees; WakeBus is a hint, not a durable log.
```

## Interface segregation

### SOL-019 — Separate Rust read and write roles
- **Level:** MUST
- **Rule:** Server and engine repository ports MUST separate read and write roles, using `MessageReader` and `MessageWriter` for message access; a read-only use case depends only on the read role even when one adapter implements both.
- **Why:** Reading data does not grant an unrelated write capability.
- **Source:** doc 04 §2 (`prj-docs/04_repository_structure.md:143`); GOV
- **Enforced by:** review:Do read-only use cases accept reader ports, with write operations confined to writer ports?
- **Gate:** G2

### SOL-020 — Keep role traits small
- **Level:** SHOULD
- **Rule:** Rust port traits SHOULD have at most 5 methods; a larger trait needs a written PR reason showing that its methods serve one caller role rather than unrelated capabilities.
- **Why:** Callers and fakes implement only the capabilities their role needs.
- **Source:** ADR-002 (`prj-docs/02_architecture_and_decisions.md:118`); GOV
- **Enforced by:** review:Does each port have at most 5 methods, or a written reason preserving one role?
- **Gate:** G0

### SOL-021 — Keep the engine bridge coarse
- **Level:** MUST
- **Rule:** The Rust-to-Dart bridge MUST expose only small, coarse-grained engine operations and bounded change notifications; queries re-read SQLite-backed state instead of exporting low-level storage handles or a second mutable state store.
- **Why:** Flutter depends on an engine facade rather than its internal subsystems.
- **Source:** doc 04 §3 (`prj-docs/04_repository_structure.md:192`); doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:32`); ADR-018 (`prj-docs/02_architecture_and_decisions.md:257`)
- **Enforced by:** review:Does the bridge expose use-case operations and bounded notifications while keeping storage handles and mutable engine internals private?
- **Gate:** G5

### SOL-022 — Expose only each Dart feature's repository needs
- **Level:** MUST
- **Rule:** A Dart feature-repository interface MUST expose only operations used by that feature; application callers depend on that interface rather than the generated bridge API or a repository aggregating other features.
- **Why:** Feature state changes independently of unrelated bridge capabilities.
- **Source:** ADR-021; doc 02 §2 (`prj-docs/02_architecture_and_decisions.md:32`); GOV
- **Enforced by:** review:Can every repository operation be traced to a caller in its owning feature, without application imports of the bridge?
- **Gate:** G6

Relay example (one implementation can satisfy separate roles):
```text
Rust server history use case -> MessageReader; send use case -> MessageWriter
Rust engine history use case -> reader role; pending-send use case -> writer role
SQLite adapter may implement both roles without merging their interfaces
Dart ChatNotifier -> chat repository operations used by chat, not the entire bridge
```

## Dependency inversion

### SOL-023 — Depend on Rust ports in application services
- **Level:** MUST NOT
- **Rule:** Server and engine application-service logic MUST NOT depend on concrete adapter types; it depends on port traits implemented by infrastructure. Adapter construction belongs to the composition roots in SOL-024 and SOL-025.
- **Why:** Infrastructure choices do not dictate use-case logic.
- **Source:** doc 04 §2 (`prj-docs/04_repository_structure.md:143`); doc 04 §3 (`prj-docs/04_repository_structure.md:176`); GOV
- **Enforced by:** review:Do application services accept port traits without concrete database, network or push adapter imports?
- **Gate:** G2

### SOL-024 — Wire server implementations in bootstrap
- **Level:** MUST
- **Rule:** Server service-to-adapter wiring MUST occur only in `server/relay-server/src/bootstrap.rs`; handlers and module services receive their dependencies rather than constructing adapters.
- **Why:** One composition root makes implementation choices reviewable.
- **Source:** doc 04 §2 (`prj-docs/04_repository_structure.md:143`); GOV
- **Enforced by:** review:Is server adapter selection and service injection confined to bootstrap.rs?
- **Gate:** G2

### SOL-025 — Wire engine implementations at startup
- **Level:** MUST
- **Rule:** Engine service-to-adapter wiring MUST occur only in `EngineRuntime::start`; injected dependencies are retained by the engine rather than recreated by use cases or Dart callers. Startup remains idempotent as required by ADR-018.
- **Why:** Dependency ownership follows the single runtime lifecycle.
- **Source:** doc 04 §3 (`prj-docs/04_repository_structure.md:176`); ADR-018 (`prj-docs/02_architecture_and_decisions.md:257`); GOV
- **Enforced by:** review:Is engine wiring confined to EngineRuntime::start with idempotent startup and no use-case adapter construction?
- **Gate:** G5

### SOL-026 — Compose Flutter dependencies in main
- **Level:** MUST
- **Rule:** Flutter production implementation selection MUST occur only in `apps/mobile/lib/main.dart` through `ProviderScope` and overrides; feature code consumes provider-declared interfaces. Tests supply their implementation overrides at their test composition root.
- **Why:** Production and test wiring substitute dependencies without feature edits.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Are production adapter choices in main.dart ProviderScope overrides, with tests using explicit test-root overrides?
- **Gate:** G6

### SOL-027 — Inject time and identifier generation
- **Level:** MUST
- **Rule:** Rust server and engine use cases needing time or new identifiers MUST receive `Clock` and `IdGenerator` traits; production implementations and deterministic test implementations are injected through their composition roots.
- **Why:** Tests exercise time and identity behavior without global clocks or random IDs.
- **Source:** GOV
- **Enforced by:** review:Do use cases obtain time and IDs only from injected Clock and IdGenerator ports, with deterministic tests?
- **Gate:** G2

### SOL-028 — Avoid global mutable state and singletons
- **Level:** MUST NOT
- **Rule:** Rust server, engine and Dart code MUST NOT use global mutable state or singleton services; the metrics registry is the sole exception. EngineRuntime is an explicitly owned handle, and Riverpod owns dependencies within its scope.
- **Why:** State and resource lifetimes stay explicit and independently testable.
- **Source:** ADR-018 (`prj-docs/02_architecture_and_decisions.md:257`); ADR-021; GOV
- **Enforced by:** review:Is mutable state owned by injected services or provider scopes, with no singleton except the metrics registry?
- **Gate:** G0

### SOL-029 — Use Riverpod for Dart dependency injection
- **Level:** MUST NOT
- **Rule:** Dart dependency injection MUST NOT use service locators, including `get_it`; it uses Riverpod providers and explicit provider overrides for substitutions.
- **Why:** Dependencies remain visible in provider wiring rather than hidden global lookups.
- **Source:** ADR-021; GOV
- **Enforced by:** review:Are Dart dependencies supplied through Riverpod, with no get_it dependency or service-locator calls?
- **Gate:** G6

Relay example (composition roots select implementations):
```text
Rust server bootstrap.rs -> services with database ports, Clock and IdGenerator
Rust EngineRuntime::start -> engine with storage and networking port implementations
Dart main.dart -> ProviderScope(overrides: production interface implementations)
Dart test root -> ProviderScope(overrides: contract-tested fake implementations)
```

## Anti-patterns (rejected)

### SOL-030 — Reject god services
- **Level:** MUST NOT
- **Rule:** Rust services and Dart notifiers or repositories MUST NOT aggregate unrelated use cases spanning module or feature ownership, such as authentication, messaging, retention and UI navigation in one service.
- **Why:** A named service must retain one reason to change.
- **Source:** doc 04 §3 (`prj-docs/04_repository_structure.md:166`); GOV
- **Enforced by:** review:Does each service, notifier and repository stay within one module or feature responsibility?
- **Gate:** G0

### SOL-031 — Reject leaky database ports
- **Level:** MUST NOT
- **Rule:** Port return types MUST NOT expose `sqlx` or `rusqlite` rows, errors or other database-library types, including inside result wrappers; adapters map them to domain or application-owned values and errors.
- **Why:** Application callers stay independent of database implementation types.
- **Source:** doc 04 §2 (`prj-docs/04_repository_structure.md:143`); doc 02 §7 (`prj-docs/02_architecture_and_decisions.md:326`)
- **Enforced by:** review:Are every port's return values and errors free of sqlx and rusqlite types through all wrappers?
- **Gate:** G2

### SOL-032 — Reject a trait for every struct
- **Level:** MUST NOT
- **Rule:** Code MUST NOT introduce a trait-per-struct abstraction with only one implementation and no test-double need; use the concrete type instead. Required ports describe application roles rather than mechanically mirroring structs.
- **Why:** Keeps APIs small without removing the ports needed for inversion.
- **Source:** doc 04 §5 (`prj-docs/04_repository_structure.md:240`); ADR-002 (`prj-docs/02_architecture_and_decisions.md:118`); GOV
- **Enforced by:** review:Does each new struct-mirroring trait have multiple implementations or a test-double need?
- **Gate:** G0

### SOL-033 — Reject I-prefixed interface names
- **Level:** MUST NOT
- **Rule:** Rust traits and Dart interface types MUST NOT use the `I*` interface-prefix convention, such as `IMessageReader` or `IPushSender`; name the role `MessageReader` or `PushSender`.
- **Why:** Names describe the capability rather than repeating its type category.
- **Source:** GOV
- **Enforced by:** review:Do trait and interface names describe roles without an I interface prefix?
- **Gate:** G0

## New decisions introduced by this file

- SOL-001 — One reason to change per module or crate makes ownership reviewable.
- SOL-002 — One use case per service method preserves atomic send orchestration.
- SOL-003 — Restricting handlers to transport work centralizes business authorization.
- SOL-004 — Rendering-only widgets keep side effects in application actions.
- SOL-005 — Notifier and repository roles assign UI state and mapping explicitly.
- SOL-006 — The 400-line handwritten-file guideline flags mixed responsibilities.
- SOL-007 — The 60-line function guideline prompts use-case review.
- SOL-008 — Trait-based WakeBus substitution leaves calling use cases unchanged.
- SOL-009 — PushSender separates provider implementations from server callers.
- SOL-010 — A RetentionJob trait list separates jobs from their scheduler.
- SOL-012 — Growing public enums use non_exhaustive for downstream compatibility.
- SOL-013 — Dart adapter substitution changes wiring rather than feature callers.
- SOL-014 — Every Rust port implementation proves the same documented contract.
- SOL-015 — Fakes pass shared contracts so tests preserve adapter guarantees.
- SOL-016 — Implementations cannot impose stronger caller preconditions.
- SOL-017 — Implementations cannot weaken documented guarantees or errors.
- SOL-018 — Shared Dart contracts make repository and platform overrides substitutable.
- SOL-019 — Reader and writer roles constrain repository capabilities.
- SOL-020 — The five-method trait guideline keeps roles narrow.
- SOL-022 — Feature repositories expose only their callers' operations.
- SOL-023 — Application services depend on ports rather than concrete adapters.
- SOL-024 — Server bootstrap.rs is the sole service-wiring root.
- SOL-025 — EngineRuntime::start is the sole engine-wiring root.
- SOL-026 — main.dart ProviderScope overrides select Flutter implementations.
- SOL-027 — Injected Clock and IdGenerator ports make time and identity deterministic.
- SOL-028 — Explicit ownership replaces mutable globals and singleton services, except metrics.
- SOL-029 — Riverpod is Dart's DI mechanism; service locators are excluded.
- SOL-030 — Rejecting god services protects module and feature ownership.
- SOL-032 — Struct-mirroring traits need multiple implementations or a test-double need.
- SOL-033 — Role names replace the I-prefixed interface convention.
