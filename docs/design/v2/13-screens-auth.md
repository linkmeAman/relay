# 13 — Auth screens (feature `auth`)

> Auth identity, sign-in recovery, verification/password choice, handle retries and reset copy: **changes with ADR-050/051 at the cutover**; implementation PRs will rewrite the affected sections.

Conventions for every screen file:
- The **Copy** tables give the ARB key and the English text. Add keys to `lib/core/l10n/app_en.arb` with an `@key` description. Reuse an existing key only when its English text is identical. Placeholders use ICU (`{email}`).
- **Errors:** each screen lists its error mapping. Mapping lives in `core/errors/relay_error_text.dart` (UID-041), extended with a screen-context parameter where the same code needs different text (for example `RelayErrorContext.signIn`).
- **Layout:** `RelayScaffold(width: form)`, gutters `xl`. The primary CTA goes in `bottomBar` (pinned, keyboard-aware). `AutofillGroup` wraps the fields.
- **Tests:** one widget test file per screen in `test/features/auth/presentation/` covering every state listed, the 200% text scale, semantics and reduced motion where animated (UID-039).

---

## 1. BootScreen (`/`)

**Purpose:** a seamless continuation of the native splash while the session restores.

```
┌──────────────────────────┐
│                          │   background: brandSplash (ember light / warm ink dark)
│                          │
│           (r•)           │   RelayMark(size: 288) = the 108-unit viewport at 288 dp (glyph ≈128 dp), brandGlyphOnSplash; identical to the native splash (design/16 §5)
│                          │
│                          │
│        ◌ Getting ready…  │   only after 1.5 s: compact RelayLoadingView, onPrimary-ish text (use brand pair)
└──────────────────────────┘
```

- No buttons. Status bar icons are light on ember and dark on warm ink (`SystemUiOverlayStyle` via `AnnotatedRegion` in `core/ui`).
- If the engine start or restore throws anything, the session becomes `signedOut` or `restoreFailed`. The guard leaves; the boot screen never stays on screen indefinitely. After a hard 10 s timeout, the session controller treats it as `restoreFailed` with `network`.
- Copy: `bootLoading` "Getting things ready…"
- Tests: renders the mark; no spinner before 1.5 s, spinner after; the guard leaves on each status.

## 2. WelcomeScreen (`/welcome`)

```
┌──────────────────────────┐
│                          │
│     [handoff illus.]     │   RelayIllustration.handoff 160 dp (mark draws in once; static if reduced)
│                          │
│  relay                   │   RelayWordmark height 28, left-aligned
│  Pass it on.             │   displaySmall
│  Private one-to-one      │   bodyLarge onSurfaceVariant
│  chats that always get   │
│  there.                  │
│                          │
│ [   Create account    ]  │   RelayButton primary large expand
│ [ I already have an account ] │ RelayButton text large expand
│                          │
│   ⓢ relay.example.com ›  │   server chip (labelMedium, dns_rounded); tap → Server sheet
└──────────────────────────┘
```

- **Banners** (top, above the illustration, only when relevant):
  - The session failure is `unauthorized` after a remote sign-out: `RelayBanner(info, "This device was signed out. Sign in again to keep chatting.")` (UID-021).
- **Server chip:**
  - Shows the host and port of the saved server.
  - When no valid server is saved (a release build with no default, or an `http` URL in a release build), it shows `warning_rounded` and "Set server". Both CTAs then open the Server sheet first and continue to their route after a successful save.
- Copy:

| Key | Text |
|---|---|
| `welcomeTitle` | Pass it on. |
| `welcomeBody` | Private one-to-one chats that always get there. |
| `actionCreateAccount` | Create account |
| `actionHaveAccount` | I already have an account |
| `welcomeServerChip` | Server: {host} |
| `welcomeServerMissing` | Set server |
| `bannerDeviceSignedOut` | This device was signed out. Sign in again to keep chatting. |

