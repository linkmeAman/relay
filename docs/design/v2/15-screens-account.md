# 15 — Account screens (features `profile`, `devices`, `settings`)

## 1. YouScreen (`/you`, feature `profile`)

```
┌──────────────────────────────┐
│ ←  You                       │
│ ┌──────────────────────────┐ │  RelayHero in areaYou (ADR-073)
│ │           (AS)           │ │  RelayAvatar hero 96 in a surfaceContainerLow ring
│ │          @asha           │ │  headlineMedium; titleLarge above 150% text
│ │     asha@example.com     │ │  bodyMedium
│ │     [⧉ Copy username]    │ │  RelayButton on surfaceContainerLow / onSurface
│ └──────────────────────────┘ │
│ ┌──────────────────────────┐ │  RelaySection
│ │ 🎨 Look                › │ │  → /you/settings/look  subtitle: the look in use
│ │ 📱 Devices             › │ │  RelaySettingsRow → /you/devices  subtitle "Where you're signed in"
│ │ ⚙ Settings             › │ │  → /you/settings                  subtitle "Server, about, licenses"
│ └──────────────────────────┘ │
│ (       ⎋ Sign out         ) │  outlined RelayButton, full width
└──────────────────────────────┘
```

- **Copy username** copies the handle without the `@`, as New chat takes it, and says "Username copied." or "Couldn't copy username."
- **Sign out** is a neutral button: it is apart from the rows, asks first, and nothing on the server is lost.
- **Data:** `profile/data/profile_repository.dart`, returning `Me {userId, handle, email}`:
  - `Future<Me?> cachedMe()` over bridge `account_me_cached`: the details saved on this device, without a network call.
  - `Future<Me> me()` over bridge `account_me`: the server's details, which the engine saves.
  - The repository belongs to one account (server and user). Another account or a sign-out rebuilds it, so the old account's details and late answers are dropped. An old repository asks and returns nothing any more, also when the new account has the same user id on another server.
  - Exposed through `profileControllerProvider` (a `Notifier.autoDispose` with the sealed `ProfileState`).
- **States:**
  - **loading:** a neutral card in the place of the hero, with a skeleton circle (96 dp, `surfaceContainerHighest`) and `RelayLoadingView.compact`. The rows are already visible and usable.
  - **saved, refreshing:** the header with the saved details while the server is asked; no note, except during a retry (below).
  - **saved, refresh failed:** the header with the saved details and, below it, a `RelayBanner(info)`. Network error: `youOfflineSaved` "Offline · showing saved details". Any other error: `youUpdateFailedSaved` "Couldn't update · showing saved details". While a retry runs, the details and the note stay where they are and Retry is disabled, so the rows don't move and a screen reader announces nothing twice.
  - **fresh:** the header with the server's details.
  - **error, nothing saved:** an inline `RelayBanner(error, mapped)` above the sections. The rows still work.
  - Both banners offer "Retry" (48 dp) only when the error can be retried.
  - A saved copy that can't be read counts as nothing saved; the server is still asked. When the session has ended (`unauthorized`, `token_reused`, `not_signed_in`), saved details are never shown.
  - There is no empty state: the account always exists.
- **Sign out:**
  - `RelayDialog.confirm(title: signOutTitle "Sign out of this device?", body: signOutBody "You'll need your username and password to sign back in. Your chats stay on the server. Unsent text on this phone is removed.", confirm: "Sign out", destructive)`.
  - Then call the injected `onSignOut` (the session controller), and the guard moves to Welcome.
- **Tests:**
  - The header data.
  - The loading, saved and error states, with and without Retry.
  - An account change, a sign-out and a late answer never show the previous account, tested through `AppServices.app`.
  - The rows navigate.
  - The sign-out dialog: cancel does nothing, confirm calls `onSignOut`.
  - 200% text.

## 2. DevicesScreen (`/you/devices`, feature `devices`)

- **Data:** `devices/data/devices_repository.dart`: `list()` and `revoke(id)`, moved from settings `AccountRepository`.
- **Model:** `RelayDevice` (moved), now also exposing `createdAt` and `lastSeenAt`.
- **App bar:** `devicesTitle` "Devices".
- **Places taken:** `DeviceSlots`.
  - The sentence `devicesBody`: "{count, plural, =1{You're signed in on 1 device.} other{You're signed in on {count} devices.}} Relay allows up to 5."
  - Below it five segments: filled in `success` for each device, hollow with an `outline` edge for each free place. Screen readers hear only the sentence.
- **This device:**
  - A `RelaySection(title: devicesThisSection "This device")` with one row.
  - Icon: `phone_android_rounded` / `phone_iphone_rounded`.
  - Title: the device label.
  - Subtitle: `devicesActiveNow` "Active now", with a check mark in `success` at the end of the row.
  - No revoke button (sign out lives on You).
- **Other devices:**
  - A `RelaySection(title: devicesOtherSection "Other devices")`.
  - Each row:
    - Title: the device label.
    - Subtitle: `devicesLastSeen` "Last active {relative}", with the relative time from `relayTimestampLabel(lastSeenAt ?? createdAt)`.
    - `RelayButton` outlined "Sign out", at the end of the row. When a label or last use has no room beside it on one line, the button goes below the text in all rows, so that they agree. The last use is never cut off.
