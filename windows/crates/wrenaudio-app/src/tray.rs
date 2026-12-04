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
        match (s.mic_active, s.speaker_active) {
            (true, true) => Self::Duplex,
            (true, false) => Self::Mic,
            (false, true) => Self::Speaker,
            (false, false)
                if s.phone_privacy_muted
                    || s.config.mic_override == OverrideMode::Muted
                    || s.config.speaker_override == OverrideMode::Muted =>
            {
                Self::Muted
            }
            _ => Self::Standby,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Standby => "Standby",
            Self::Mic => "Mic Live",
            Self::Speaker => "Speaker Live",
            Self::Duplex => "Duplex Live",
            Self::Muted => "Muted",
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
    egui::IconData {
        rgba: raster(TrayState::Standby),
        width: 32,
        height: 32,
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
}

impl ConsoleTray {
    pub fn new(window: ConsoleWindow, autostart_enabled: bool) -> Result<Self, Box<dyn Error>> {
        let menu = Menu::new();
        let open = MenuItem::new("Open Console", true, None);
        let mic_menu = Submenu::new("Mic", true);
        let speaker_menu = Submenu::new("Speaker", true);
        let pair = MenuItem::new("Pair Phone", true, None);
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
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("WrenAudio - Offline")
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
            let _ = self
                .icon
                .set_tooltip(Some(format!("WrenAudio - {}", state.label())));
            self.state = state;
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

fn raster(state: TrayState) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let (mut r, mut g, mut b, mut hits) = (0_u16, 0_u16, 0_u16, 0_u16);
            for a in 0..4 {
                for d in 0..4 {
                    if let Some(color) = pixel(
                        state,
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

fn pixel(state: TrayState, x: f32, y: f32) -> Option<Color32> {
    let ellipse = |cx: f32, cy: f32, rx: f32, ry: f32| {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0
    };
    let (accent, background) = state.colors();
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
    if ellipse(20.3, 10.3, 0.95, 0.95) {
        return Some(theme::CANVAS);
    }
    let beak = (23.0..=30.0).contains(&x) && (y - 11.3).abs() <= (30.0 - x) * 0.32;
    let head = ellipse(19.9, 11.5, 5.7, 5.7);
    let wing = ellipse(13.5, 17.3, 6.5, 3.7);
    let body = ellipse(13.8, 18.3, 10.0, 6.9);
    let tail = (1.1..=10.0).contains(&x) && y >= 8.3 + x * 0.6 && y <= 8.5 + x;
    let leg = (24.0..=27.5).contains(&y) && ((x - 10.0).abs() < 0.65 || (x - 14.0).abs() < 0.65);
    if beak || leg {
        Some(accent)
    } else if wing {
        Some(theme::SECONDARY)
    } else if head || body || tail {
        Some(theme::PRIMARY)
    } else {
        None
    }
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
}
