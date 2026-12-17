# 16 — App icon and splash

Approved master and previews: `design/assets/icon.svg` (full icon), `design/assets/fg.svg` (foreground only), and `squircle.png`, `masked.png`, `icon-48.png`, `icon-512.png`. **Use this geometry exactly.** You may only nudge it optically by at most 1 unit if a rendered size looks off, and you must log any change.

## 1. The mark: a lowercase "r" passing a baton

The geometry uses a 108×108 viewport (the Android adaptive-icon canvas). Center (54,54). The safe-zone radius is 33; the glyph's farthest point is at 30.9.

| Part | Geometry | Paint |
|---|---|---|
| Stem | line `M36.5 71 V41` | stroke 13, round caps |
| Shoulder | cubic `M36.5 56 C36.5 45 43.5 38 54 38` | stroke 13, round caps |
| Baton dot | circle center (71,38), r 7.5 | fill |
| Background | full 108×108 square | `#C2381A` (ember) |

Glyph color is `#FFFFFF` on ember. The same geometry is used by the `RelayMark` painter in Flutter (scale it from 108 to the requested size; the stroke scales too).

`fg.svg`:
```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" width="108" height="108">
  <g fill="none" stroke="#FFFFFF" stroke-width="13" stroke-linecap="round">
    <path d="M36.5 71 V41"/>
    <path d="M36.5 56 C36.5 45 43.5 38 54 38"/>
  </g>
  <circle cx="71" cy="38" r="7.5" fill="#FFFFFF"/>
</svg>
```

## 2. Source files to commit (`apps/mobile/branding/`, NOT bundled into the app)

- `icon.svg`: background plus glyph (existing committed master in `apps/mobile/branding/icon.svg`; see `apps/mobile/branding/README.md`).
- `icon-foreground.svg`: the glyph only, white, transparent background.
- `icon-ios-dark.svg`: glyph `#FF8A65`, transparent background.
- `icon-ios-tinted.svg`: glyph `#FFFFFF`, transparent background (grayscale).
- `README.md`: says these are the masters and how to regenerate.

## 3. Generator script: `scripts/gen-app-icons.sh` (bash, macOS; needs `rsvg-convert` and `sips`)

1. **Android legacy mipmaps** (API <26; the app delegates `minSdk` to Flutter via `flutter.minSdkVersion`). Render `icon.svg` clipped to a rounded square (rx = 24/108 of the size, transparent corners) to `res/mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png` at 48/72/96/144/192 px.
2. **iOS.**
   - Render `icon.svg` at 1024 to `ios/Runner/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png`, **opaque with no alpha**. Remove the alpha with `sips -s format jpeg … --out tmp.jpg -s formatOptions 100` then `sips -s format png tmp.jpg --out AppIcon-1024.png`. Verify with `sips -g hasAlpha AppIcon-1024.png` → `hasAlpha: no`.
   - Render `AppIcon-1024-dark.png` and `AppIcon-1024-tinted.png` from their SVGs, keeping the alpha.
3. Print a checklist and exit non-zero if any output is missing.
4. The script is idempotent. Commit its outputs. Re-running it with no master changes produces no git diff; verify that.

## 4. Android adaptive icon (hand-written XML, vector)

- **`res/values/colors.xml`:**
  - `ic_launcher_background #C2381A`
  - `splash_background #C2381A`
  - `splash_glyph #FFFFFF`
- **`res/values-night/colors.xml`:** `splash_background #17120F`, `splash_glyph #FF8A65`. The launcher background stays ember.
- **`res/drawable/ic_launcher_foreground.xml`:**
  ```xml
  <vector xmlns:android="http://schemas.android.com/apk/res/android"
      android:width="108dp" android:height="108dp"
      android:viewportWidth="108" android:viewportHeight="108">
    <path android:pathData="M36.5,71 V41" android:strokeColor="#FFFFFF"
        android:strokeWidth="13" android:strokeLineCap="round"/>
    <path android:pathData="M36.5,56 C36.5,45 43.5,38 54,38" android:strokeColor="#FFFFFF"
        android:fillColor="#00000000" android:strokeWidth="13" android:strokeLineCap="round"/>
    <path android:pathData="M63.5,38 a7.5,7.5 0 1,0 15,0 a7.5,7.5 0 1,0 -15,0"
        android:fillColor="#FFFFFF"/>
  </vector>
  ```
