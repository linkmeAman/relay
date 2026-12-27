# 13 — Auth screens (feature `auth`)

> Target: ADR-050/051; code follows in the implementation PR.

Conventions for every screen file:
- The **Copy** tables give the ARB key and the English text. Add keys to `lib/core/l10n/app_en.arb` with an `@key` description. Reuse an existing key only when its English text is identical. Placeholders use ICU (`{email}`).
- **Errors:** each screen lists its error mapping. Mapping lives in `core/errors/relay_error_text.dart` (UID-041), extended with a screen-context parameter where the same code needs different text (for example `RelayErrorContext.signIn`).
- **Layout:** `RelayScaffold(width: form)`, gutters `xl`. The primary CTA goes in `bottomBar` (pinned, keyboard-aware). `AutofillGroup` wraps the fields.
- **Tests required (not evidence of implementation):** one widget test file per screen in `test/features/auth/presentation/` covering every state listed, the 200% text scale, semantics and reduced motion where animated (UID-039).

---

## 1. BootScreen (`/`)

**Purpose:** a seamless continuation of the native splash while the session restores.

```
┌──────────────────────────┐
│                          │   background: brandSplash (ember in every look and phone setting)
│                          │
│           (r•)           │   RelayMark(size: 288) = the 108-unit viewport at 288 dp (glyph ≈128 dp), brandGlyphOnSplash; identical to the native splash (design/16 §5)
│                          │
│                          │
│        ◌ Getting ready…  │   only after 1.5 s: compact RelayLoadingView, onPrimary-ish text (use brand pair)
└──────────────────────────┘
```

- No buttons. Status bar icons are light on ember (`SystemUiOverlayStyle` via `AnnotatedRegion` in `core/ui`).
- If the engine start or restore throws anything, the session becomes `signedOut` or `restoreFailed`. The guard leaves; the boot screen never stays on screen indefinitely. After a hard 10 s timeout, the session controller treats it as `restoreFailed` with `network`.
- Copy: `bootLoading` "Getting things ready…"
- Tests: renders the mark; no spinner before 1.5 s, spinner after; the guard leaves on each status.

## Redraw (ADR-073)

- **One arrangement for every form:** top row, feature icon, title, one or two sentences, fields, main button at the bottom.
- **Feature icons** use existing role pairs: username `areaChats`; email, code and reset key `stepNow`; passwords `stepDone`; sign in `primary`/`onPrimary`; server, restore and update `iconTile`.
- **Top row with progress** (`auth_step_bar.dart`): back arrow, `RelayStepProgress` and "Step 1 of 3" in words, heard once by a screen reader. It takes the place of the app bar and stays while the form scrolls. Sign-up has 3 steps, password recovery 2.
- **Pages with a code** say in the same paragraph what to do when no code comes (`authCodeHelp` "No code? Check your spam folder or request a new one."). Order: code, resend line, Paste and Open email app (sign-up), password, the remark about the username.
- **Server line:** `onSurfaceVariant`, 48 dp tall, quieter than the actions. "Set server" keeps the look of an action.
- **Focus and reading order follow the visible order.** On sign in, "Verify email" and the server line therefore come before the fixed "Sign in" button. This is decided.
- **A new failure banner is scrolled into view once** (`AuthFailureBanner`), because the button that caused it is far below. A wrong code and a taken username move the focus instead.
- Routes, validation, account-neutral answers and what is sent to the server are unchanged.

The drawings' separate code and password pages are not used: verification and reset send both together. The server line and "Verify email" stay although some drawings leave them out.

## 2. WelcomeScreen (`/welcome`)

