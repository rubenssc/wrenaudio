use std::{
    process::Command,
    time::{Duration, Instant},
};

use egui::{
    vec2, Align, Button, Color32, ColorImage, ComboBox, Context, CornerRadius, Frame, Grid, Id,
    Label, Layout, Margin, Modal, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, TopBottomPanel, Ui, ViewportCommand,
};
use qrcode::{Color, QrCode};
use tokio::sync::{mpsc, watch};
use wrenaudio_audio::{AudioEndpointInfo, EndpointFlow};
use wrenaudio_net::{AppCommand, ConnectionStatus, OverrideMode, PairingStatus, RuntimeSnapshot};
use wrenaudio_protocol::{CodecPreset, PairingUri};

use crate::{
    autostart, theme,
    tray::{ConsoleTray as TrayController, TrayAction},
    ConsoleActivationListener, ConsoleWindow,
};

const DISABLED: &str = "";

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
enum ConsolePage {
    #[default]
    Overview,
    Routing,
    Settings,
}

impl ConsolePage {
    const ALL: [Self; 3] = [Self::Overview, Self::Routing, Self::Settings];

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Routing => "Routing",
            Self::Settings => "Settings",
        }
    }
}

pub struct WrenUiApp {
    snapshots: Option<watch::Receiver<RuntimeSnapshot>>,
    commands: Option<mpsc::Sender<AppCommand>>,
    initial: RuntimeSnapshot,
    tray: Option<TrayController>,
    activation: ConsoleActivationListener,
    autostart: bool,
    hidden: bool,
    quitting: bool,
    local_error: Option<String>,
    peaks: [f32; 2],
    last_frame: Instant,
    page: ConsolePage,
    pairing_art: Option<PairingArt>,
}

impl WrenUiApp {
    pub fn new(
        ctx: &Context,
        snapshots: Option<watch::Receiver<RuntimeSnapshot>>,
        commands: Option<mpsc::Sender<AppCommand>>,
        initial: RuntimeSnapshot,
        minimized: bool,
        activation: ConsoleActivationListener,
        window: ConsoleWindow,
    ) -> Self {
        theme::install(ctx);
        let (autostart, local_error) = match autostart::enabled() {
            Ok(enabled) => (enabled, None),
            Err(err) => (
                false,
                Some(format!("Could not check Windows startup: {err}")),
            ),
        };
        let (tray, local_error) = match TrayController::new(window, autostart) {
            Ok(tray) => (Some(tray), local_error),
            Err(err) => (
                None,
                Some(format!("Could not start the system tray: {err}")),
            ),
        };
        let hidden = minimized && tray.is_some();
        if minimized {
            // eframe shows the window after its first paint, before applying viewport commands.
            ctx.send_viewport_cmd(ViewportCommand::Visible(!hidden));
        }
        Self {
            snapshots,
            commands,
            initial,
            tray,
            activation,
            autostart,
            hidden,
            quitting: false,
            local_error,
            peaks: [0.0; 2],
            last_frame: Instant::now(),
            page: ConsolePage::default(),
            pairing_art: None,
        }
    }

    fn send(&mut self, command: AppCommand) {
        self.local_error = match &self.commands {
            Some(commands) => commands.try_send(command).err().map(|err| match err {
                mpsc::error::TrySendError::Full(_) => {
                    "The audio service is busy. Try again.".into()
                }
                mpsc::error::TrySendError::Closed(_) => "The audio service is offline.".into(),
            }),
            None => Some("The audio service is offline.".into()),
        };
    }