- **`res/drawable/ic_launcher_monochrome.xml`:** the same paths (white; the system tints it).
- **`res/mipmap-anydpi-v26/ic_launcher.xml`:**
  ```xml
  <adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
      <background android:drawable="@color/ic_launcher_background"/>
      <foreground android:drawable="@drawable/ic_launcher_foreground"/>
      <monochrome android:drawable="@drawable/ic_launcher_monochrome"/>
  </adaptive-icon>
  ```
- No `roundIcon`. The manifest keeps `android:icon="@mipmap/ic_launcher"`.

## 5. Android splash (no packages)

**One splash size everywhere:** the 108-unit icon viewport is drawn into a **288 dp (pt) square** on every surface: the Android 12+ splash icon, the pre-31 layer-list item, the iOS launch image and Flutter's BootScreen. The glyph therefore always appears about 128 dp wide, at the same position. Never scale the glyph to fill a different canvas. Check it with handoff screenshots (native splash, then the first BootScreen frame); the glyph must not jump.


- **`res/drawable/ic_splash.xml`:** the foreground paths with `android:width/height="288dp"`, viewport 108, colors `@color/splash_glyph`. The glyph radius maps to about 82 dp, inside the required 192 dp circle.
- **API 31+:** `res/values-v31/styles.xml` and `res/values-night-v31/styles.xml`. Copy `LaunchTheme` and `NormalTheme` from the existing files and add these to `LaunchTheme`:
  ```xml
  <item name="android:windowSplashScreenBackground">@color/splash_background</item>
  <item name="android:windowSplashScreenAnimatedIcon">@drawable/ic_splash</item>
  ```
- **API 24–30:** `res/drawable-v21/launch_background.xml` and `res/drawable/launch_background.xml` become:
  ```xml
  <layer-list xmlns:android="http://schemas.android.com/apk/res/android">
      <item android:drawable="@color/splash_background"/>
      <item android:gravity="center" android:width="288dp" android:height="288dp" android:drawable="@drawable/ic_splash"/>
  </layer-list>
  ```
- **`NormalTheme`:** `android:windowBackground` = `@color/splash_background`. That way the first Flutter frame (BootScreen, the same color and the same 288 dp viewport mark) continues the splash with no white flash.
- **Night themes:** `values-night` styles reference the same colors; the color resources switch by `-night`.

## 6. iOS launch screen

- **`Assets.xcassets/LaunchBackground.colorset`:** any appearance `#C2381A`, dark `#17120F`.
- **`Assets.xcassets/LaunchImage.imageset`:** replace the placeholders with the 108-unit viewport rendered at 288 pt (1x 288, 2x 576, 3x 864 px), white on transparent. For dark mode, add a dark appearance variant in `#FF8A65`.
- **`LaunchScreen.storyboard`:** the view background is the named color `LaunchBackground`. The image view is centered at 288×288 pt and shows `LaunchImage`.
- **`AppIcon.appiconset/Contents.json`:** use the single-size format with dark and tinted entries (`phases/P6`). Delete the old per-size PNGs.

## 7. Verification (log it in PROGRESS)

- Run `scripts/gen-app-icons.sh` twice; the second run gives no diff.
- `flutter build apk --debug` succeeds. Install it on the phone (or ask the owner to) and screenshot the launcher (P8 manual script). Check:
  - the themed-icon toggle on Android 13+ shows the monochrome glyph;
  - light and dark splash both show the centered glyph;
  - there is no white flash before BootScreen.
- The iOS icons and storyboard are visually checked only in Xcode previews (iOS builds are out of scope). Note that in PROGRESS.
