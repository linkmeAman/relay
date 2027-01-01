# HTTP error catalogue

Relay HTTP responses use a fixed error body shape:

```json
{ "code": "<snake_case>", "message": "..." }
```

## Error codes

| Code | HTTP status | When | Endpoints |
|---|---|---|---|
| `invalid_request` | 400 | Malformed or invalid request body or field (for example a code that is not six digits, or a password outside the 10-128 scalar policy), or a missing, `null` or wrong-typed required field, such as `new_password` on verify (ADR-051; the optional `handle` may be omitted, and `null` counts as omitted) | All JSON endpoints (`POST /v1/auth/*`), `PUT /v1/contacts/{user_id}/block`, `DELETE /v1/contacts/{user_id}/block`, `GET /v1/contacts/blocked`, `POST /v1/conversations/{id}/report`, `/v1/matching/membership*` |
| `invalid_code` | 400 | Wrong, expired, burned, used, or no active code issued, an already-verified account on verify, or an unknown or deleted email (one uniform body, ADR-031) | `POST /v1/auth/verify-email`, `POST /v1/auth/password-reset/confirm` |
| `invalid_credentials` | 401 | Unknown handle, unverified handle, or wrong password (uniform response, ADR-050) | `POST /v1/auth/login`, `POST /v1/me/deletion` |
| `unauthorized` | 401 | Missing, invalid or expired access token | Bearer endpoints (`POST /v1/auth/logout`, `GET /v1/me`, `POST /v1/me/deletion`, `GET /v1/devices`, `DELETE /v1/devices/{id}`, `POST /v1/conversations/direct`, `GET /v1/conversations`, `GET /v1/conversations/{id}`, `GET /v1/conversations/{id}/messages`, `POST /v1/conversations/{id}/report`, `PUT /v1/contacts/{user_id}/block`, `DELETE /v1/contacts/{user_id}/block`, `GET /v1/contacts/blocked`, matching paths) |
| `token_reused` | 401 | A rotated refresh token was reused; its family is revoked. ADR-081 excepts eligible retries within five minutes while the linked successor is unused. | `POST /v1/auth/refresh` |
| `email_not_verified` | 403 | Legacy catalog code; `POST /v1/auth/login` no longer emits this status under ADR-050 | — |
| `deletion_unavailable` | 403 | This server does not offer account deletion; nothing was deleted | `POST /v1/me/deletion` |
| `matching_unavailable` | 403 | Matching is unavailable to the signed-in caller | Matching paths other than status |
| `not_found` | 404 | The referenced device, conversation, or open membership does not exist or is inaccessible, or the direct-conversation peer is unavailable | `DELETE /v1/devices/{id}`, `POST /v1/conversations/direct`, `GET /v1/conversations/{id}`, `GET /v1/conversations/{id}/messages`, `POST /v1/conversations/{id}/report`, `PUT /v1/contacts/{user_id}/block`, `/v1/matching/membership/{id}*` |
| `handle_taken` | 409 | The handle is already claimed by a verified account | `POST /v1/auth/register`, `POST /v1/auth/verify-email` (post-proof only, ADR-050) |
| `device_limit` | 409 | The user already has the maximum number of active devices | `POST /v1/auth/login` |
| `stale` | 409 | The request referenced an outdated membership generation | `PUT /v1/matching/membership/{id}/profile`, `PUT /v1/matching/membership/{id}/paused`, `PUT /v1/matching/membership/{id}/introductions` |
| `rate_limited` | 429 | Too many requests from this client, counted over a rolling window: 10 login attempts per 15 minutes per (handle, IP), and after the nth wrong-credential failure of that (handle, IP) in the window the next attempt waits `min(2^(n-1), 30)` seconds, and only one attempt per (handle, IP) is processed at a time (`SEC-018`, ADR-047), 5 registration requests per hour per IP (`SEC-019`), 20 WebSocket connects per minute per IP (`SEC-021`), 30 block or unblock requests per minute per authenticated person, 10 chat reports per hour and 30 per day per account, 5 account deletion requests per 15 minutes per account, 60 matching status requests per minute per account, and per-account matching limits (120 reads/min, 30 changes/min, 60 answers/min, 10 joins/hr). Carries a `Retry-After` header. | `POST /v1/auth/login`, `POST /v1/auth/register` (every request counts, checked before the body is read), `GET /v1/ws` (refused before the upgrade and before the token check), `PUT /v1/contacts/{user_id}/block`, `DELETE /v1/contacts/{user_id}/block`, `GET /v1/matching/status`, `/v1/matching/membership*`, `POST /v1/me/deletion`, `POST /v1/conversations/{id}/report` |
| `internal` | 500 | Unexpected server error | Any endpoint |

`POST /v1/auth/verify-email/resend` and `POST /v1/auth/password-reset/request`
always answer `202`, whether or not the account exists, is verified or is inside
the resend limits (ADR-031, ADR-051).

`POST /v1/auth/verify-email` takes `{email, code, new_password, handle?}` and
answers an empty `204`; it issues no session. `handle_taken` there leaves the
account pending and the code usable within its original expiry and attempts.
`POST /v1/auth/password-reset/confirm` takes `{email, code, new_password}` and
never verifies a pending account.

## Rules for clients

- The response status is determined by the code (see table above); the body is always
  `{ "code", "message" }` with `content-type: application/json`.
- Unknown codes remain readable as strings in the error body; older Relay network clients treat an unrecognized code as a decode error.
- Messages are fixed strings and never echo user input (SEC-001). They may be reworded at any
  time. **Clients must branch on `code`, never on `message`.**
- `internal` carries no payload beyond its fixed "internal error" message; the failure cause is
  logged server-side only and never returned to the client.
- `rate_limited` always comes with a standard `Retry-After` header: whole seconds, rounded up,
  at least 1. It is the HTTP carrier of the WebSocket `retry_after_ms` hint; clients wait at
  least that long before retrying. The wait is:
  - registration, WebSocket connects, contact changes and matching status: the time until the oldest counted request leaves the
    window;
  - login: the longest that applies of the time until the oldest counted attempt leaves the
    window and the failure delay after the latest wrong-credential failure; or 1 s while
    another login attempt for the same (handle, IP) is still being processed (one at a time);
  - any of them, for a client the server is not yet tracking while its tracking table is full:
    the time until the next cleanup of expired entries (at most 1 s).
- Every admitted login attempt counts, whatever its outcome, and unknown handles fail and wait
  exactly like wrong passwords, so neither limit says anything about whether a handle exists.
  A request refused with `rate_limited` is not counted.

This catalogue is implemented by `relay_server::transport::http::error::ApiError` and the
`ApiJson` extractor (`transport::http::extract`), which maps every body-parsing rejection to
`invalid_request`.

A deleted account cannot be resolved by handle, including its placeholder; these lookups return `404 not_found`.