    fn set_autostart(&mut self, enabled: bool) {
        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.autostart = enabled;
                self.local_error = None;
            }
            Err(err) => self.local_error = Some(format!("Could not change Windows startup: {err}")),
        }
    }

    fn open(&mut self, ctx: &Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn handle_tray(&mut self, ctx: &Context, snapshot: &RuntimeSnapshot) {
        let Some(tray) = &mut self.tray else {
            return;
        };
        tray.set_state(snapshot, self.autostart);
        for action in tray.events() {
            match action {
                TrayAction::Open => self.open(ctx),
                TrayAction::Mic(mode) if !disabled(&snapshot.config.mic_render_endpoint_id) => {
                    self.send(AppCommand::SetMicOverride(mode));
                }
                TrayAction::Speaker(mode) if !snapshot.speaker_disabled(&snapshot.config) => {
                    self.send(AppCommand::SetSpeakerOverride(mode));
                }
                TrayAction::Mic(_) | TrayAction::Speaker(_) => {
                    self.open(ctx);
                    self.local_error =
                        Some("Select an audio endpoint before enabling this stream.".into());
                }
                TrayAction::Pair => {
                    self.open(ctx);
                    if snapshot.pairing.is_none() {
                        self.send(AppCommand::StartPairing);
                    }
                }
                TrayAction::Autostart => self.set_autostart(!self.autostart),
                TrayAction::Quit => {
                    self.quitting = true;
                    if let Some(commands) = &self.commands {
                        let _ = commands.try_send(AppCommand::Shutdown);
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    break;
                }
            }
        }
    }

    fn warning<'a>(&'a self, state: &'a RuntimeSnapshot) -> Option<&'a str> {
        self.local_error
            .as_deref()
            .or(state.last_error.as_deref())
            .or(state.routing_note.as_deref())
    }

    fn navigation(&mut self, ctx: &Context, pairing_open: bool) {
        let pair = TopBottomPanel::top("console_navigation")
            .frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // Keep the button's selected semantics and draw its indicator here.
                    ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
                    ui.visuals_mut().selection.stroke = Stroke::NONE;
                    for page in ConsolePage::ALL {
                        let selected = page == self.page;
                        let tab = Button::new(page.label())
                            .frame(false)
                            .selected(selected)
                            .min_size(vec2(72.0, 32.0));
                        let response = ui.add_enabled(!pairing_open, tab);
                        if response.clicked() {
                            self.page = page;
                        }
                        let focused = response.has_focus();
                        if selected || focused || response.hovered() {
                            let color = if selected {
                                theme::ACCENT
                            } else if focused {
                                theme::PRIMARY
                            } else {
                                theme::BORDER_STRONG
                            };
                            let height = if focused { 3.0 } else { 2.0 };
                            let line = Rect::from_center_size(
                                response.rect.center_bottom() - vec2(0.0, height / 2.0),
                                vec2(response.rect.width() - 24.0, height),
                            );
                            ui.painter().rect_filled(line, CornerRadius::same(1), color);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled(
                            self.commands.is_some() && !pairing_open,
                            theme::primary("Pair phone"),
                        )
                        .clicked()
                    })
                    .inner
                })
                .inner
            })
            .inner;
        if pair {
            self.send(AppCommand::StartPairing);
        }
    }

    fn overview(&mut self, ui: &mut Ui, state: &RuntimeSnapshot, presence: Presence) {
        let controls = self.commands.is_some() && state.pairing.is_none();
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                phone_mark(ui, presence);
                ui.vertical(|ui| {
                    if let ConnectionStatus::Connected { phone_name, .. } = &state.connection {
                        ui.label(RichText::new(phone_name).size(16.0).strong());
                        ui.label(theme::secondary(presence.description()));
                        ui.horizontal_wrapped(|ui| {
                            if let Some(pct) = state.phone_battery_pct {
                                let charging = if state.phone_charging {
                                    " · Charging"
                                } else {
                                    ""
                                };
                                metric_tag(ui, format!("Battery {pct}%{charging}"));
                            }
                            if let Some(route) = &state.phone_route {
                                metric_tag(ui, route);
                            }
                            if let Some(rtt) = state.rtt_ms {
                                metric_tag(ui, format!("{rtt:.0} ms"));
                            }
                        });
                    } else if state.config.paired_phones.is_empty() {
                        ui.label(RichText::new("Connect your phone").size(16.0).strong());
                        ui.label(theme::secondary(
                            "Choose Pair phone to link your phone by QR code.",
                        ));
                    } else {
                        ui.label(RichText::new("Waiting for phone").size(16.0).strong());
                        ui.label(theme::secondary(
                            "Open WrenAudio on your phone to connect automatically.",
                        ));
                    }
                });
            });
        });

        let [mic_render, mic_monitor, speaker_source, speaker_loopback] =
            state.resolved_audio_endpoints(&state.config);
        let mic_disabled = disabled(&state.config.mic_render_endpoint_id);
        let speaker_disabled = state.speaker_disabled(&state.config);
        ui.label(RichText::new("Audio controls").size(15.0).strong());
        ui.columns(2, |cols| {
            let mic = theme::card(&mut cols[0], |ui| {
                let muted = matches!(state.config.mic_override, OverrideMode::Muted)
                    || state.phone_privacy_muted;
                let status = if mic_disabled || mic_render.is_none() {
                    ("Setup", theme::AMBER, theme::AMBER_BG)
                } else if muted {
                    ("Muted", theme::RED, theme::RED_BG)
                } else if state.mic_active {
                    ("Live", theme::AMBER, theme::AMBER_BG)
                } else {
                    ("Standby", theme::SECONDARY, theme::SUBTLE)
                };
                stream_header(ui, "Microphone", status);
                let capture = mic_monitor.or(mic_render);
                endpoint_caption(
                    ui,
                    capture,
                    false,
                    if mic_disabled {
                        "Disabled"
                    } else {
                        "No input selected"
                    },
                );
                level_bar(ui, self.peaks[0], theme::AMBER);
                let mode =
                    override_control(ui, &state.config.mic_override, controls && !mic_disabled);
                let (text, color) = if capture.is_some_and(|endpoint| endpoint.is_default) {
                    ("Windows Default Mic", theme::GREEN)
                } else if has_virtual_cable(state) {
                    ("Select CABLE Output in apps", theme::SECONDARY)
                } else {
                    ("Install VB-Cable", theme::AMBER)
                };
                ui.add_sized(
                    [ui.available_width(), 28.0],
                    Label::new(RichText::new(text).size(10.5).color(color)).truncate(),
                )
                .on_hover_text(text);
                mode
            })
            .inner;
            let (speaker, test) = theme::card(&mut cols[1], |ui| {
                let status = if speaker_disabled {
                    ("Disabled", theme::SECONDARY, theme::SUBTLE)
                } else if matches!(state.config.speaker_override, OverrideMode::Muted) {
                    ("Muted", theme::RED, theme::RED_BG)
                } else if state.speaker_active {
                    ("Live", theme::GREEN, theme::GREEN_BG)
                } else {
                    ("Standby", theme::SECONDARY, theme::SUBTLE)
                };
                stream_header(ui, "Speaker", status);
                endpoint_caption(
                    ui,
                    speaker_loopback.or(speaker_source),
                    state.config.speaker_render_endpoint_id.is_none()
                        && state.config.speaker_capture_endpoint_id.is_none(),
                    if speaker_disabled {
                        "Disabled"
                    } else {
                        "No output selected"
                    },
                );
                level_bar(ui, self.peaks[1], theme::GREEN);
                let mode = override_control(
                    ui,
                    &state.config.speaker_override,
                    controls && !speaker_disabled,
                );
                let test = ui
                    .add_enabled(
                        controls
                            && !speaker_disabled
                            && !state.testing_speaker
                            && matches!(state.connection, ConnectionStatus::Connected { .. }),
                        theme::secondary_button(if state.testing_speaker {
                            "Playing tone…"
                        } else {
                            "Test sound"
                        })
                        .min_size(vec2(ui.available_width(), 28.0)),
                    )
                    .clicked();
                (mode, test)
            })
            .inner;
            if let Some(mode) = mic {
                self.send(AppCommand::SetMicOverride(mode));
            }
            if let Some(mode) = speaker {
                self.send(AppCommand::SetSpeakerOverride(mode));
            }
            if test {
                self.send(AppCommand::TestSpeakerTone);
            }
        });

        let auto = theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Automatic routing").strong());
                sample_rate_tag(
                    ui,
                    [mic_render, mic_monitor, speaker_source, speaker_loopback],
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.warning(state).is_some() {
                        theme::tag(ui, "Check routing", theme::AMBER, theme::AMBER_BG);
                        false
                    } else {
                        ui.add_enabled(controls, theme::secondary_button("Auto-Configure"))
                            .clicked()
                    }
                })
                .inner
            })
            .inner
        })
        .inner;
        if auto {
            self.send(AppCommand::AutoConfigure);
        }
        if let Some(note) = self.warning(state) {
            notice(ui, note);
        }
    }

    fn routing(&mut self, ui: &mut Ui, state: &RuntimeSnapshot) {
        let controls = self.commands.is_some() && state.pairing.is_none();
        let mut config = state.config.clone();
        let resolved = state.resolved_audio_endpoints(&config);
        let automatic = [
            &config.mic_render_endpoint_id,
            &config.mic_capture_endpoint_id,
            &config.speaker_render_endpoint_id,
            &config.speaker_capture_endpoint_id,
        ]
        .into_iter()
        .all(Option::is_none);

        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Audio endpoints").size(15.0).strong());
                theme::tag(
                    ui,
                    if automatic { "Automatic" } else { "Custom" },
                    theme::ACCENT,
                    theme::ACCENT_BG,
                );
                sample_rate_tag(ui, resolved);
            });
            let [mic_render, mic_monitor, speaker_source, speaker_loopback] = resolved;
            let mic = mic_monitor.or(mic_render);
            let mic_badge = if disabled(&config.mic_render_endpoint_id) {
                "Disabled"
            } else if mic.is_some_and(|endpoint| endpoint.is_default) {
                "Windows Default"
            } else {
                "Virtual microphone"
            };
            let speaker_badge = if state.speaker_disabled(&config) {
                "Disabled"
            } else if config.speaker_render_endpoint_id.is_none()
                && config.speaker_capture_endpoint_id.is_none()
            {
                "Following Windows output"
            } else {
                "Selected output"
            };
            route_row(ui, "Mic to PC", mic, mic_badge);
            route_row(
                ui,
                "PC Audio to Phone",
                speaker_loopback.or(speaker_source),
                speaker_badge,
            );
            ui.horizontal_wrapped(|ui| {
                let auto = if automatic {
                    theme::secondary_button("Auto-Configure")
                } else {
                    theme::primary("Auto-Configure")
                };
                if ui.add_enabled(controls, auto).clicked() {
                    self.send(AppCommand::AutoConfigure);
                }
                if ui.add(theme::secondary_button("Windows Sound")).clicked() {
                    match Command::new("explorer.exe")
                        .arg("ms-settings:sound")
                        .spawn()
                    {
                        Ok(mut explorer) => {
                            let _ = std::thread::spawn(move || explorer.wait());
                            self.local_error = None;
                        }
                        Err(err) => {
                            self.local_error = Some(format!("Could not open Windows Sound: {err}"))
                        }
                    }
                }
                if ui
                    .add_enabled(controls, theme::secondary_button("Refresh"))
                    .clicked()
                {
                    self.send(AppCommand::RefreshEndpoints);
                }
                if !has_virtual_cable(state)
                    && ui.add(theme::secondary_button("Get VB-Cable")).clicked()
                {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab("https://vb-audio.com/Cable/"));
                }
            });
            if let Some(note) = self.warning(state) {
                notice(ui, note);
            }
        });

        let changed = theme::card(ui, |ui| {
            egui::CollapsingHeader::new(RichText::new("Manual Device Override").strong())
                .default_open(false)
                .show(ui, |ui| {
                    ui.add_enabled_ui(controls, |ui| {
                        let mut auto = config.clone();
                        auto.mic_render_endpoint_id = None;
                        auto.mic_capture_endpoint_id = None;
                        auto.speaker_render_endpoint_id = None;
                        auto.speaker_capture_endpoint_id = None;
                        let automatic = state.resolved_audio_endpoints(&auto);
                        Grid::new("manual_audio_devices")
                            .num_columns(2)
                            .show(ui, |ui| {
                                let mut changed = endpoint_picker(
                                    ui,
                                    "Virtual Mic Input",
                                    &mut config.mic_render_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Render),
                                    automatic[0],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "Mic Activity Monitor",
                                    &mut config.mic_capture_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Capture),
                                    automatic[1],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "PC Audio Source",
                                    &mut config.speaker_render_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Render),
                                    automatic[2],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "Loopback Capture",
                                    &mut config.speaker_capture_endpoint_id,
                                    &state.endpoints,
                                    None,
                                    automatic[3],
                                );
                                changed
                            })
                            .inner
                    })
                    .inner
                })
                .body_returned
                .unwrap_or(false)
        })
        .inner;
        if changed {
            self.send(AppCommand::ApplyConfig(Box::new(config)));
        }
    }

    fn settings(&mut self, ui: &mut Ui, state: &RuntimeSnapshot) {
        let controls = self.commands.is_some() && state.pairing.is_none();
        let mut config = state.config.clone();
        let audio_changed = theme::card(ui, |ui| {
            card_title(ui, "Audio quality");
            ui.add_enabled_ui(controls, |ui| {
                let mut changed = false;
                for (preset, label, description) in [
                    (CodecPreset::Opus5ms, "Fast", "Lower delay for calls and games. Works best on stable Wi-Fi."),
                    (CodecPreset::Opus10ms, "Balanced (recommended)", "Clear audio with lower Wi-Fi use and recovery from brief packet loss."),
                    (CodecPreset::RawPcm5ms, "Lossless", "Uncompressed audio. Uses the most bandwidth and works best on strong Wi-Fi."),
                ] {
                    changed |= ui.radio_value(&mut config.codec_preset, preset, label).changed();
                    ui.indent(label, |ui| { ui.label(theme::secondary(description)); });
                }
                ui.separator();
                card_title(ui, "Microphone");
                changed |= settings_slider(ui, &mut config.mic_gain_db, -12.0..=24.0, "Mic Boost", " dB");
                changed |= settings_slider(ui, &mut config.noise_gate_db, -80.0..=-20.0, "Noise Gate", " dB");
                changed |= ui.checkbox(&mut config.noise_suppression, "Noise Suppression").changed();
                changed
            }).inner
        }).inner;
        let (power_changed, startup) = theme::card(ui, |ui| {
            card_title(ui, "Startup and power");
            let changed = ui
                .add_enabled_ui(controls, |ui| {
                    let mic = settings_slider(
                        ui,
                        &mut config.mic_idle_timeout_ms,
                        0..=10_000,
                        "Mic Auto-Sleep",
                        " ms",
                    );
                    let speaker = settings_slider(
                        ui,
                        &mut config.speaker_idle_timeout_ms,
                        0..=15_000,
                        "Speaker Auto-Sleep",
                        " ms",
                    );
                    let sync = ui
                        .checkbox(&mut config.sync_speaker_volume, "Sync PC Volume to Phone")
                        .changed();
                    mic || speaker || sync
                })
                .inner;
            let mut autostart = self.autostart;
            let startup = ui.checkbox(&mut autostart, "Start with Windows").changed();
            (changed, startup.then_some(autostart))
        })
        .inner;
        if audio_changed || power_changed {
            self.send(AppCommand::ApplyConfig(Box::new(config)));
        }
        if let Some(enabled) = startup {
            self.set_autostart(enabled);
        }

        telemetry(ui, state);
        let action = theme::card(ui, |ui| {
            card_title(ui, "Paired phones");
            if state.config.paired_phones.is_empty() {
                ui.label(theme::secondary("No phones paired yet"));
                return ui
                    .add_enabled(controls, theme::secondary_button("Pair phone"))
                    .clicked()
                    .then_some(AppCommand::StartPairing);
            }
            let mut action = None;
            for phone in &state.config.paired_phones {
                ui.push_id(&phone.id, |ui| {
                    ui.horizontal(|ui| {
                        let name_width = (ui.available_width() - 96.0).max(0.0);
                        let _ = ui
                            .vertical(|ui| {
                                ui.set_max_width(name_width);
                                ui.add(
                                    Label::new(RichText::new(phone.name.as_str()).strong())
                                        .truncate(),
                                );
                                let short_id: String = phone.id.chars().take(14).collect();
                                metric_tag(ui, short_id);
                            })
                            .response
                            .on_hover_text(phone.id.as_str());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(controls, theme::danger("Remove")).clicked() {
                                action = Some(AppCommand::Revoke(phone.id.clone()));
                            }
                        });
                    });
                });
            }
            action
        })
        .inner;
        if let Some(action) = action {
            self.send(action);
        }
        if let Some(note) = self.warning(state) {
            notice(ui, note);
        }
    }

    fn pairing_modal(&mut self, ctx: &Context, pairing: &PairingStatus) {
        if let Some(code) = &pairing.verification_code {
            self.pairing_approval_modal(ctx, code);
            return;
        }
        if self
            .pairing_art
            .as_ref()
            .is_none_or(|art| art.uri != pairing.uri)
        {
            self.pairing_art = Some(PairingArt::new(ctx, pairing));
        }
        let Some(art) = &mut self.pairing_art else {
            return;
        };
        let (remaining, fraction) = art.countdown(pairing.remaining_seconds);
        let pin = pairing
            .pin
            .chars()
            .map(|digit| digit.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let controls = self.commands.is_some();
        let modal = Modal::new(Id::new("wren_pairing_modal"))
            .backdrop_color(Color32::from_black_alpha(170))
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(272.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Pair phone").size(19.0).strong());
                    ui.label(theme::secondary("Scan with WrenAudio on your phone."));
                    if let Some(texture) = &art.qr {
                        Frame::new()
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::same(14))
                            .fill(Color32::WHITE)
                            .show(ui, |ui| {
                                let modules = texture.size()[0] as f32;
                                let scale = ui.ctx().pixels_per_point();
                                let side =
                                    (216.0 * scale / modules).floor().max(1.0) * modules / scale;
                                ui.image((texture.id(), vec2(side, side)));
                            });
                    } else {
                        notice(ui, "Could not generate the pairing QR code.");
                    }
                    ui.label(RichText::new(pin).monospace().size(32.0).strong());
                    if let Some(address) = &art.address {
                        metric_tag(ui, address);
                    }
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .fill(theme::ACCENT)
                            .desired_width(232.0),
                    );
                    ui.label(
                        theme::secondary(format!("Expires in {remaining}s"))
                            .monospace()
                            .size(11.0),
                    );
                    ui.add_enabled(controls, theme::secondary_button("Cancel"))
                        .clicked()
                })
                .inner
            });
        if modal.inner || (controls && modal.should_close()) {
            self.send(AppCommand::CancelPairing);
        }
    }

    fn pairing_approval_modal(&mut self, ctx: &Context, code: &str) {
        let controls = self.commands.is_some();
        let modal = Modal::new(Id::new("wren_pairing_approval_modal"))
            .backdrop_color(Color32::from_black_alpha(170))
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(288.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Confirm pairing").size(19.0).strong());
                    ui.label(theme::secondary(
                        "Check that this code matches your phone before allowing it to connect.",
                    ));
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_STRONG))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.label(RichText::new(code).monospace().size(26.0).strong());
                        });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 8.0) / 2.0;
                        let cancel = ui
                            .add_enabled(
                                controls,
                                theme::secondary_button("Cancel").min_size(vec2(width, 32.0)),
                            )
                            .clicked();
                        let approve = ui
                            .add_enabled(
                                controls,
                                theme::primary("Codes match").min_size(vec2(width, 32.0)),
                            )
                            .clicked();
                        (approve, cancel)
                    })
                    .inner
                })
                .inner
            });
        let (approve, cancel) = modal.inner;
        if approve {
            self.send(AppCommand::ApprovePair(code.to_owned()));
        } else if cancel || (controls && modal.should_close()) {
            self.send(AppCommand::CancelPairing);
        }
    }
}

