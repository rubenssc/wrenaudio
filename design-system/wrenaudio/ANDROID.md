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
| `hairline` | `#FFFFFF` @ 9% | `#000000` @ 8% | Card borders, dividers |
| `textPrimary` | `#F4F4F5` | `#111113` | Titles, body, primary button fill |
| `textSecondary` | `#A6A6B0` | `#52525B` | Supporting text |
| `textTertiary` | `#84848F` | `#66666F` | Telemetry, captions, disabled |
| `onInverse` | `#0C0C0E` | `#FFFFFF` | Text on primary (inverse) buttons |
| `live` | `#3EE0A1` | `#0A7A54` | Connected / streaming |
| `liveSoft` | `live` @ 14% | `live` @ 12% | Live icon wells, halo |
| `danger` | `#FF6666` | `#C42525` | Muted, forget |
| `dangerSoft` | `danger` @ 15% | `danger` @ 11% | Muted icon wells |
| `attention` | `#F5B53F` | `#945E0E` | Setup needed |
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
| `telemetry` | 13 / 18 | Medium, tnum | 0 | Connection readings |
| `button` | 16 / 20 | SemiBold | 0 | Buttons |

## 4. Shape, Spacing, Motion

- Grid 4 dp. Page horizontal margin **20 dp**. Section gap **28 dp**. Row vertical padding 14 dp; row horizontal padding 16 dp.
- Radii: card **24 dp**, icon well **14 dp** (44 dp size), field **16 dp**, buttons/pills fully rounded.
- Buttons: height 54 dp. *Primary* = `textPrimary` fill + `onInverse` text. *Secondary* = `surfaceRaised` fill + `textPrimary` text. *Text* = no fill.
- Dividers inside cards are inset to start after the icon well (16 + 44 + 14 = 74 dp).
- Reserve the system navigation inset and 80 dp below the scroll viewport. Keep 48 dp of additional space after the last row.
- Motion: 220 ms `FastOutSlowIn` for state color/size changes; tab switch = 180 ms crossfade. Infinite animations run only while Connecting/Reconnecting/Active.

## 5. Components (`ui/components/`)

- `ScreenColumn(title, trailing)` — status-bar padded scroll column with `display` title row and optional trailing icon button.
- `SectionLabel(text)` — `caption`, `textSecondary`, 4 dp start inset, 8 dp below.
- `GroupCard` — `surface` fill, 24 dp radius, 1 dp `hairline` border, rows separated by inset dividers.
- `ListRow(icon, title, subtitle, trailing, onClick)` — 44 dp `IconWell` + text column + trailing slot.
- `IconWell(icon, tone)` — tones: Neutral (`surfaceRaised`/`textPrimary`), Live, Danger, Attention (soft fill + solid icon).
- `PrimaryButton`, `SecondaryButton`, `TextAction`.
- `QuietSwitch` — M3 `Switch` themed monochrome: checked track `textPrimary`, thumb `onInverse`; unchecked track `surfaceRaised`, thumb `textTertiary`, no border.
- `SegmentedControl(options, selected)` — `surfaceRaised` pill track, selected segment `surface` with hairline, at least 48 dp tall.
- `LevelMeter(level, color)` — five 3 dp-wide rounded bars, heights 6–18 dp, lit proportionally to level.
- `StatusPill(text, tone)` — small dot + caption on soft tone fill.

## 6. Screens

### 6.1 Home
Place the Wren mark and wordmark at the upper left. Show the PC name below the wordmark when available. Give the status badge priority over long device names. Keep the badge at the upper right when it fits and let it move onto its own line when the text needs more room.

**Signal hero** (centered, on background):
- Size the three rings and center disc to fit the screen. Before pairing, show a computer icon and open pairing on tap. After pairing, use a power icon to toggle standby.
  - Off: disc `surfaceRaised`, glyph `textSecondary`, rings static `hairline`.
  - Connecting / Reconnecting: disc `surfaceRaised`, rings pulse outward slowly in `textTertiary`.
  - Ready (Standby): disc `liveSoft`, glyph `live`, rings static, faint `live` outer ring.
  - Live (Active): disc `live`, glyph `onInverse`, rings breathe with `max(micLevel, speakerLevel)`.
