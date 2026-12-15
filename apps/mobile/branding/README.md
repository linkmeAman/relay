# Relay app icon masters (ADR-030, [`design/16`](../../../docs/design/v2/16-icon-and-splash.md))

These SVGs are the source of truth for the launcher icons and the splash glyph. They are
**not** bundled into the app.

| File | What |
|---|---|
| `icon.svg` | The full icon: ember `#C2381A` square with the white "r passing a baton" glyph. |
| `icon-foreground.svg` | The glyph only, white on transparent (the adaptive-icon foreground). |
| `icon-ios-dark.svg` | The glyph in `#FF8A65` on transparent (iOS dark icon). |
| `icon-ios-tinted.svg` | The glyph in white on transparent (iOS tinted icon, grayscale). |

The geometry is a 108×108 viewport (the Android adaptive-icon canvas): stem `M36.5 71 V41`,
shoulder `M36.5 56 C36.5 45 43.5 38 54 38` (stroke 13, round caps) and a dot at (71, 38),
r 7.5. The same geometry is hand-written in the Android vector drawables
(`android/app/src/main/res/drawable/ic_launcher_foreground.xml`, `ic_launcher_monochrome.xml`,
`ic_splash.xml`) and painted by `RelayMark` in `lib/core/ui/brand/relay_mark.dart`; change
them together.

## Regenerate

From the repository root, on macOS with `rsvg-convert` (`brew install librsvg`) and `sips`:

```sh
scripts/gen-app-icons.sh
```

It writes the Android legacy mipmaps, the iOS `AppIcon-1024*.png` icons and the iOS
`LaunchImage` PNGs. It is idempotent: a second run leaves no git diff.