impl eframe::App for WrenUiApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let state = self.snapshots.as_mut().map_or_else(
            || self.initial.clone(),
            |snapshots| snapshots.borrow_and_update().clone(),
        );
        self.handle_tray(ctx, &state);
        if ctx.input(|input| input.viewport().close_requested())
            && !self.quitting
            && self.tray.is_some()
        {
            if state.pairing.is_some() {
                self.send(AppCommand::CancelPairing);
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.hidden = true;
        }
        if !self.quitting && self.activation.take_request() {
            self.open(ctx);
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        for (peak, level) in self
            .peaks
            .iter_mut()
            .zip([state.mic_level, state.speaker_level])
        {
            *peak = (*peak * (-5.0 * dt).exp()).max(level.clamp(0.0, 1.0));
        }

        let hidden = self.hidden || ctx.input(|input| input.viewport().minimized.unwrap_or(false));
        ctx.request_repaint_after(Duration::from_millis(if hidden { 150 } else { 50 }));
        if state.pairing.is_none() {
            self.pairing_art = None;
        }
        if self.quitting || hidden {
            return;
        }

        let presence = Presence::from_snapshot(&state);
        self.navigation(ctx, state.pairing.is_some());
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::CANVAS))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                            page_heading(ui, self.page, presence);
                            match self.page {
                                ConsolePage::Overview => self.overview(ui, &state, presence),
                                ConsolePage::Routing => self.routing(ui, &state),
                                ConsolePage::Settings => self.settings(ui, &state),
                            }
                        });
                    });
            });
        if let Some(pairing) = &state.pairing {
            self.pairing_modal(ctx, pairing);
        }
    }
}

