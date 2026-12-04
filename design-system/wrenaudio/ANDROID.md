# WrenAudio Android — "Quiet Signal" Design System

Clean-slate redesign of the Android app. Replaces the previous Android visual language entirely.
The floating Liquid Glass navigation bar (`ui/glass/LiquidGlassNavBar.kt`) is retained unchanged.

## 1. Principles

1. **One glance, one answer.** Home answers "Is my phone working as the PC's mic/speaker right now?" in a single word.
2. **Monochrome UI, color means state.** Chrome is neutral. Green appears only when audio is connected/live; red only when something is muted or destructive; amber only for unfinished setup.
3. **Plain language.** Sentence case, no jargon on primary surfaces (no "codec", "RTT", "AEC", "standby phase"). Technical numbers live in one small tabular line.
4. **Fewer containers.** The hero sits directly on the background. Cards are used only to group rows.
5. **Thumb-first.** Primary actions in the lower half; min 48 dp touch targets; content padded to clear the glass bar.
6. **No emojis, no gradients, no shadows.** Hairline borders + tonal surfaces only. Geometric Material Rounded icons.

## 2. Color Tokens (`WrenColors`)

| Token | Dark | Light | Use |
| --- | --- | --- | --- |
| `background` | `#0C0C0E` | `#F6F6F4` | Page |
| `surface` | `#161619` | `#FFFFFF` | Cards, sheets |
| `surfaceRaised` | `#202024` | `#EEEEEB` | Icon wells, segmented track, field fill |
| `hairline` | `#FFFFFF` @ 8% | `#000000` @ 7% | Card borders, dividers |
| `textPrimary` | `#F4F4F5` | `#111113` | Titles, body, primary button fill |
| `textSecondary` | `#9A9AA3` | `#6B6B73` | Supporting text |
| `textTertiary` | `#5E5E66` | `#A0A0A8` | Telemetry, captions, disabled |
| `onInverse` | `#0C0C0E` | `#FFFFFF` | Text on primary (inverse) buttons |
| `live` | `#3EE0A1` | `#0E9F6E` | Connected / streaming |
| `liveSoft` | `live` @ 14% | `live` @ 12% | Live icon wells, halo |
| `danger` | `#FF5C5C` | `#D93636` | Muted, forget |
| `dangerSoft` | `danger` @ 14% | `danger` @ 10% | Muted icon wells |
| `attention` | `#F5B53F` | `#B7791F` | Setup needed |
| `attentionSoft` | `attention` @ 14% | `attention` @ 12% | Setup icon wells |

Material 3 `ColorScheme` is mapped from these tokens (primary = textPrimary, onPrimary = onInverse, surface/background as above, error = danger) so stock components inherit the monochrome look.

## 3. Typography

System sans (`FontFamily.Default`). All numbers use `fontFeatureSettings = "tnum"`.

| Style | Size / Line | Weight | Tracking | Use |
| --- | --- | --- | --- | --- |
| `display` | 34 / 40 | Bold | -1.0 sp | Screen titles |
| `status` | 30 / 36 | SemiBold | -0.6 sp | Home status word |
| `title` | 17 / 22 | SemiBold | -0.2 sp | Row titles, card titles |
| `body` | 15 / 21 | Normal | 0 | Descriptions |
| `caption` | 13 / 18 | Medium | 0 | Section labels, footnotes |
| `telemetry` | 13 / 18 | Medium, tnum | 0 | Latency / battery line |
| `button` | 16 / 20 | SemiBold | 0 | Buttons |

## 4. Shape, Spacing, Motion

- Grid 4 dp. Page horizontal margin **20 dp**. Section gap **28 dp**. Row vertical padding 14 dp; row horizontal padding 16 dp.
- Radii: card **24 dp**, icon well **14 dp** (44 dp size), field **16 dp**, buttons/pills fully rounded.
- Buttons: height 54 dp. *Primary* = `textPrimary` fill + `onInverse` text. *Secondary* = `surfaceRaised` fill + `textPrimary` text. *Text* = no fill.
- Dividers inside cards are inset to start after the icon well (16 + 44 + 14 = 74 dp).
- Bottom content padding = `navigationBars` + **128 dp** (clears the glass bar).
- Motion: 220 ms `FastOutSlowIn` for state color/size changes; tab switch = 180 ms crossfade. Infinite animations run only while Connecting/Reconnecting/Active.

## 5. Components (`ui/components/`)

- `ScreenColumn(title, trailing)` — status-bar padded scroll column with `display` title row and optional trailing icon button.
- `SectionLabel(text)` — `caption`, `textSecondary`, 4 dp start inset, 8 dp below.
- `GroupCard` — `surface` fill, 24 dp radius, 1 dp `hairline` border, rows separated by inset dividers.
- `ListRow(icon, title, subtitle, trailing, onClick)` — 44 dp `IconWell` + text column + trailing slot.
- `IconWell(icon, tone)` — tones: Neutral (`surfaceRaised`/`textPrimary`), Live, Danger, Attention (soft fill + solid icon).
- `PrimaryButton`, `SecondaryButton`, `TextAction`.
- `QuietSwitch` — M3 `Switch` themed monochrome: checked track `textPrimary`, thumb `onInverse`; unchecked track `surfaceRaised`, thumb `textTertiary`, no border.
- `SegmentedControl(options, selected)` — `surfaceRaised` pill track, selected segment `surface` with hairline, 44 dp tall.
- `LevelMeter(level, color)` — five 3 dp-wide rounded bars, heights 6–18 dp, lit proportionally to level.
- `StatusPill(text, tone)` — small dot + caption on soft tone fill.