- Tests: both CTAs navigate; the chip opens the sheet; a missing server forces the sheet before navigating; the signed-out banner; reduced motion draws the mark static.

## 3. Server sheet (`auth/presentation/widgets/server_sheet.dart`, `RelaySheet`)

- **Title** `serverSheetTitle` "Server".
- **Body** `serverSheetBody` "Relay connects to the server you choose. Ask the person who runs your Relay server for its address."
- **Field** `fieldServerAddress` "Server address", hint `https://relay.example.com`, URL keyboard, prefilled with the current value.
- **Validation (on Save):**
  - The value must parse as an absolute `http`/`https` origin with a host, and no path other than `/`, no query and no fragment. Otherwise show `validationServerFormat` "Enter an address like https://relay.example.com".
  - In release builds (`kReleaseMode`) only `https` is allowed. Otherwise show `validationServerHttps` "Use an https:// address."
  - Trim whitespace and trailing slashes.
- **Save:** `RelayButton primary` "Save". It calls `sessionController.saveServerUrl`, which restarts the engine (existing behaviour). On error, show the mapped text in the field's error row. On success, close the sheet and show `RelaySnackbar` "Server saved."
- Available only while **no session is stored** (the Welcome and Sign-in chips). `saveServerUrl` refuses otherwise (P0 §B: a session is bound to its server, so refresh tokens never go to another server). Signed-in users see the server read-only in Settings.
- Tests: format errors; https-only in release mode (inject the mode through a constructor parameter for tests); save success and failure.

## 4. SignUpScreen (`/sign-up`): 4 steps on one route

One route, one `autoDispose` controller (`signUpControllerProvider`) holding `step`, `handle`, `email`, `busy`, `failure` and `phase` (`form | code | verified`). The password lives **only** in a `TextEditingController` inside the screen's `State` (UID-034/044). It is never in the provider and never logged. Steps change with `RelaySharedAxis` (forward on Next, reverse on back).

Common to steps 1–3:
- The top bar has a back arrow (tooltip "Back") and `RelayStepProgress(step, 3)` with the semantics label "Step {n} of 3".
- `RelayStepHeader` gives the question and helper text.
- There is one field, autofocused.
- The bottom CTA is "Next" (step 3: "Create account"), disabled until the local validation passes.
- Validation runs **when the field loses focus or on submit**. After the first error, it re-validates live as the user types. There are no errors while typing first time.

### 4.1 Step 1: Username

| Element | Spec |
|---|---|
| Title | `signUpHandleTitle` "Pick your username" |
| Body | `signUpHandleBody` "Friends find you by it. It can't be changed later." |
| Field | `RelayTextField(label: fieldUsername "Username", prefixText "@", autofillHints: [newUsername], formatter [a-zA-Z0-9_], lowercase on input, maxLength 32)` |
| Helper | `signUpHandleHelper` "3–32 characters: letters, numbers and _" |
| Errors | local: `validationHandleInvalid` (existing). Server `handle_taken` → `errorHandleTaken` "@{handle} is taken. Try another." |

### 4.2 Step 2: Email

| Element | Spec |
|---|---|
| Title | `signUpEmailTitle` "What's your email?" |
| Body | `signUpEmailBody` "We'll send a 6-digit code to confirm it's you. Nobody else sees your email." |
| Field | `RelayTextField(label: fieldEmail, keyboard email, autofillHints [email])` |
| Errors | `validationEmailInvalid` "That doesn't look like an email address." (same rules as the server: one `@`, a non-empty local part, a domain with an inner `.`, at most 254 characters, no spaces) |

### 4.3 Step 3: Password

