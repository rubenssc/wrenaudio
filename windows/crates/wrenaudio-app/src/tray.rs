use crate::{theme, ConsoleWindow};
use egui::Color32;
use std::{error::Error, sync::mpsc};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use wrenaudio_net::{ConnectionStatus, OverrideMode, RuntimeSnapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Offline,
    Standby,
    Mic,
    Speaker,
    Duplex,
    Muted,
}

impl TrayState {
    pub fn from_snapshot(s: &RuntimeSnapshot) -> Self {
        if !matches!(s.connection, ConnectionStatus::Connected { .. }) {
            return Self::Offline;
        }
        let mic_disabled = s.config.mic_render_endpoint_id.as_deref() == Some("");
        let speaker_disabled = s.speaker_disabled(&s.config);
        let mic_muted = !mic_disabled
            && (s.phone_privacy_muted || s.config.mic_override == OverrideMode::Muted);
        let speaker_muted = !speaker_disabled && s.config.speaker_override == OverrideMode::Muted;
        match (
            !mic_disabled && s.mic_active && !mic_muted,
            !speaker_disabled && s.speaker_active && !speaker_muted,
        ) {
            (true, true) => Self::Duplex,
            (true, false) => Self::Mic,
            (false, true) => Self::Speaker,
            (false, false) if mic_muted || speaker_muted => Self::Muted,
            _ => Self::Standby,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Standby => "Ready",
            Self::Mic => "Microphone live",
            Self::Speaker => "Speaker live",
            Self::Duplex => "Two-way audio",
            Self::Muted => "Muted",
        }
    }

    pub fn tooltip(snapshot: &RuntimeSnapshot) -> String {
        let state = Self::from_snapshot(snapshot);
        match &snapshot.connection {
            ConnectionStatus::Offline => "WrenAudio - Offline".to_owned(),
            ConnectionStatus::Listening => {
                if snapshot.config.paired_phones.is_empty() {
                    "WrenAudio - Not paired".to_owned()
                } else {
                    "WrenAudio - Waiting for phone".to_owned()
                }
            }
            ConnectionStatus::Connected { phone_name, .. } => {
                format!("WrenAudio - {} ({phone_name})", state.label())
            }
        }
    }

    pub fn colors(self) -> (Color32, Color32) {
        match self {
            Self::Offline => (theme::SECONDARY, theme::SUBTLE),
            Self::Standby => (theme::ACCENT, theme::ACCENT_BG),
            Self::Mic => (theme::AMBER, theme::AMBER_BG),
            Self::Speaker => (theme::GREEN, theme::GREEN_BG),
            Self::Duplex => (theme::ACCENT, theme::ACCENT_BG),
            Self::Muted => (theme::RED, theme::RED_BG),
        }
    }

    fn icon(self) -> Result<Icon, tray_icon::BadIcon> {
        Icon::from_rgba(raster(self), 32, 32)
    }
}

pub fn app_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    let wren = Wren::new(|p| p);
    egui::IconData {
        rgba: supersample(SIZE, |x, y| {
            let p = (x * (512.0 / SIZE as f32), y * (512.0 / SIZE as f32));
            // Signed distance to the rounded rectangle, whose border is centered on its edge.
            let dx = (p.0 - 256.0).abs() - 128.0;
            let dy = (p.1 - 256.0).abs() - 128.0;
            let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 112.0;
            if distance > 3.0 {
                None
            } else if distance >= -3.0 {
                Some(Color32::from_rgb(0x24, 0x29, 0x33))
            } else {
                wren.pixel(
                    p,
                    14.0,
                    17.0,
                    WREN_STROKE,
                    Color32::from_rgb(0x3E, 0xE0, 0xA1),
                )
                .or(Some(Color32::from_rgb(0x10, 0x12, 0x16)))
            }
        }),
        width: SIZE,
        height: SIZE,
    }
}

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    Open,
    Mic(OverrideMode),
    Speaker(OverrideMode),
    Pair,
    Autostart,
    Quit,
}

const MODES: [(&str, OverrideMode); 3] = [
    ("Auto", OverrideMode::Auto),
    ("On", OverrideMode::ForceOn),
    ("Mute", OverrideMode::Muted),
];

pub struct ConsoleTray {
    icon: TrayIcon,
    actions: mpsc::Receiver<TrayAction>,
    mic: Vec<(OverrideMode, CheckMenuItem)>,
    speaker: Vec<(OverrideMode, CheckMenuItem)>,
    autostart: CheckMenuItem,
    state: TrayState,
    tooltip: String,
}

