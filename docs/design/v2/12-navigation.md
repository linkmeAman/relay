# 12 — Navigation and information architecture

## 1. Mental model (what a first-time user should understand without help)

```
 Signed out                                     Signed in
 ──────────                                     ─────────
 Boot ─▶ Welcome ─┬─▶ Sign up (3 steps + code) ─▶ Chats (home) ──▶ Chat with @asha ──▶ Chat info
                  │                                  │  ▲
                  └─▶ Sign in ─┬─▶ Forgot password   │  └── New chat (FAB)
                               └─▶ Verify email      │
                                                     └─▶ You (avatar) ─┬─▶ Devices
                                                                       └─▶ Settings ─▶ Licenses
```

- **One home:** Chats. Everything is at most 2 taps from it.
- **One place for a chat:** the picture and name on top of a chat open **Chat info**. The three-dot button next to it leads there too.
- **One way to start:** the "New chat" button. The empty state points to it too.
- **One place for "me":** your avatar in the top-right of Chats opens **You**. That screen holds your profile, devices, settings and sign out.
- No bottom bar, drawer or tabs in v2 (ADR-030).

## 2. Route table (`app/router/routes.dart`, all constants, UIA-031)

| Name const | Path | Screen widget (feature/presentation/screens) | Feature | Page type | Who may see it |
|---|---|---|---|---|---|
| `boot` | `/` | `BootScreen` | auth | fade-through | while `SessionStatus.unknown` |
| `welcome` | `/welcome` | `WelcomeScreen` | auth | fade-through | signed out |
| `signUp` | `/sign-up` | `SignUpScreen` (steps 1–4 inside) | auth | shared-axis | signed out |
| `signIn` | `/sign-in` | `SignInScreen` | auth | shared-axis | signed out |
| `verifyEmail` | `/verify-email?email=` | `VerifyEmailScreen` (the "verify later" path) | auth | shared-axis | signed out |
| `forgotPassword` | `/forgot-password` | `ForgotPasswordScreen` | auth | shared-axis | signed out |
| `resetPassword` | `/reset-password?email=` | `ResetPasswordScreen` (code + new password) | auth | shared-axis | signed out |
| `restore` | `/restore` | `RestoreScreen` | auth | fade-through | `restoreFailed` |
| `updateRequired` | `/update-required` | `UpdateRequiredScreen` | auth | fade-through | any (see §5) |
| `chats` | `/chats` | `ChatsScreen` | chat | fade-through (on entry) | signed in |
| `newChat` | `/chats/new` | `NewChatScreen` | chat | platform drill-down | signed in |
| `conversation` | `/conversations/:conversationId` | `ConversationScreen` | chat | platform drill-down | signed in |
| `chatInfo` | `/conversations/:conversationId/info` | `ChatInfoScreen` | chat | platform drill-down | signed in |
| `reportSent` | `/conversations/:conversationId/reported` | `ReportSentScreen` | chat | platform drill-down | signed in, only with the server's answer to a report |
| `you` | `/you` | `YouScreen` | profile | platform drill-down | signed in |
| `devices` | `/you/devices` | `DevicesScreen` | devices | platform drill-down | signed in |
| `settings` | `/you/settings` | `SettingsScreen` | settings | platform drill-down | signed in |
| `look` | `/you/settings/look` | `LookScreen` | settings | platform drill-down | signed in |
| `licenses` | `/you/settings/licenses` | `LicensesScreen` (wraps Flutter's `LicensePage`) | settings | platform drill-down | signed in |

- `conversation` is a **top-level** route whose path is exactly `/conversations/:conversationId` (UIA-034 push deep link). `chatInfo` and `reportSent` are nested in it, so a page opened directly has its chat below. The guard allows exactly one of these segments after the ID; every other path behind a chat goes to Chats. `newChat`, `devices`, `settings` and `licenses` are nested routes. Old paths `/login`, `/register`, `/home…` and `/check-email` are removed; update the tests that used them (ground rules §5).
- Remove `HomeShell` and its bottom bar. `ChatsScreen` becomes a full screen with its own `RelayScaffold`.
- The Server sheet, dialogs and snackbars are not routes.

## 3. Redirect guard (`app/router/app_router.dart`, UIA-033)

Driven by `sessionControllerProvider` (`refreshListenable` as today).

| Session status | Current location | Redirect to |
|---|---|---|
| `unknown` | anything | `/` (boot) |
| `signedOut` | `/`, `/restore` or any signed-in route | `/welcome`. Keep `?email=` only for the auth routes that use it. |
| `signedOut` | a signed-out route | stay |
| `signedIn` | `/`, `/restore` or any signed-out route | `/chats` |
| `signedIn` | a signed-in route | stay |
| `restoreFailed` | anything but `/restore` | `/restore` |
| (any) `updateRequired` flag | anything but `/update-required` | `/update-required` |

- `initialLocation` is `/`. The boot screen shows the brand while `restore()` runs. The login screen no longer flashes.
- **Sign-up exception:** while `SignUpScreen` runs its final auto sign-in (step 4 → signed in), the guard's `signedIn → /chats` replaces the stack. That is intended.
- A remote sign-out (close 4002, `engine.signedOutStream`) moves the status to `signedOut` with failure `unauthorized`. The guard sends the user to `/welcome`, and Welcome shows the banner "This device was signed out." (UID-021).

## 4. Moving around (UIA-035: names only, never `Navigator.push` with anonymous routes)

| From → To | Call | Back behaviour |
|---|---|---|
| Boot → Welcome or Chats | guard only | none (root) |
| Welcome → Sign up / Sign in | `context.pushNamed` | back returns to Welcome |
| Sign in → Forgot password / Verify email | `pushNamed` | back to Sign in |
| Forgot password → Reset password | `pushReplacementNamed` with `?email=` | back to Sign in |
| Sign up step N → N+1 | internal step state (not routes) | system back = previous step (`PopScope(canPop: step == 1)`). On step 4 (code), back shows a dialog (`design/13` §4.4). |
| Any auth → Chats | guard after `signedIn` | the stack is replaced; back from Chats exits the app |
| Chats → Conversation | `pushNamed(conversation, pathParameters: {conversationId})` | back to Chats |
| Conversation → Chat info | `pushNamed(chatInfo, pathParameters: {conversationId})`, only while the router says that this chat is on top | back to the same chat: unsent text, reading place and running sends are as before |
| Chat options or Chat info → Report sent | `pushNamed(reportSent, …, extra: blocked)` after the server's answer; without that answer, for example from a link, the route gives the chat | back to where the report began; "Back to Chats" runs `goNamed(chats)` |
| Chats → New chat | `pushNamed(newChat)` | back to Chats |
| New chat → Conversation | `pushReplacementNamed(conversation, …)` | back to **Chats**, not New chat |
| Conversation opened with no stack (cold deep link, later push) | — | leading back button and system back run `context.canPop() ? pop() : goNamed(chats)` |
| Chats → You → Devices / Settings → Licenses | `pushNamed` | standard |
| You → Sign out | confirm dialog, then `logout()` | the guard moves to `/welcome` |

- **Android predictive back:** add `android:enableOnBackInvokedCallback="true"` to `<application>` in `AndroidManifest.xml`. Use `PopScope`, never `WillPopScope`. Use `canPop: false` only where §4 says so, or where a form has unsaved input that would be lost (sign-up steps 2–3 only).
- **Pages over a chat:** `PageStackObserver` (`app/router/`), given to the one router, knows which page lies over which. A page counts until its route has completed, so also while it closes. An open chat uses it to stop marking messages as read (`design/14` §3.2). Sheets, dialogs and menus are not pages.
- **One info page:** ask the router whether the chat is on top, and don't wait for the result of the push: after a router refresh that result never comes.
- **Chat to chat:** the router gives `ConversationScreen` the conversation ID as its key, so one chat never takes over the state of another.
- **iOS:** keep the edge swipe working. No full-width horizontal gestures on any screen.

## 5. System states and where they surface

| Engine / session event | UX |
|---|---|
| Not live for more than 2 s | `RelayConnectionBanner` under the app bar on Chats and Conversation (UID-018). The phase maps from `ChatSyncState.state`: `connecting` → "Connecting…", `catching_up` → "Updating…", `offline` → "Waiting for network…". `reset_required` → "Updating…" (the engine resets on its own). |
| Close codes 4001/4008/4009/4010 | Silent (UID-023). Nothing new on screen besides the banner rules above. |
| Three rejected connections after a refresh (`4001` or upgrade `401`), or a third snapshot reset without progress in between (ADR-056) | No sign-out, no redirect and no modal (ADR-042, UID-023). The engine stops; after the 2 s threshold the `RelayConnectionBanner` reads "Can't connect – Retry". The strip is a button (48 dp, hint "Retry") that calls `chatReconnect`; the engine stays stopped until then or until a lifecycle resume, which both start a fresh count. `ChatSyncState.state == "connection_failed"` becomes `ConnectionPhase.connectionFailed`. |
| Close 4002, session revoked | Local sign-out, then Welcome with "This device was signed out." (UID-021) |
| Close 4012, replaced by a newer connection of this device | No sign-out and no redirect (ADR-040). After the 2 s threshold the `RelayConnectionBanner` reads "This device connected elsewhere. Tap to reconnect." The strip is a button (48 dp, hint "Reconnect") that calls `chatReconnect`; the engine stays stopped until then or until a lifecycle resume. `ChatSyncState.state == "replaced"` becomes `ConnectionPhase.replaced`. |
| Close 4003, unsupported version | `UpdateRequiredScreen`, blocking (UID-022): "Update required. This version of Relay can't talk to the server any more. Install the latest version to keep chatting." No retry. **Wiring (built in P0 §F):** the engine stops reconnecting, `ChatSyncState.state == "update_required"` becomes `ConnectionPhase.updateRequired`, and an app-level provider sets the router's `updateRequired` flag. |
| `restoreFailed` | `RestoreScreen`: retry and "Sign out" (`design/15`). |
| Storage errors (`storage`) | Chats error state with the text "Your local data couldn't be opened." Retry, plus a "Sign out" action as an escape hatch. |

## 6. Feature folders after P2 (ADR-030 §6)

```
lib/features/
  auth/      data/ application/ presentation/{screens,widgets}   # boot, welcome, sign-up, sign-in, verify, forgot, reset, restore, update-required, server sheet
  chat/      data/ application/ presentation/{screens,widgets}   # chats, new chat, conversation (+ composer, jump-to-latest)
  profile/   data/ application/ presentation/screens             # You hub (uses GET /v1/me via bridge account_me)
  devices/   data/ application/ presentation/screens             # devices list + revoke
  settings/  data/ application/ presentation/screens             # settings, about, licenses, technical details
```

- **No feature imports another feature** (UIA-010, enforced by the checker).
- **Sign-out and server URL cross feature lines.** Sign-out lives in `auth/application/session_controller.dart`; the server URL in `services/secure_storage`. Profile and Settings receive callbacks (`onSignOut`) and values (`serverUrl`) injected by `app/router/app_router.dart`, the same way `HomeShell(onSignOut:)` works today. Settings may read the server URL through its own data repository over `SessionStore`, since services may be imported by features.
- **Where the current code moves:**
  - Devices move out of `settings` into `devices`: `DevicesRepository` with `list()` and `revoke(id)`, a controller and the screen.
  - The handle-lookup panel is **deleted**. New chat covers it. Port the lookup tests' behaviour into the New chat tests: not-found and self.
  - `HomeController` is split. Profile gets `ProfileController` (me). Settings gets `TechnicalDetailsController` (whoami ids).
