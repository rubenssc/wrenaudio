# WrenAudio Design System — Pure Liquid Clarity (`MASTER.md`)

> **Android:** superseded by [`ANDROID.md`](ANDROID.md) ("Quiet Signal"). This file now governs the Windows app and the shared Liquid Glass navigation bar.

> Ground-up visual specification for **WrenAudio** across **Android (Jetpack Compose + RenderEffect/AGSL)** and **Windows (`egui`/`eframe`)**, featuring a floating Liquid Glass navigation bar engineered directly from the official **Morphe Reddit** (`GlassNavigationBarBlur`, `GlassNavigationBarEdge`, `GlassNavigationBarPatch`) and **HushGram** (`GlassTabBar`, `GlassLens`, `GlassTabSlide`) implementations.

## 1. Visual Philosophy
- **Clean · Minimal · Modern · Visually Consistent:** Neutral carbon/alabaster canvases with quiet translucent glass surfaces, generous whitespace (`20–24 dp`), soft full-capsule geometry, and restrained semantic color reserved strictly for live audio state and primary actions.
- **Zero Clutter / Zero Emojis:** Never use emoji icons. Pair color with concise text and crisp rounded vector iconography. Tabular monospace (`tnum`) is used exclusively for live telemetry numbers (`12 ms`, `48 kHz`, `84%`).

## 2. Color Tokens

| Token | Dark Mode (Windows & Android Dark) | Light Mode (Android Light) | Role |
| --- | --- | --- | --- |
| `canvas` | `#0A0A0C` | `#F5F5F7` | Full-bleed root background |
| `surface` | `#161619` | `#FFFFFF` | Minimal elevated cards & sheets |
| `surface.subtle` | `#222226` | `#EAEAEF` | Secondary controls, level tracks, pills |
| `border.hairline` | `rgba(255,255,255,0.09)` | `rgba(0,0,0,0.07)` | Crisp 1px card perimeter |
| `glass.base` | `#1C1C1E` @ `42%` (blurred) / `70%` | `#F2F2F7` @ `42%` (blurred) / `70%` | Floating navbar & detached circle fill (Morphe Clear + Frosted) |
| `glass.sheenTop` | `0x22FFFFFF` -> `0x00FFFFFF` | `0x40FFFFFF` -> `0x00FFFFFF` | Top-to-bottom specular wash |
| `glass.innerEdge` | `0x40FFFFFF` -> `0x0DFFFFFF` | `0xB3FFFFFF` -> `0x14000000` | 1dp top-lit inner rim gradient |
| `glass.outerOutline` | `0x1AFFFFFF` | `0x1F000000` | 1dp outer glass hairline |
| `glass.bubbleFill` | `0x24FFFFFF` (14%) | `0x12000000` (7%) | Active liquid selection bubble fill |
| `glass.bubbleRim` | `0xB0FFFFFF` -> `0x28FFFFFF` | `0xF0FFFFFF` -> `0x66FFFFFF` | Raised liquid bubble specular rim |
| `accent.primary` | `#0A84FF` | `#007AFF` | Primary interactive CTA & Duplex state |
| `status.live` | `#30D158` | `#248A3D` | Connected Standby & Speaker active |
| `status.mic` | `#FF9F0A` | `#D97706` | Microphone live (distinct from red) |
| `status.danger` | `#FF453A` | `#D70015` | Muted, Offline/Error, Unpair/Remove |
| `text.primary` | `#F5F5F7` | `#1D1D1F` | Headings & primary copy |
| `text.secondary` | `#8E8E93` | `#6E6E73` | Captions, hints, metadata |

## 3. Floating Liquid Glass Navigation Bar Specification
Directly modeled on **MorpheApp/morphe-patches** (Reddit Glass Navbar) and **SysAdminDoc/HushGram** (Liquid Glass Tab Bar):
- **Geometry:** Full-capsule floating pill (`60 dp` height, `cornerRadius = height / 2`, max width `420 dp`, `16–20 dp` side inset, floating `12–14 dp` above bottom edge / gesture insets) paired with a **detached `60 dp` circular glass action button** separated by a `10 dp` gap (`Pair` / quick `Privacy Mute`).
- **Morphe Reddit Clear + Frosted Preset (`Auto` · `Frosted glass` · `Clear` · `Round ends: ON`):**
  - Full-bleed scrollable page recorded into a hardware `RenderNode` (zero pixel readback), blurred through `RenderEffect.createChainEffect(blur(19.2 dp), colorMatrix(saturation = 1.4f))` (`60%` of `32 dp`), with `42%` frosted tint (`70% * 0.60`), zero drop shadow, zero dark outer outline, and a single `1 dp` top-lit inner light edge (`0x40FFFFFF -> 0x0DFFFFFF` dark / `0xB3FFFFFF -> 0x14000000` light).
- **AGSL Optical Refraction Shaders (Android 13+ / API 33+):**
  1. **Outer Pill & Circle Rim Refraction (`RIM_SHADER`):** Mirrors backdrop samples within `RIM_BAND = 0.42` of half-height along the rounded-rect SDF normal (`source = p - normal * (2.0 * (band - depth))`).
  2. **Liquid Selection Bubble Lens (`LENS_SHADER`):** Magnifies and bends the blurred backdrop inside the active bubble (`CENTRE_MAGNIFY = 0.10`, `RIM_BEND = 0.14`, boosted `1.5x` while held or dragging).
- **Liquid Bubble Physics (Android & Windows 1:1):**
  - **Damped Spring:** `SPRING_MS = 600`, `SPRING_SPEED = 2π / 0.4`, `SPRING_DAMPING = 0.65` (~7% natural overshoot).
  - **Droplet Stretch:** `STRETCH_SHARE = 0.22 * sin(π * progress)` horizontal elongation with `STRETCH_THIN = 0.12` vertical thinning mid-flight.
  - **Swell & Slide-Across-Tabs:** `+8%` swell during tap transitions, `+12%` hold swell over `180 ms`; dragging horizontally across the Android pill smoothly carries the magnified liquid lens across tabs with haptic ticks and selects on release.

## 4. Screen & View Architecture
- **3 Clean Top-Level Destinations** inside the floating glass capsule:
  - **Android:** `Home` · `Devices` · `Settings` (+ detached glass circle for `+ Pair` or active `Privacy Mute`).
  - **Windows:** `Overview` · `Routing` · `Settings` (+ detached glass circle for `+ Pair Phone`).
- **Content flows seamlessly underneath** the floating glass bar with generous bottom scroll clearance (`112 dp` Android, `96 px` Windows) so every element stays reachable and visibly refracts behind the glass while scrolling.