impl ConsoleTray {
    pub fn new(window: ConsoleWindow, autostart_enabled: bool) -> Result<Self, Box<dyn Error>> {
        let menu = Menu::new();
        let open = MenuItem::new("Open console", true, None);
        let mic_menu = Submenu::new("Microphone", true);
        let speaker_menu = Submenu::new("Speaker", true);
        let pair = MenuItem::new("Pair phone", true, None);
        let autostart = CheckMenuItem::new("Start with Windows", true, autostart_enabled, None);
        let quit = MenuItem::new("Quit", true, None);
        let separator_a = PredefinedMenuItem::separator();
        let separator_b = PredefinedMenuItem::separator();
        let mut ids = vec![
            (open.id().clone(), TrayAction::Open),
            (pair.id().clone(), TrayAction::Pair),
            (autostart.id().clone(), TrayAction::Autostart),
            (quit.id().clone(), TrayAction::Quit),
        ];
        let mic = add_modes(&mic_menu, TrayAction::Mic, &mut ids)?;
        let speaker = add_modes(&speaker_menu, TrayAction::Speaker, &mut ids)?;
        menu.append_items(&[
            &open,
            &separator_a,
            &mic_menu,
            &speaker_menu,
            &pair,
            &autostart,
            &separator_b,
            &quit,
        ])?;

        let state = TrayState::Offline;
        let tooltip = "WrenAudio - Offline".to_owned();
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(&tooltip)
            .with_icon(state.icon()?)
            .build()?;
        let (send, actions) = mpsc::channel();
        let menu_tx = send.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            dispatch_menu(&ids, &menu_tx, window, event);
        }));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                dispatch(&send, window, TrayAction::Open);
            }
        }));
        Ok(Self {
            icon,
            actions,
            mic,
            speaker,
            autostart,
            state,
            tooltip,
        })
    }

    pub fn events(&self) -> Vec<TrayAction> {
        self.actions.try_iter().collect()
    }

    pub fn set_state(&mut self, snapshot: &RuntimeSnapshot, autostart: bool) {
        let state = TrayState::from_snapshot(snapshot);
        if state != self.state {
            if let Ok(icon) = state.icon() {
                let _ = self.icon.set_icon(Some(icon));
            }
            self.state = state;
        }
        let tooltip = TrayState::tooltip(snapshot);
        if tooltip != self.tooltip {
            let _ = self.icon.set_tooltip(Some(&tooltip));
            self.tooltip = tooltip;
        }
        for (options, selected) in [
            (&self.mic, snapshot.config.mic_override),
            (&self.speaker, snapshot.config.speaker_override),
        ] {
            for (mode, item) in options {
                let selected = *mode == selected;
                if item.is_checked() != selected {
                    item.set_checked(selected);
                }
            }
        }
        if self.autostart.is_checked() != autostart {
            self.autostart.set_checked(autostart);
        }
    }
}

fn dispatch_menu(
    items: &[(MenuId, TrayAction)],
    send: &mpsc::Sender<TrayAction>,
    window: ConsoleWindow,
    event: MenuEvent,
) {
    if let Some((_, action)) = items.iter().find(|(id, _)| *id == event.id) {
        dispatch(send, window, *action);
    }
}

fn dispatch(send: &mpsc::Sender<TrayAction>, window: ConsoleWindow, action: TrayAction) {
    if send.send(action).is_ok() {
        window.wake(matches!(action, TrayAction::Open | TrayAction::Pair));
    }
}

fn add_modes(
    menu: &Submenu,
    action: fn(OverrideMode) -> TrayAction,
    ids: &mut Vec<(MenuId, TrayAction)>,
) -> Result<Vec<(OverrideMode, CheckMenuItem)>, Box<dyn Error>> {
    let mut items = Vec::new();
    for (label, mode) in MODES {
        let item = CheckMenuItem::new(label, true, mode == OverrideMode::Auto, None);
        menu.append(&item)?;
        ids.push((item.id().clone(), action(mode)));
        items.push((mode, item));
    }
    Ok(items)
}

type Point = (f32, f32);

const WREN_STROKE: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);

struct Wren {
    contour: Vec<Point>,
    beak: [Point; 2],
    dot: Point,
}

impl Wren {
    fn new(transform: impl Fn(Point) -> Point) -> Self {
        const STEPS: usize = 16;
        let cubics = [
            [(166.0, 318.0), (210.0, 344.0), (258.0, 340.0)],
            [(314.0, 336.0), (352.0, 292.0), (352.0, 238.0)],
            [(352.0, 198.0), (324.0, 174.0), (290.0, 174.0)],
            [(254.0, 174.0), (234.0, 200.0), (220.0, 226.0)],
            [(212.0, 241.0), (202.0, 248.0), (188.0, 248.0)],
        ];
        let mut contour = Vec::with_capacity(2 + cubics.len() * STEPS);
        let mut start = (154.0, 272.0);
        contour.extend([transform((132.0, 202.0)), transform(start)]);
        for [a, b, end] in cubics {
            for step in 1..=STEPS {
                let t = step as f32 / STEPS as f32;
                let u = 1.0 - t;
                let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                let [w0, w1, w2, w3] = weights;
                contour.push(transform((
                    w0 * start.0 + w1 * a.0 + w2 * b.0 + w3 * end.0,
                    w0 * start.1 + w1 * a.1 + w2 * b.1 + w3 * end.1,
                )));
            }
            start = end;
        }
        Self {
            contour,
            beak: [transform((352.0, 220.0)), transform((386.0, 216.0))],
            dot: transform((294.0, 226.0)),
        }
    }