| Element | Spec |
|---|---|
| Title | `signUpPasswordTitle` "Create a password" |
| Body | `signUpPasswordBody` "Use at least 10 characters. A short sentence works great." |
| Field | `RelayTextField(label: fieldPassword, obscure, toggle, autofillHints [newPassword], textInputAction done)`. No confirm field (the reveal toggle replaces it). |
| Live rule | Under the field, `auth/presentation/widgets/password_rule.dart`: `check_circle_rounded` (success) or `radio_button_unchecked_rounded` (onSurfaceVariant) plus `passwordRuleLength` "At least 10 characters". This one **does** update live while typing (rule checklist, not an error). Above 128 characters: `validationPasswordTooLong` "That's too long. Use 128 characters or fewer." |
| CTA | `actionCreateAccount` "Create account" → `register(handle, email, password)` |
| Server errors | `handle_taken` → animate back to step 1 with the error · `invalid_request` → `errorCheckDetails` "Something in your details isn't right. Check them and try again." (banner) · `network` → `errorServerUnreachable(address)` (existing) banner with a "Server" action that opens the sheet · `internal`/`unknown` → `errorGeneric` "Something went wrong on our side. Try again." |

On `202`, advance to step 4. The account exists from now on.

### 4.4 Step 4: Code (`phase: code`)

```
┌──────────────────────────┐
│ ←                        │   no progress bar
│        [inbox illus.]    │   96 dp
│  Check your inbox        │   headlineLarge
│  Enter the 6-digit code  │   bodyLarge
│  we sent to a•••@gmail.com
│                          │
│  [ 4 ][ 8 ][ 3 ][  ][  ][  ]   RelayCodeField (auto-submit on 6th digit)
│  ⚠ That code didn't match…│   error row (when any)
│                          │
│  (Paste)  (Open email app)│  RelayButton.tonal small pair (Open email only if available)
│                          │
│  Resend code in 0:42     │   text; becomes RelayButton.text "Resend code" at 0:00
│  Wrong email? Start over │   RelayButton.text
└──────────────────────────┘
```

