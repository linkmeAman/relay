# Account deletion

`RELAY_DELETION_ON_OWNER_ONLY_SERVER=true` enables account deletion only for a
private server whose owner is its sole user (ADR-070). It defaults to `false`;
other values are rejected. This limited setting does not provide ADR-062's
external deletion journal or restore replay and must not be used on a public
server or one with other users.

Run exactly one server process while the setting is on. Only the process that
deletes an account closes its open connections; a second one would keep them.

First migrate the database, then upgrade the server to this version, then update
the app to support whole-author parked events, and only then enable the setting. Older apps receive an update-required error and WebSocket close 4003.
Once jobs exist, this compatibility requirement remains even with the setting off.
Turning the setting off stops new deletions only; existing jobs continue.

Watch `relay_deletion_open_jobs`, `relay_deletion_oldest_open_job_seconds` and
`relay_deletion_failed_batches_total`. Investigate an open job older than 24 hours.
The alert rules are in `infrastructure/monitoring/prometheus/alerts.yml`.
Restoring an older backup brings the account back: delete it again.