    fn pixel(
        &self,
        p: Point,
        half_width: f32,
        dot_radius: f32,
        stroke: Color32,
        accent: Color32,
    ) -> Option<Color32> {
        if (p.0 - self.dot.0).powi(2) + (p.1 - self.dot.1).powi(2) <= dot_radius.powi(2) {
            return Some(accent);
        }
        let within_stroke = |a, b| segment_distance_squared(p, a, b) <= half_width.powi(2);
        (within_stroke(self.beak[0], self.beak[1])
            || self
                .contour
                .windows(2)
                .any(|segment| within_stroke(segment[0], segment[1])))
        .then_some(stroke)
    }
}

fn segment_distance_squared(p: Point, a: Point, b: Point) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let x = p.0 - a.0;
    let y = p.1 - a.1;
    // Clamping the projection to the segment gives round caps and joins.
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - t * dx).powi(2) + (y - t * dy).powi(2)
}

fn raster(state: TrayState) -> Vec<u8> {
    let wren = Wren::new(|(x, y)| {
        let scale = 32.0 / 350.0;
        ((x - 256.0) * scale + 13.8, (y - 256.0) * scale + 13.4)
    });
    let (accent, background) = state.colors();
    let stroke = match state {
        TrayState::Offline | TrayState::Muted => theme::SECONDARY,
        _ => WREN_STROKE,
    };
    supersample(32, |x, y| {
        badge_pixel(state, x, y, accent, background)
            .or_else(|| wren.pixel((x, y), 1.45, 1.7, stroke, accent))
    })
}

fn supersample(size: u32, pixel: impl Fn(f32, f32) -> Option<Color32>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(size as usize * size as usize * 4);
    for y in 0..size {
        for x in 0..size {
            let (mut r, mut g, mut b, mut hits) = (0_u16, 0_u16, 0_u16, 0_u16);
            for a in 0..4 {
                for d in 0..4 {
                    if let Some(color) = pixel(
                        x as f32 + (a as f32 + 0.5) / 4.0,
                        y as f32 + (d as f32 + 0.5) / 4.0,
                    ) {
                        r += u16::from(color.r());
                        g += u16::from(color.g());
                        b += u16::from(color.b());
                        hits += 1;
                    }
                }
            }
            match (
                r.checked_div(hits),
                g.checked_div(hits),
                b.checked_div(hits),
            ) {
                (Some(r), Some(g), Some(b)) => {
                    bytes.extend([r as u8, g as u8, b as u8, (255 * hits / 16) as u8]);
                }
                _ => bytes.extend([0, 0, 0, 0]),
            }
        }
    }
    bytes
}