- Keep the center to the orb and the action button. The header badge reads “Not paired” before pairing. After pairing, use Off, Connecting, Reconnecting, Ready, Mic live, Speaker live, Two-way audio or Muted.
- Show **Pair a computer** before pairing, **Turn on** while off and **Turn off** while running.

Show **Finish setup** after pairing if permissions or background access are missing. Give audio controls priority while connected.
- Microphone access — "Needed to send your voice to the PC." → TextAction "Allow"
- Notifications — "Shows when audio is in use." → "Allow"
- Background activity — "Keeps WrenAudio ready while the screen is off." → "Allow"

Show the audio controls in a card without a separate heading while running. For a connected PC, group **Ping**, **Quality** and **Output** at the top of the card, above the two controls. Place each label over its value in an equal-width column with thin separators. Keep labels paired with values for screen readers and make room for larger text. Use an em dash when one reading is missing. Hide the group and its divider when disconnected or when all readings are missing.

- Microphone — subtitle "Live" (live color) / "Muted" (danger) / "Phone to PC" idle. Trailing `LevelMeter` when live + 44 dp round toggle (Mic/MicOff; Danger tone when muted).
- Speaker — same with "PC to phone", VolumeUp/VolumeOff.

### 6.2 Computers (tab `MainTab.Devices`)
- Use the title “Computers” and keep pairing accessible from the navigation bar.
- Empty: centered 88 dp `IconWell` (Computer), title "No computers yet", body "Open WrenAudio on your Windows PC and scan the code it shows.", `PrimaryButton("Pair a computer")`.
- List: `GroupCard` of `ListRow`s: Computer icon (Live tone when connected), name, subtitle `host:port` (tnum; manualHost overrides lastIp), `StatusPill("Connected", Live)` when active, trailing MoreHoriz → `ModalBottomSheet` with: "Move up" (only if not first; "Tried first when several PCs are available"), "Set address manually", "Forget this computer" (danger). Edit/forget open the existing `DeviceDialog` flows as clean `AlertDialog`s.
- Footnote: "WrenAudio connects to the first available computer in this list."

### 6.3 Settings
- Title "Settings".
- **Audio quality** uses selectable rows with a check on the selected mode. Explain that Fast favors low delay, Balanced is recommended for everyday use and Lossless uses more bandwidth and adds delay. When unavailable, explain that changing the shared setting requires a connection.
- **Microphone** — Boost row with value `+3.0 dB` (tnum) and slider (monochrome); Noise reduction switch — "Reduces background noise and echo."
- **General** groups Match PC volume, Resume after restart and Background activity. Explain that the user taps a notification to resume standby after restarting.
- **About** — WrenAudio · version (tnum); "Open source · MIT or Apache-2.0".

### 6.4 Pair a computer (full screen, replaces tabs)
- Provide a round close button and the title “Pair a computer”. Tell the user to choose **Pair phone** on Windows.
- `SegmentedControl`: "Scan code" | "Enter code".
- Scan: square viewfinder (1:1, 28 dp radius) with camera preview and four white corner brackets; caption "Point your camera at the QR code." No permission → `IconWell` camera + "Camera access is needed to scan." + `PrimaryButton("Allow camera")`. While pairing: scrim over viewfinder with spinner + "Pairing…". Error: danger caption + `SecondaryButton("Try again")`.
- **Enter code** shows the PC address and port side by side when space allows. Stack them on narrow screens and at larger font sizes. Use one accessible number field with six visible PIN boxes. Keep the Pair action and any port error above the keyboard.
- During verification, show all three code groups. Explain which device needs confirmation and how to cancel if the codes differ.

## 7. Navigation Bar (retained)
`LiquidGlassNavBar` unchanged. Tabs: Home (`Rounded.Home`), Computers (`Rounded.Computer`), Settings (`Rounded.Settings`). Action orb: not active → Add (pair); active → Mic / MicOff (privacy mute, danger accent when muted). `pageBackground` = `background` token.
