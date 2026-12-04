# WrenAudio Windows Design System

This guide covers the Windows console. See [ANDROID.md](ANDROID.md) for the Android app.

## Window and navigation

- Use the native Windows title bar, with WrenAudio as the window title.
- Put Overview, Routing, and Settings in a fixed top strip. Use a short accent underline for the current page and keep **Pair phone** at the right edge of the strip.
- Scroll the content area independently. Each page starts with its title and the connection state. Keep routing, pairing, and settings reachable at the minimum window size.

## Surfaces and type

- Use opaque charcoal surfaces and one-pixel borders. Cards have 8 px corners and controls have 4 px corners.
- Use blue for the primary action, selection, and keyboard focus. Use green for speaker activity and ready routes, amber for microphone activity and setup, and red for destructive or muted states. Pair state colors with text.
- Use proportional text for controls and headings. Use monospace for tabular telemetry, pairing codes, and device IDs. Use simple vector marks when an icon helps identify a control.

| Token | Color | Use |
| --- | --- | --- |
| Canvas | `#15181C` | Page background |
| Surface | `#1E2329` | Navigation and cards |
| Elevated | `#272D35` | Modal surfaces |
| Subtle | `#2A313A` | Secondary controls and telemetry |
| Border | `#36404B` | Card edges and separators |
| Accent | `#89C4FF` | Primary action and selection |
| Primary text | `#F2F5F8` | Headings and controls |
| Secondary text | `#BBC5D0` | Descriptions and telemetry |

## Page structure

- **Overview** shows the phone connection, separate microphone and speaker controls, and the automatic routing summary.
- **Routing** shows the resolved Windows endpoints and provides manual selection and Windows Sound shortcuts.
- **Settings** groups audio quality, microphone tuning, startup and power settings, signal telemetry, and paired phones.