fn badge_pixel(
    state: TrayState,
    x: f32,
    y: f32,
    accent: Color32,
    background: Color32,
) -> Option<Color32> {
    let ellipse = |cx: f32, cy: f32, rx: f32, ry: f32| {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0
    };
    if ellipse(24.9, 24.8, 7.0, 7.0) {
        let dx = x - 24.9;
        let dy = y - 24.8;
        let glyph = match state {
            TrayState::Offline => ellipse(24.9, 24.8, 4.1, 4.1) && !ellipse(24.9, 24.8, 2.25, 2.25),
            TrayState::Standby => ellipse(24.9, 24.8, 2.7, 2.7),
            TrayState::Mic => {
                dx.abs() <= 1.2 && dy.abs() <= 3.9
                    || dx.abs() >= 2.2 && dx.abs() <= 3.6 && dy.abs() <= 2.25
            }
            TrayState::Speaker => (-2.4..=3.4).contains(&dx) && dy.abs() <= (3.4 - dx) * 0.63,
            TrayState::Duplex => {
                ((dy + 1.75).abs() <= 0.85 || (dy - 1.75).abs() <= 0.85) && dx.abs() <= 3.9
            }
            TrayState::Muted => (dx - dy).abs() <= 1.2 && dx.abs() <= 3.8 && dy.abs() <= 3.8,
        };
        return Some(if glyph {
            accent
        } else if ellipse(24.9, 24.8, 5.9, 5.9) {
            background
        } else {
            theme::CANVAS
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_tray_command_wakes_hidden_console() {
        use std::num::NonZeroIsize;
        use tray_icon::menu::ContextMenu;
        use windows::{
            core::w,
            Win32::{
                Foundation::{LPARAM, WPARAM},
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, GetMenuItemID, IsWindowVisible, PeekMessageW,
                    SendMessageW, HMENU, MSG, PM_REMOVE, WINDOW_EX_STYLE, WM_COMMAND, WM_PAINT,
                    WS_POPUP,
                },
            },
        };

        let menu = Menu::new();
        let quit = MenuItem::new("Quit", true, None);
        menu.append(&quit).unwrap();
        let native = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("WrenAudio tray test"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let console = ConsoleWindow(NonZeroIsize::new(native.0 as isize).unwrap());
        unsafe {
            menu.attach_menu_subclass_for_hwnd(native.0 as isize);
            let id = GetMenuItemID(HMENU(menu.hpopupmenu() as *mut _), 0);
            assert_ne!(id, u32::MAX);
            SendMessageW(native, WM_COMMAND, WPARAM(id as usize), LPARAM(0));
            menu.detach_menu_subclass_from_hwnd(native.0 as isize);
        }

        let (send, actions) = mpsc::channel();
        let event = MenuEvent::receiver().try_recv().unwrap();
        dispatch_menu(
            &[(quit.id().clone(), TrayAction::Quit)],
            &send,
            console,
            event,
        );

        let mut msg = MSG::default();
        let posted_redraw =
            unsafe { PeekMessageW(&mut msg, native, WM_PAINT, WM_PAINT, PM_REMOVE) };
        let visible = unsafe { IsWindowVisible(native) };
        unsafe { DestroyWindow(native) }.unwrap();
        assert!(matches!(actions.try_recv(), Ok(TrayAction::Quit)));
        assert!(posted_redraw.as_bool());
        assert!(!visible.as_bool());
    }

    #[test]
    fn app_icon_has_transparent_corners() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(icon.rgba.len(), 16384);
        let (pixels, _) = icon.rgba.as_chunks::<4>();
        for corner in [0, 63, 63 * 64, 64 * 64 - 1] {
            assert_eq!(pixels[corner][3], 0);
        }
        assert!(pixels.iter().any(|p| p[3] == 255));
    }

    #[test]
    fn all_states_have_distinct_rgba_icons() {
        let states = [
            TrayState::Offline,
            TrayState::Standby,
            TrayState::Mic,
            TrayState::Speaker,
            TrayState::Duplex,
            TrayState::Muted,
        ];
        let images: Vec<_> = states.into_iter().map(raster).collect();
        for (i, icon) in images.iter().enumerate() {
            assert_eq!(icon.len(), 4096);
            assert!(icon.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
            assert!(images[..i].iter().all(|other| other != icon));
        }
    }

    #[test]
    fn phone_privacy_mute_only_affects_microphone() {
        let mut snapshot = RuntimeSnapshot::offline(wrenaudio_net::AppConfig::default(), None);
        snapshot.connection = ConnectionStatus::Connected {
            phone_id: "phone-1".into(),
            phone_name: "Pixel".into(),
        };
        snapshot.phone_privacy_muted = true;
        snapshot.speaker_active = true;
        assert_eq!(TrayState::from_snapshot(&snapshot), TrayState::Speaker);
        assert_eq!(
            TrayState::tooltip(&snapshot),
            "WrenAudio - Speaker live (Pixel)"
        );

        snapshot.speaker_active = false;
        assert_eq!(TrayState::from_snapshot(&snapshot), TrayState::Muted);
    }

    #[test]
    fn disabled_stream_does_not_mark_tray_muted() {
        let config = wrenaudio_net::AppConfig {
            mic_render_endpoint_id: Some(String::new()),
            mic_override: OverrideMode::Muted,
            ..Default::default()
        };
        let mut snapshot = RuntimeSnapshot::offline(config, None);
        snapshot.connection = ConnectionStatus::Connected {
            phone_id: "phone-1".into(),
            phone_name: "Pixel".into(),
        };
        assert_eq!(TrayState::from_snapshot(&snapshot), TrayState::Standby);
    }

    #[test]
    fn tooltip_distinguishes_offline_waiting_and_unpaired() {
        let mut snapshot = RuntimeSnapshot::offline(wrenaudio_net::AppConfig::default(), None);
        assert_eq!(TrayState::tooltip(&snapshot), "WrenAudio - Offline");

        snapshot.connection = ConnectionStatus::Listening;
        assert_eq!(TrayState::tooltip(&snapshot), "WrenAudio - Not paired");

        snapshot
            .config
            .paired_phones
            .push(wrenaudio_net::PairedPhone {
                id: "phone-1".into(),
                name: "Pixel".into(),
                public_key_b64: String::new(),
                paired_at_unix: 0,
            });
        assert_eq!(
            TrayState::tooltip(&snapshot),
            "WrenAudio - Waiting for phone"
        );
    }
}