#[derive(Clone, Copy)]
enum Presence {
    Offline,
    Standby,
    Mic,
    Speaker,
    Duplex,
    Muted,
}

impl Presence {
    fn from_snapshot(state: &RuntimeSnapshot) -> Self {
        match state.connection {
            ConnectionStatus::Offline => Self::Offline,
            ConnectionStatus::Listening => Self::Standby,
            ConnectionStatus::Connected { .. } => {
                let mic_muted = state.phone_privacy_muted
                    || matches!(state.config.mic_override, OverrideMode::Muted);
                let speaker_muted = state.phone_privacy_muted
                    || matches!(state.config.speaker_override, OverrideMode::Muted);
                match (
                    state.mic_active && !mic_muted,
                    state.speaker_active && !speaker_muted,
                ) {
                    (true, true) => Self::Duplex,
                    (true, false) => Self::Mic,
                    (false, true) => Self::Speaker,
                    (false, false) if mic_muted || speaker_muted => Self::Muted,
                    (false, false) => Self::Standby,
                }
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Standby => "Standby",
            Self::Mic => "Microphone live",
            Self::Speaker => "Speaker live",
            Self::Duplex => "Two-way audio",
            Self::Muted => "Muted",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Offline => "Audio service offline",
            Self::Standby => "Ready · Sleeping until PC needs audio",
            Self::Mic => "Streaming phone mic to PC",
            Self::Speaker => "Playing PC audio on phone",
            Self::Duplex => "Two-way audio with echo reduction",
            Self::Muted => "Audio is muted",
        }
    }

    fn colors(self) -> (Color32, Color32) {
        match self {
            Self::Offline => (theme::SECONDARY, theme::SUBTLE),
            Self::Standby => (theme::SECONDARY, theme::SUBTLE),
            Self::Mic => (theme::AMBER, theme::AMBER_BG),
            Self::Speaker => (theme::GREEN, theme::GREEN_BG),
            Self::Duplex => (theme::ACCENT, theme::ACCENT_BG),
            Self::Muted => (theme::RED, theme::RED_BG),
        }
    }
}

fn page_heading(ui: &mut Ui, page: ConsolePage, presence: Presence) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(page.label()).size(25.0).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (fg, bg) = presence.colors();
            theme::tag(ui, presence.label(), fg, bg);
        });
    });
}