| Element | Spec |
|---|---|
| Title / body | `codeTitle` "Check your inbox" / `codeBody` "Enter the 6-digit code we sent to {maskedEmail}." Mask: first character of the local part, `•••`, then `@domain` (`a•••@gmail.com`). Implement it in `auth/application/mask_email.dart` with unit tests. |
| Code field | `RelayCodeField(semanticsLabel: codeFieldLabel "6-digit code")`. `onCompleted` → `verify(email, code)`; the field is disabled while busy and the CTA shows loading. |
| CTA (bottom) | `actionVerify` "Verify", enabled when 6 digits are entered (for users who didn't trigger auto-submit, for example after editing). |
| Paste | `actionPaste` "Paste". Reads the clipboard **only on tap**. If it has 6 or more digits, fill and submit; otherwise snackbar `codePasteNone` "No code found on the clipboard." |
| Open email app | `actionOpenEmail` "Open email app". Calls `services/mail_app/mail_app_launcher.dart` (method channel `relay/mail_app`, `open()` returns bool; Android: `Intent.makeMainSelectorActivity(ACTION_MAIN, CATEGORY_APP_EMAIL)` with `FLAG_ACTIVITY_NEW_TASK`). Hidden when `isAvailable()` is false. iOS returns false in v2. |
| Resend | A countdown starts at **60 s** when step 4 begins and after each resend (matches the server cooldown, ADR-031). Text: `codeResendIn` "Resend code in {time}" (m:ss, tabular). Then `actionResendCode` "Resend code" → `resend(email)` → snackbar `codeResent` "If that email needs a code, a new one is on its way." The timer lives in the screen `State`, uses `Timer.periodic`, and is cancelled on dispose. |
| Start over | `actionStartOver` "Wrong email? Start over" → `RelayDialog.confirm(title: startOverTitle "Start over?", body: startOverBody "@{handle} stays reserved for the email you entered, so you'll pick a new username.", confirm "Start over", cancel "Cancel")` → reset the controller to step 1 with empty fields. |
| Errors | `invalid_code` (the server uses this one code for wrong, expired, used-up or unknown; ADR-031) → `errorInvalidCode` "That code didn't work. Check it, or send a new one." Then shake, heavy haptic, clear the field and refocus. The "Send a new code" text button (`actionSendNewCode`) sits directly under the error and is enabled when the resend countdown is at 0; otherwise it shows the countdown. · `network` / `internal` as in step 3. |
| Back | `PopScope(canPop: false)` → `RelayDialog.confirm(title: verifyLaterTitle "Verify later?", body: verifyLaterBody "Your account is created. You can enter a code later from Sign in.", confirm "Verify later", cancel "Stay")` → confirm: `goNamed(welcome)`. |

### 4.5 Verified (`phase: verified`)

- Show `RelayIllustration.success` (96), `verifiedTitle` "You're verified." and a medium haptic for at least 800 ms. Meanwhile call `sessionController.login(handle, password)` automatically.
- **Success:** the guard goes to `/chats`, with the first-run empty state (`design/14` §1).
- **Failure:** `goNamed(signIn, queryParameters: {handle, verified: '1'})`. Sign in shows `bannerVerifiedSignIn` "Email verified. Sign in to continue." with the handle prefilled. The password is not carried over.
- Clear the password controller on leaving.

### 4.6 Tests (SignUp)

- Each step's validation timing (no error before blur or submit).
- Next disabled until valid.
- `handle_taken` returns to step 1 with the error.
- Back moves between steps, and the step 4 dialog appears.
- Code auto-submits once.
- `invalid_code` clears and refocuses.
- After `invalid_code`, the "Send a new code" button appears and follows the countdown.
- Resend countdown (fake async).
- Paste works with 6 digits and fails gracefully otherwise.
- The open-email button is hidden when unavailable.
- Success runs auto-login and navigates.
- Auto-login failure goes to sign-in with the banner.
- The password never appears in provider state (assert the state's `toString` and fields).
- 200% text on every step.

## 5. SignInScreen (`/sign-in?handle=&verified=`)

```
┌──────────────────────────┐
│ ←                        │
│  Welcome back            │   headlineLarge
│  Sign in with your       │   bodyLarge
│  username.               │
│  [@ Username          ]  │
│  [  Password       👁 ]  │
│            Forgot password?  RelayButton.text, right-aligned
│                          │
│ [        Sign in       ] │   bottomBar primary large
│  New here? Create account│   RelayButton.text
│  Have a code? Verify email   RelayButton.text (small)
│   ⓢ relay.example.com ›  │   server chip
└──────────────────────────┘
```

| Element | Spec |
|---|---|
| Title / body | `signInTitle` "Welcome back" / `signInBody` "Sign in with your username." |
| Username | `RelayTextField(label: fieldUsername, prefix "@", autofill [username], lowercase, strips a leading "@" if pasted)` |
| Password | `RelayTextField(label: fieldPassword, obscure, toggle, autofill [password], action done → submit)` |
| Forgot | `actionForgotPassword` "Forgot password?" → `pushNamed(forgotPassword)` |
| Create account | `RelayButton.text` `signInCreateAccount` "New here? Create account" → `pushReplacementNamed(signUp)` |
| Verify link | `RelayButton.text` `signInHaveCode` "Have a code? Verify email" → `pushNamed(verifyEmail)` |
| Server chip | the same chip and sheet as Welcome (§2–3) |
| CTA | `actionSignIn` "Sign in" → `login`. Busy state on the button. |
| Errors (banner above the fields) | `invalid_credentials` → `errorInvalidCredentials` "Wrong username or password." · `email_not_verified` → `errorEmailNotVerified` "Verify your email to finish signing up." plus action "Enter code" → `pushNamed(verifyEmail)` · `device_limit` → `errorDeviceLimit` "You're signed in on 5 devices, the most Relay allows. Remove one from another phone (You → Devices), or reset your password to sign out everywhere." plus action "Reset password" → `pushNamed(forgotPassword)` · `invalid_request` → field-level local validation (shouldn't reach the server) · `network` → `errorServerUnreachable` plus a "Server" action · `internal` → `errorGeneric` |
| Banners on entry | `verified=1` → success banner `bannerVerifiedSignIn`. |
| Tests | Each error mapping, the busy state, prefilled handle, the verified banner, navigation links, 200% text. |

## 6. VerifyEmailScreen (`/verify-email?email=`): the "verify later" path

- **Title** `verifyLaterScreenTitle` "Verify your email".
- **Body** `verifyLaterScreenBody` "Enter the email you signed up with and the 6-digit code we sent."
- **Email field:** prefilled from the query.
- **Below it:** `RelayButton.text` "Send me a code" → `resend(email)`. Starts the 60 s countdown and shows the snackbar `codeResent`.
- **Code field:** `RelayCodeField`, auto-submit → `verify(email, code)`.
- **Success:** `pushReplacementNamed(signIn, queryParameters: {verified: '1'})`.
- **Errors:** same as step 4. An empty email gives `validationEmailInvalid`.
- **Tests:** the resend countdown, verify success navigation, error mappings.

## 7. ForgotPasswordScreen (`/forgot-password`)

- `RelayIllustration.inbox` (96).
- **Title** `forgotTitle` "Reset your password".
- **Body** `forgotBody` "Enter your account's email. We'll send a 6-digit code."
- **Email field.**
- **CTA:** `actionSendCode` "Send code" → `forgotPassword(email)` → always `pushReplacementNamed(resetPassword, {email})`. The server always returns 202.
- **Errors:** only `network` / `internal`, mapped as above.

## 8. ResetPasswordScreen (`/reset-password?email=`)

- **Title** `resetTitle` "Enter your code".
- **Body** `resetBody` "If an account uses {maskedEmail}, we've sent it a 6-digit code."
- **Code field:** `RelayCodeField`. On completion, move focus to the password field; **no** auto-submit.
- **New password field:** label `fieldNewPassword`, newPassword autofill, toggle, plus the `password_rule` length rule.
- **CTA:** `actionSetPassword` "Set new password" → `resetPassword(email, code, newPassword)`.
- **Resend:** the countdown pattern from step 4, using `forgotPassword(email)`.
- **Success state** (same route):
  - `RelayIllustration.success`.
  - `resetDoneTitle` "Password updated".
  - `resetDoneBody` "You've been signed out everywhere. Sign in with your new password."
  - CTA "Sign in" → `goNamed(signIn)`.
- **Errors:** `invalid_code` → `errorInvalidCode` (shake, clear only the code, show "Send a new code"); `invalid_request` → `validationPasswordLength`; `network`; `internal`.

## 9. RestoreScreen (`/restore`)

- `RelayIllustration.offline`.
- **Title** `restoreTitle` "Couldn't reach your account".
- **Body:** the mapped failure text (network → `errorServerUnreachable(address)`).
- **Buttons:**
  - Primary `actionRetry` "Try again" → `restore()`.
  - `RelayButton.text` `actionSignOut` "Sign out". It first asks `RelayDialog.confirm("Sign out of this device?", "You'll need your username and password to sign back in.")`, then `logout()`, which clears the local session even if the server is unreachable (existing behaviour).
- **No server chip here.** A stored session belongs to its server, so the server can't change until the user signs out (P0 §B). If the server moved, the user taps "Sign out" and then sets the new server on Welcome.

## 10. UpdateRequiredScreen (`/update-required`)

- `RelayIllustration.offline` and `RelayMark`.
- **Title** `errorUpdateRequired` (existing key, reworded) "Update required".
- **Body** `updateRequiredBody` "This version of Relay can't talk to the server any more. Install the latest version to keep chatting."
- No actions, no back (`PopScope(canPop: false)`). See `design/12` §5 for wiring.