- **Revoke:**
  - Ask `RelayDialog.confirm(title: revokeDeviceTitle "Sign out {name}?", body: revokeDeviceBody "That device will be signed out right away and will need the password to sign back in.", confirm "Sign out", destructive)` (UID-025).
  - Then `revoke(id)`.
  - On success, the row animates out (`short`) and the snackbar says "{name} signed out."
  - On failure, the snackbar shows the mapped error.
- **States:**
  - **loading.**
  - **error:** `RelayErrorView` with retry.
  - **data:** if there are no other devices, the "Other devices" section shows `devicesOnlyThis` "No other devices. Sign in on another phone and it'll show up here."
- **Tests:**
  - The confirmation is required.
  - Cancel does nothing.
  - Success removes the row.
  - The failure snackbar.
  - Plural strings.
  - The current device can't be revoked here.
  - 200% text.

## 3. SettingsScreen (`/you/settings`, feature `settings`)

```
┌──────────────────────────────┐
│ ←  Settings                  │
│ ┌──────────────────────────┐ │
│ │ 🎨 Look            ● ● ● › │ │  → /you/settings/look; subtitle: the look in use, dots in its art colours
│ └──────────────────────────┘ │
│ Privacy                      │
│ ┌──────────────────────────┐ │
│ │ ⊘ Blocked people       › │ │  → /you/settings/blocked
│ └──────────────────────────┘ │
│ Server                       │
│ ┌──────────────────────────┐ │
│ │ 🖧 relay.example.com    🔒 │ │  read-only; subtitle "Sign out to change the server."
│ └──────────────────────────┘ │
│ About                        │
│ ┌──────────────────────────┐ │
│ │ ⓘ Version 0.1.0 (1)      │ │  from --dart-define RELAY_VERSION, fallback "dev"
│ │ 📜 Open-source licenses › │ │  → /you/settings/licenses
│ │ </> Technical details  ⌄ │ │  expandable: user id, device id, session id (SelectableText, tabular)
│ └──────────────────────────┘ │
│ Account                      │
│ ┌──────────────────────────┐ │
│ │ 🗑 Delete account       › │ │  RelaySettingsRow destructive → §5
│ └──────────────────────────┘ │
└──────────────────────────────┘
```

- **Server row:** reads the saved URL through `settings/data/settings_repository.dart` over `SessionStore`, showing the host and port. It is not editable while signed in (`settingsServerLocked` "Sign out to change the server.").
- **Version:**
  - `const String.fromEnvironment('RELAY_VERSION', defaultValue: 'dev')` in `settings/application/app_version.dart`.
  - The release workflow passes the tag (ADR-033).
  - Shown as `settingsVersion` "Version {version}".
- **Licenses:** `LicensesScreen` wraps Flutter's `LicensePage(applicationName: 'Relay', applicationIcon: RelayMark(48))`, the mark on a `RelayHero` in the You colours. The bundled font licenses appear because of `LicenseRegistry` (`design/10` §3).
- **Technical details:** an expandable row (local `StatefulWidget` state) showing the user, device and session ids from `account_whoami` (existing whoami, moved here as `TechnicalDetailsController`).
  - Labels: `homeUserId`, `homeDeviceId`, `homeSessionId` (existing keys; rename them to `settings*` if you like, and update the tests).
  - Ids are not secrets. **Never show tokens.**
- **Tests:**
  - The server row is read-only, with its subtitle.
  - The version fallback.
  - The licenses route.
  - Technical details expand and show the ids.

## 4. LookScreen (`/you/settings/look`, feature `settings`)

- Opens from the row "Look" on the You page and on Settings; the row's subtitle names the active look.
- Three cards, *Fresh*, *Sunset* and *Pop*, each with a small preview in that look's own colours. The chosen card has a `primary` border and a check mark; the others have the `cardBorder` edge. One column at 200% text.
- A tap changes the whole app at once and saves the choice on this phone (ADR-073). If saving fails or takes longer than 5 s, a banner says so and offers "Try again"; the choice stays until Relay closes.
- Until the engine is ready, the ember splash of the launch screen continues in every look.

## 5. DeleteAccountScreen (feature `settings`)

- The order: the warning, the password, the button.
- **Warning:** `deleteAccountExplanation` (UID-026) on an `errorContainer` card with a warning icon, in bodyMedium, so that the password field is on the first screen of a normal phone.
- **Button:** under the field, not pinned, `RelayButton` destructive and large, "Delete account" with an icon. Without a password it is disabled, and `deleteAccountNeedsPassword` "Enter your password first." says why.
- **Errors:** a wrong password is under the field. Everything else is a `RelayBanner(error)` between the warning and the field, and the page scrolls to either.

## 6. Shared copy (add once, reuse)

| Key | Text |
|---|---|
| `actionBack` | Back |
| `actionCancel` | Cancel |
| `actionRetry` | Try again |
| `actionSignOut` | Sign out |
| `snackbarCopied` | Copied. |
| `errorGeneric` | Something went wrong on our side. Try again. |
| `errorStorage` | Your local data couldn't be opened. Try again. |
| `errorSessionEnded` | Your session ended. Sign in again. (existing meaning for unauthorized / token_reused / not_signed_in) |