fn phone_mark(ui: &mut Ui, presence: Presence) {
    let (rect, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
    let center = rect.center();
    let painter = ui.painter();
    let (fg, bg) = presence.colors();
    painter.rect_filled(rect, CornerRadius::same(6), bg);
    let phone = Rect::from_center_size(center, vec2(14.0, 22.0));
    painter.rect_stroke(
        phone,
        CornerRadius::same(3),
        Stroke::new(1.5_f32, fg),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [center + vec2(-2.0, 7.0), center + vec2(2.0, 7.0)],
        Stroke::new(1.5_f32, fg),
    );
}

fn stream_header(ui: &mut Ui, title: &str, (status, fg, bg): (&str, Color32, Color32)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::tag(ui, status, fg, bg)
        });
    });
}

fn short_device_name(name: &str) -> String {
    let mut chars = name.chars();
    let short: String = chars.by_ref().take(27).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

fn endpoint_caption(
    ui: &mut Ui,
    endpoint: Option<&AudioEndpointInfo>,
    automatic: bool,
    fallback: &str,
) {
    let label = endpoint.map_or_else(
        || fallback.to_owned(),
        |endpoint| {
            let name = short_device_name(&endpoint.name);
            if automatic {
                format!("Auto · {name}")
            } else {
                name
            }
        },
    );
    ui.add(Label::new(theme::secondary(label).size(11.0)).truncate())
        .on_hover_text(endpoint.map_or(fallback, |endpoint| endpoint.name.as_str()));
}

fn level_bar(ui: &mut Ui, level: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), theme::SUBTLE);
    if level > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * level, rect.height()));
        ui.painter().rect_filled(fill, CornerRadius::same(3), color);
    }
}