```
┌──────────────────────────┐
│                          │   the free space above and below the group is equal
│     [handoff illus.]     │   RelayIllustration.handoff 160 dp (mark draws in once; static if reduced)
│                          │
│          relay           │   RelayWordmark height 28; logo, title and sentence are centred
│       Pass it on.        │   displaySmall
│  Private one-to-one      │   bodyLarge onSurfaceVariant
│  chats that always get   │
│  there.                  │
│                          │
│ [   Create account    ]  │   RelayButton primary large expand
│ [ I already have an account ] │ RelayButton outlined large expand
│                          │
│   ⓢ relay.example.com ›  │   server line (onSurfaceVariant, dns_rounded); tap → Server sheet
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
| `welcomeBody` | Private one-to-one chats. |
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
- The top row has a back arrow (tooltip "Back"), `RelayStepProgress(step, 3)` and "Step {n} of 3" in words.
- `AuthHeader` gives the feature icon, the question and helper text.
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

Registration keeps `{handle,email,password}`; its password is provisional. On `202`, clear the registration password and advance to step 4; duplicate-email `202` establishes no new account or handle reservation. Handles are exclusive only among verified/nondeleted users, claimed at verification (`ADR-050/051`).

### 4.4 Step 4: Code (`phase: code`)

```
┌──────────────────────────┐
│ ←                        │   no progress bar
│  [✉]                     │   feature icon, stepNow
│  Check your inbox        │   headlineLarge
│  Enter the 6-digit code  │   bodyLarge, one paragraph with authCodeHelp
│  we sent to a•••@gmail.com. No code? Check your …
│                          │
│  [ 4 ][ 8 ][ 3 ][  ][  ][  ]   RelayCodeField (completion focuses password)
│  ⚠ That code didn't match…│   error row (when any)
│     Resend code in 0:42  │   text; becomes RelayButton.text "Resend code" at 0:00
│  (Paste)  (Open email app)│  RelayButton.tonal small pair (Open email only if available)
│                          │
│  Choose the password …   │   verifyPasswordNote
│  [Choose your password 👁]│
│  Your username is …      │   verifyHandleNote
│  Wrong email? Start over │   RelayButton.text
└──────────────────────────┘
```

| Element | Spec |
|---|---|
| Title / body | `codeTitle` "Check your inbox" / `codeBody` "Enter the 6-digit code we sent to {maskedEmail}." Mask: first character of the local part, `•••`, then `@domain` (`a•••@gmail.com`). Implement it in `auth/application/mask_email.dart` with unit tests. |
| Code field | `RelayCodeField(semanticsLabel: codeFieldLabel "6-digit code")`. `onCompleted` moves focus to the password; completion never submits. The field is disabled while busy and the CTA shows loading. |
| Password | Blank `fieldChoosePassword` “Choose your password” field, 10–128 Unicode-scalar length hints, accessible show/hide control; no trimming, normalization, registration-password prefill or transmitted confirmation. Keep it only in screen memory (UID-034). |
| Explanation | `verifyPasswordNote` “Choose the password you will use to sign in. This replaces any password entered before email verification.” / `verifyHandleNote` “Your username is secured only after verification.” |
| CTA (bottom) | `actionVerifyEmailSetPassword` “Verify email and set password”, enabled with valid code/password; explicit submission sends `{email,code,new_password,handle}`. Always send the selected handle, including on the first signup attempt (`ADR-051`). |
| Paste | `actionPaste` "Paste". Reads the clipboard **only on tap**. If it has 6 or more digits, fill and focus the password without submitting; otherwise snackbar `codePasteNone` "No code found on the clipboard." |
| Open email app | `actionOpenEmail` "Open email app". Calls `services/mail_app/mail_app_launcher.dart` (method channel `relay/mail_app`, `open()` returns bool; Android: `Intent.makeMainSelectorActivity(ACTION_MAIN, CATEGORY_APP_EMAIL)` with `FLAG_ACTIVITY_NEW_TASK`). Hidden when `isAvailable()` is false. iOS returns false in v2. |
| Resend | A countdown starts at **60 s** when step 4 begins and after each resend (matches the server cooldown, ADR-031). Text: `codeResendIn` "Resend code in {time}" (m:ss, tabular). Then `actionResendCode` "Resend code" → `resend(email)` → snackbar `codeResent` "If that email needs a code, a new one is on its way." The timer lives in the screen `State`, uses `Timer.periodic`, and is cancelled on dispose. |
| Start over | `actionStartOver` "Wrong email? Start over" → `RelayDialog.confirm(title: startOverTitle "Start over?", body: startOverBody "Your username is secured only after verification.", confirm "Start over", cancel "Cancel")` → clear code/password and reset the controller to step 1 with empty fields. |
| Errors | `handle_taken` (`409`, after valid proof) → `errorVerifyHandleTaken` “That username is taken. Choose another; your password will be set when verification succeeds.” Keep email/code/new password only in screen memory and ask for another handle; retry submits all four values without renewing expiry/attempts. `invalid_request` → local policy/details guidance. `invalid_code` (the server uses this one code for wrong, expired, used-up or unknown; ADR-031) → `errorInvalidCode` "That code didn't work. Check it, or send a new one." Then shake, heavy haptic, clear the field and refocus. Discard old code after expiry/burn/resend; cancellation/disposal clears code/password. The "Send a new code" text button (`actionSendNewCode`) sits directly under the error and is enabled when the resend countdown is at 0; otherwise it shows the countdown. · `network` / `internal` as in step 3. |
| Back | `PopScope(canPop: false)` → `RelayDialog.confirm(title: verifyLaterTitle "Verify later?", body: verifyLaterBody "You can enter a code and choose your sign-in password later from Sign in. Your username is secured only after verification.", confirm "Verify later", cancel "Stay")` → confirm: `goNamed(welcome)`. |

### 4.5 Verified (`phase: verified`)

- Show `RelayIllustration.success` (96), `verifiedTitle` "You're verified." and a medium haptic for at least 800 ms. After successful verification, automatic login may use only the handle sent in that request and its explicitly entered password. Verification itself returns empty `204`, issuing no session/device/tokens.
- **Success:** the guard goes to `/chats`, with the first-run empty state (`design/14` §1).
- **Failure:** `goNamed(signIn, queryParameters: {handle, verified: '1'})`. Sign in shows `bannerVerifiedSignIn` "Email verified. Sign in to continue." with the handle prefilled. The password is not carried over.
- Clear code/password after the login attempt and on cancellation/disposal; never carry them in provider state, URLs, secure storage, logs or analytics.

### 4.6 Tests (SignUp)

- Each step's validation timing (no error before blur or submit).
- Next disabled until valid.
- Registration `handle_taken` returns to step 1 with the error; verification `409` uses the proof-preserving retry in §4.4.
- Back moves between steps, and the step 4 dialog appears.
- Code completion and paste focus the blank password field and never submit; only explicit submission verifies.
- Registration `202` clears the provisional password, and first verification sends the selected handle.
- Post-proof `409` retains code/password locally, asks for a replacement handle and resubmits all four values; expiry/burn/resend does not renew the old proof budget.
- `invalid_code` clears and refocuses.
- After `invalid_code`, the "Send a new code" button appears and follows the countdown.
- Resend countdown (fake async).
- Paste works with 6 digits and fails gracefully otherwise.
- The open-email button is hidden when unavailable.
- Success runs auto-login using only the sent handle and successfully submitted password, then clears secrets and navigates.
- Auto-login failure goes to sign-in with the banner.
- The password never appears in provider state (assert the state's `toString` and fields).
- 200% text on every step.

## 5. SignInScreen (`/sign-in?handle=&verified=`)

```
┌──────────────────────────┐
│ ←                        │
│  [👋]                    │   feature icon, primary
│  Welcome back            │   headlineLarge
│  Sign in with your       │   bodyLarge
│  username.               │
│  [@ Username          ]  │
│  [  Password       👁 ]  │
│            Forgot password?  RelayButton.text, right-aligned
│       Verify email       │   RelayButton.text, end of the scrolling form
│   ⓢ relay.example.com ›  │   server line, end of the scrolling form
│                          │
│ [        Sign in       ] │   bottomBar primary large
│  New here? Create account│   RelayButton.text, bottomBar
└──────────────────────────┘
```

- "Create account" is fixed under the main button while at least `RelayLayout.compactHeight` is free above the keyboard. On a lower page it is the first of the actions at the end of the form.
- With the keyboard open on the password, the form scrolls until "Forgot password?" is in view, too, also under a new error row.

| Element | Spec |
|---|---|
| Title / body | `signInTitle` "Welcome back" / `signInBody` "Sign in with your username." |
| Username | `RelayTextField(label: fieldUsername, prefix "@", autofill [username], lowercase, strips a leading "@" if pasted)` |
| Password | `RelayTextField(label: fieldPassword, obscure, toggle, autofill [password], action done → submit)` |
| Forgot | `actionForgotPassword` "Forgot password?" → `pushNamed(forgotPassword)` |
| Create account | `RelayButton.text` `signInCreateAccount` "New here? Create account" → `pushReplacementNamed(signUp)` |
| Verify link | one `RelayButton.text`: `signInEnterCode` “Verify email” → `pushNamed(verifyEmail)`, where “Send me a code” is there at once (§6); always available independently of login outcome, asking for email locally and never probing account state |
| Server chip | the same chip and sheet as Welcome (§2–3) |
| CTA | `actionSignIn` "Sign in" → `login`. Busy state on the button. |
| Errors (banner above the fields) | `invalid_credentials` → `errorInvalidCredentials` "Wrong username or password." · `device_limit` → `errorDeviceLimit` "You're signed in on 5 devices, the most Relay allows. Remove one from another phone (You → Devices), or reset your password to sign out everywhere." plus action "Reset password" → `pushNamed(forgotPassword)` · `invalid_request` → field-level local validation (shouldn't reach the server) · `network` → `errorServerUnreachable` plus a "Server" action · `internal` → `errorGeneric` |
| Banners on entry | `verified=1` with a handle (from sign-up) → success banner `bannerVerifiedSignIn`; without one (from Verify email) → `bannerVerifiedChosenPassword`. |
| Tests | Each error mapping, the busy state, prefilled handle, the verified banner, navigation links, 200% text. |

## 6. VerifyEmailScreen (`/verify-email?email=`): the "verify later" path

- **Title** `verifyLaterScreenTitle` "Verify your email".
- **Body** `verifyLaterScreenBody` "Enter the email you signed up with and the 6-digit code we sent.", then `authCodeHelp` in the same paragraph.
- **Email field:** prefilled from the query.
- **Below it:** `RelayButton.text` "Send me a code" → `resend(email)`. Starts the 60 s countdown and shows the snackbar `codeResent`.
- **Code field:** `RelayCodeField`; completion/paste moves focus to password without submitting.
- **Password and explicit CTA:** same blank `fieldChoosePassword` field, policy, accessible toggle, explanation and `actionVerifyEmailSetPassword` action as §4.4. Submit `{email,code,new_password,handle?}`; never prefill from registration/reset.
- **Handle conflict:** use §4.4's exact `409` copy (`errorVerifyHandleTaken`) and screen-memory retry; ask for a replacement handle and resubmit all four values. Discard expired/burned/replaced codes; clear secrets on cancellation/disposal.
- **Success:** clear code/password and return to sign-in (`verified=1`, no handle) with `bannerVerifiedChosenPassword` “Email verified. Sign in with the password you just chose.” Empty `204` returns no handle; standalone verification never guesses a handle or auto-logs in.
- **Errors:** same as step 4. An empty email gives `validationEmailInvalid`.
- **Tests required:** resend countdown, blank password/no auto-submit on completion or paste, explicit payload, conflict retry/cleanup, success copy and return to sign-in without auto-login, error mappings, accessible toggle and 200% text.

## 7. ForgotPasswordScreen (`/forgot-password`)

- **Top row:** "Step 1 of 2". Feature icon `key_rounded`.
- **Title** `forgotTitle` "Reset your password".
- **Body** `forgotBody` "Enter your account's email. We'll send a 6-digit code."
- **Email field.**
- **Steps** (`reset_steps.dart`): a card with numbered circles, the current one in `stepNow`: `authResetStepCode` "Get a code by email", `authResetStepPassword` "Enter the code and choose a new password".
- **CTA:** `actionSendCode` "Send code" → `forgotPassword(email)` → always `pushReplacementNamed(resetPassword, {email})`. The server always returns 202.
- **Errors:** only `network` / `internal`, mapped as above.

## 8. ResetPasswordScreen (`/reset-password?email=`)

- **Top row:** "Step 2 of 2". Feature icon `lock_outline_rounded`.
- **Title** `resetTitle` "Enter your code".
- **Body** `resetBody` "If an account uses {maskedEmail}, we've sent it a 6-digit code." Opened without a valid email it asks for it: `resetAskBody` "Enter your account's email and the 6-digit code." Either is followed by `authCodeHelp` in the same paragraph.
- **Code field:** `RelayCodeField`. On completion, move focus to the password field; **no** auto-submit.
- **New password field:** label `fieldNewPassword`, newPassword autofill, toggle, plus the `password_rule` length rule.
- **CTA:** `actionSetPassword` "Set new password" → `resetPassword(email, code, newPassword)`.
- **Resend:** the countdown pattern from step 4, using `forgotPassword(email)`.
- **Success state** (same route):
  - `RelayIllustration.success`.
  - `resetDoneTitle` "Password updated".
  - `resetDoneBody` “Password updated. If you haven't verified your email, enter a verification code and choose your sign-in password to finish.”
  - CTA "Sign in" → `goNamed(signIn)`; offer verification to everyone via `signInEnterCode` “Verify email” → `verifyEmail` without probing account state. Reset never verifies/claims a handle, auto-signs in a pending account or skips verification password entry.
- **Errors:** `invalid_code` → `errorInvalidCode` (shake, clear only the code, show "Send a new code"); `invalid_request` → `validationPasswordLength`; `network`; `internal`.

## 9. RestoreScreen (`/restore`)

- Feature icon `cloud_off_rounded`.
- **Title** `restoreTitle` "Couldn't reach your account".
- **Body:** the mapped failure text (network → `errorServerUnreachable(address)`).
- **Buttons:**
  - Primary `actionRetry` "Try again" → `restore()`.
  - `RelayButton.text` `actionSignOut` "Sign out". It first asks `RelayDialog.confirm("Sign out of this device?", "You'll need your username and password to sign back in. Unsent text on this phone is removed.")`, then `logout()`, which clears the local session even if the server is unreachable (existing behaviour).
- **No server chip here.** A stored session belongs to its server, so the server can't change until the user signs out (P0 §B). If the server moved, the user taps "Sign out" and then sets the new server on Welcome.

## 10. UpdateRequiredScreen (`/update-required`)

- Feature icon `system_update_rounded` and `RelayMark`.
- **Title** `errorUpdateRequired` (existing key, reworded) "Update required".
- **Body** `updateRequiredBody` "This version of Relay can't talk to the server any more. Install the latest version to keep chatting."
- No actions, no back (`PopScope(canPop: false)`). See `design/12` §5 for wiring.
