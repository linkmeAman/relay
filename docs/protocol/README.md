# Protocol fixtures

The JSON fixtures are golden examples of version 1 wire frames from
`prj-docs/03_technology_stack.md` §3. Protocol tests deserialize and
serialize them to detect compatibility changes.

Changing or removing an existing fixture is a compatibility event: the PR
must carry the `compat` label and document its impact on deployed clients
(PRO-005).