fn override_control(ui: &mut Ui, current: &OverrideMode, enabled: bool) -> Option<OverrideMode> {
    ui.horizontal(|ui| {
        let width = ((ui.available_width() - 8.0) / 3.0).max(0.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding.x = 6.0;
        let mut change = None;
        for (label, mode, tip) in [
            ("Auto", OverrideMode::Auto, "Stream only when needed"),
            ("On", OverrideMode::ForceOn, "Keep this stream on"),
            ("Mute", OverrideMode::Muted, "Keep this stream off"),
        ] {
            let selected = *current == mode;
            let (fg, bg, edge) = if selected {
                (theme::ACCENT, theme::ACCENT_BG, theme::BORDER_STRONG)
            } else {
                (theme::PRIMARY, theme::SUBTLE, theme::BORDER)
            };
            let button = egui::Button::new(RichText::new(label).size(11.0).color(fg))
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, edge))
                .corner_radius(CornerRadius::same(4))
                .min_size(vec2(width, 25.0))
                .selected(selected);
            if ui.add_enabled(enabled, button).on_hover_text(tip).clicked() && !selected {
                change = Some(mode);
            }
        }
        change
    })
    .inner
}

fn disabled(endpoint_id: &Option<String>) -> bool {
    endpoint_id.as_deref() == Some(DISABLED)
}