## 6. Screens

### 6.1 Home
Top: wordmark row "WrenAudio" (`title`, `textSecondary`).

**Signal hero** (centered, on background):
- `SignalOrb` 184 dp: three concentric hairline rings + 88 dp center disc with power glyph. It is a button that toggles standby.
  - Off: disc `surfaceRaised`, glyph `textSecondary`, rings static `hairline`.
  - Connecting / Reconnecting: disc `surfaceRaised`, rings pulse outward slowly in `textTertiary`.
  - Ready (Standby): disc `liveSoft`, glyph `live`, rings static, faint `live` outer ring.
  - Live (Active): disc `live`, glyph `onInverse`, rings breathe with `max(micLevel, speakerLevel)`.
- Status word (`status`): Off · Connecting · Reconnecting · Ready · Live. With no paired PC: "Not set up".
- Subtitle (`body`, `textSecondary`, max 2 lines, centered):
  - Not set up: "Pair your Windows PC to use this phone as its microphone and speaker."
  - Off: "Turn on to let your PC use this phone whenever it needs audio."
  - Connecting: "Looking for {first PC name}…"
  - Ready: "Connected to {pc}. Audio starts on its own when your PC needs it."
  - Live: "{pc} is using your {microphone | speaker | microphone and speaker}."
- Telemetry (Ready/Live only, `telemetry`, `textTertiary`): `12 ms · 84% battery · Speaker` (omit missing parts; add "charging" when charging).
- Primary action under hero: Not set up → `PrimaryButton("Pair a computer")`; Off → `PrimaryButton("Turn on")`; otherwise `SecondaryButton("Turn off")`.

**Finish setup** card (only if any item missing; above Audio): `SectionLabel("Finish setup")`, rows with Attention well:
- Microphone access — "Needed to send your voice to the PC." → TextAction "Allow"
- Notifications — "Shows when audio is in use." → "Allow"
- Background activity — "Keeps WrenAudio ready while the screen is off." → "Allow"

**Audio** card (phase ≠ Stopped): `SectionLabel("Audio")`, two rows:
- Microphone — subtitle "Live" (live color) / "Muted" (danger) / "Phone to PC" idle. Trailing `LevelMeter` when live + 44 dp round toggle (Mic/MicOff; Danger tone when muted).
- Speaker — same with "PC to phone", VolumeUp/VolumeOff.

### 6.2 Computers (tab `MainTab.Devices`)
- Title "Computers", trailing round `+` icon button (Pair).
- Empty: centered 88 dp `IconWell` (Computer), title "No computers yet", body "Open WrenAudio on your Windows PC and scan the code it shows.", `PrimaryButton("Pair a computer")`.
- List: `GroupCard` of `ListRow`s: Computer icon (Live tone when connected), name, subtitle `host:port` (tnum; manualHost overrides lastIp), `StatusPill("Connected", Live)` when active, trailing MoreHoriz → `ModalBottomSheet` with: "Move up" (only if not first; "Tried first when several PCs are available"), "Set address manually", "Forget this computer" (danger). Edit/forget open the existing `DeviceDialog` flows as clean `AlertDialog`s.
- Footnote: "WrenAudio connects to the first available computer in this list."

### 6.3 Settings
- Title "Settings".
- **Audio quality** — `GroupCard` radio rows (no radio circles; selected shows trailing Check in `textPrimary`): Fast "Lowest delay. Best on strong, stable Wi-Fi." · Balanced "Recommended. Clear sound that copes with weaker Wi-Fi." · Lossless "Uncompressed. Uses the most bandwidth." Disabled when no configured codec, footnote "Connect to your PC to change quality. The setting is shared by both devices."
- **Microphone** — Boost row with value `+3.0 dB` (tnum) and slider (monochrome); Noise reduction switch — "Reduces background noise and echo."
- **General** — Match PC volume (syncVolume) — "Phone volume follows your PC."; Start automatically (autoStartOnBoot) — "Turn on after the phone restarts."; Background activity — trailing "Allowed" (Live pill) or TextAction "Allow".
- **About** — WrenAudio · version (tnum); "Open source · MIT or Apache-2.0".

### 6.4 Pair a computer (full screen, replaces tabs)
- Top row: round close (X) button. Title "Pair a computer"; body "On your PC, open WrenAudio and choose Pair phone."
- `SegmentedControl`: "Scan code" | "Enter code".
- Scan: square viewfinder (1:1, 28 dp radius) with camera preview and four white corner brackets; caption "Point your camera at the QR code." No permission → `IconWell` camera + "Camera access is needed to scan." + `PrimaryButton("Allow camera")`. While pairing: scrim over viewfinder with spinner + "Pairing…". Error: danger caption + `SecondaryButton("Try again")`.
- Enter code: fields "PC address" (e.g. 192.168.1.20) and "Port" in one row (address weight 1, port 112 dp); "PIN" as six 48×56 dp digit boxes driven by one hidden `BasicTextField` (number keyboard). `PrimaryButton("Pair")` shows spinner + "Pairing…" while connecting. Error in danger caption.

## 7. Navigation Bar (retained)
`LiquidGlassNavBar` unchanged. Tabs: Home (`Rounded.Home`), Computers (`Rounded.Computer`), Settings (`Rounded.Settings`). Action orb: not active → Add (pair); active → Mic / MicOff (privacy mute, danger accent when muted). `pageBackground` = `background` token.