fn settings_slider<T: egui::emath::Numeric + Send + Sync>(
    ui: &mut Ui,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    label: &str,
    suffix: &str,
) -> bool {
    // Keep uncommitted slider values separate from the latest server snapshot.
    let id = ui.make_persistent_id(label);
    let mut draft = ui.data(|data| data.get_temp::<T>(id)).unwrap_or(*value);
    let response = ui.add(
        egui::Slider::new(&mut draft, range)
            .suffix(suffix)
            .text(label),
    );
    if !ui.is_enabled()
        || response.drag_stopped()
        || response.lost_focus()
        || (response.changed() && !response.is_pointer_button_down_on() && !response.has_focus())
    {
        ui.data_mut(|data| data.remove::<T>(id));
        if ui.is_enabled() && draft != *value {
            *value = draft;
            return true;
        }
    } else if response.changed() {
        ui.data_mut(|data| data.insert_temp(id, draft));
    }
    false
}

fn has_virtual_cable(state: &RuntimeSnapshot) -> bool {
    state
        .endpoints
        .iter()
        .any(|endpoint| endpoint.is_virtual_hint)
}

fn sample_rate_tag(ui: &mut Ui, endpoints: [Option<&AudioEndpointInfo>; 4]) {
    if endpoints
        .iter()
        .flatten()
        .any(|device| device.sample_rate != 48_000)
    {
        theme::tag(ui, "Resampling", theme::AMBER, theme::AMBER_BG);
    } else if endpoints.iter().any(Option::is_some) {
        theme::tag(ui, "48 kHz ready", theme::GREEN, theme::GREEN_BG);
    } else {
        theme::tag(ui, "Setup", theme::SECONDARY, theme::SUBTLE);
    }
}

fn notice(ui: &mut Ui, note: &str) {
    Frame::new()
        .fill(theme::AMBER_BG)
        .inner_margin(Margin::symmetric(10, 6))
        .corner_radius(CornerRadius::same(4))
        .show(ui, |ui| {
            ui.label(RichText::new(note).size(11.5).color(theme::AMBER))
        });
}

fn card_title(ui: &mut Ui, label: &str) {
    ui.set_width(ui.available_width());
    ui.label(RichText::new(label).size(15.0).strong());
}

fn metric_tag(ui: &mut Ui, text: impl Into<String>) {
    Frame::new()
        .fill(theme::SUBTLE)
        .inner_margin(Margin::symmetric(8, 3))
        .corner_radius(CornerRadius::same(4))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(11.0)
                    .color(theme::SECONDARY),
            )
        });
}

fn route_row(ui: &mut Ui, label: &str, device: Option<&AudioEndpointInfo>, badge: &str) {
    ui.horizontal(|ui| {
        let title_width = (ui.available_width() - 170.0).max(0.0);
        ui.vertical(|ui| {
            ui.set_max_width(title_width);
            ui.label(RichText::new(label).strong());
            endpoint_caption(ui, device, false, "No endpoint selected");
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::tag(ui, badge, theme::SECONDARY, theme::SUBTLE);
        });
    });
}

fn endpoint_picker(
    ui: &mut Ui,
    label: &str,
    selected: &mut Option<String>,
    endpoints: &[AudioEndpointInfo],
    flow: Option<EndpointFlow>,
    automatic: Option<&AudioEndpointInfo>,
) -> bool {
    ui.label(label);
    let auto_label = automatic.map_or_else(
        || "Auto".to_owned(),
        |endpoint| format!("Auto: {}", endpoint_picker_label(endpoint, flow, true)),
    );
    let selected_text = match selected.as_deref() {
        None => auto_label.clone(),
        Some(DISABLED) => "Disabled".to_owned(),
        Some(id) => endpoints
            .iter()
            .find(|endpoint| endpoint.id == id)
            .map_or_else(
                || "Unavailable device".to_owned(),
                |endpoint| endpoint_picker_label(endpoint, flow, true),
            ),
    };
    let changed = ComboBox::from_id_salt(label)
        .selected_text(selected_text)
        .width(185.0)
        .show_ui(ui, |ui| {
            let mut changed = ui.selectable_value(selected, None, auto_label).changed();
            changed |= ui
                .selectable_value(selected, Some(DISABLED.into()), "Disabled")
                .changed();
            for endpoint in endpoints
                .iter()
                .filter(|endpoint| flow.is_none_or(|flow| endpoint.flow == flow))
            {
                changed |= ui
                    .selectable_value(
                        selected,
                        Some(endpoint.id.clone()),
                        endpoint_picker_label(endpoint, flow, false),
                    )
                    .changed();
            }
            changed
        })
        .inner
        .unwrap_or(false);
    ui.end_row();
    changed
}

fn endpoint_picker_label(
    endpoint: &AudioEndpointInfo,
    flow: Option<EndpointFlow>,
    short: bool,
) -> String {
    let mut name = if short {
        short_device_name(&endpoint.name)
    } else {
        endpoint.name.clone()
    };
    if flow.is_none() {
        name.push_str(match endpoint.flow {
            EndpointFlow::Render => " (Render)",
            EndpointFlow::Capture => " (Capture)",
        });
    }
    name
}

fn telemetry(ui: &mut Ui, state: &RuntimeSnapshot) {
    theme::card(ui, |ui| {
        card_title(ui, "Live Signal Telemetry");
        let connected = matches!(state.connection, ConnectionStatus::Connected { .. });
        let rtt = state
            .rtt_ms
            .filter(|_| connected)
            .map_or_else(|| "—".to_owned(), |n| format!("{n:.0} ms"));
        let jitter = if connected {
            format!("{:.1} ms", state.jitter_ms)
        } else {
            "—".to_owned()
        };
        let loss = if connected {
            format!("{:.1}%", state.loss_pct)
        } else {
            "—".to_owned()
        };
        let bitrate = if connected
            && (state.mic_active || state.speaker_active)
            && matches!(state.config.codec_preset, CodecPreset::RawPcm5ms)
        {
            "768 kb/s"
        } else {
            "—"
        };
        ui.columns(4, |columns| {
            for (col, (label, value)) in columns.iter_mut().zip([
                ("RTT", rtt.as_str()),
                ("Jitter", jitter.as_str()),
                ("Loss", loss.as_str()),
                ("Bitrate", bitrate),
            ]) {
                col.label(theme::section_label(label));
                let response = col.add(
                    Label::new(RichText::new(value).monospace().strong().size(13.0)).truncate(),
                );
                if label == "Bitrate" {
                    let _ = response.on_hover_text(
                        "Nominal PCM payload per channel; measured bitrate is unavailable.",
                    );
                }
            }
        });
    });
}

struct PairingArt {
    uri: String,
    qr: Option<TextureHandle>,
    address: Option<String>,
    observed_seconds: u64,
    total_seconds: u64,
    observed_at: Instant,
}

impl PairingArt {
    fn new(ctx: &Context, pairing: &PairingStatus) -> Self {
        Self {
            uri: pairing.uri.clone(),
            qr: make_qr(ctx, &pairing.uri),
            address: pairing
                .uri
                .parse::<PairingUri>()
                .ok()
                .map(|uri| std::net::SocketAddr::new(uri.ip, uri.port).to_string()),
            observed_seconds: pairing.remaining_seconds,
            total_seconds: pairing.remaining_seconds.max(1),
            observed_at: Instant::now(),
        }
    }

    fn countdown(&mut self, remaining_seconds: u64) -> (u64, f32) {
        if remaining_seconds != self.observed_seconds {
            self.observed_seconds = remaining_seconds;
            self.total_seconds = self.total_seconds.max(remaining_seconds);
            self.observed_at = Instant::now();
        }
        let remaining =
            (remaining_seconds as f32 - self.observed_at.elapsed().as_secs_f32()).max(0.0);
        (
            remaining.ceil() as u64,
            (remaining / self.total_seconds as f32).clamp(0.0, 1.0),
        )
    }
}

fn make_qr(ctx: &Context, uri: &str) -> Option<TextureHandle> {
    let qr = QrCode::new(uri.as_bytes()).ok()?;
    let side = qr.width() + 8;
    let mut pixels = vec![255; side * side * 4];
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            if qr[(x, y)] == Color::Dark {
                let i = ((y + 4) * side + x + 4) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
    }
    let image = ColorImage::from_rgba_unmultiplied([side, side], &pixels);
    Some(ctx.load_texture("wren_pairing_qr", image, TextureOptions::NEAREST))
}
