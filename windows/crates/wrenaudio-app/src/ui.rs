use std::{
    process::Command,
    time::{Duration, Instant},
};

use egui::{
    pos2, vec2, Align, Button, Color32, ColorImage, ComboBox, Context, CornerRadius, Frame, Grid,
    Id, Key, Label, Layout, Margin, Modal, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, TopBottomPanel, Ui, ViewportCommand,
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingRemovePhone {
    id: String,
    name: String,
}

impl PendingRemovePhone {
    fn sync(pending: &mut Option<Self>, state: &RuntimeSnapshot) {
        if state.pairing.is_some() {
            *pending = None;
            return;
        }
        let Some(target) = pending.as_mut() else {
            return;
        };
        if let Some(phone) = state
            .config
            .paired_phones
            .iter()
            .find(|phone| phone.id == target.id)
        {
            if target.name != phone.name {
                target.name.clone_from(&phone.name);
            }
        } else {
            *pending = None;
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
    pending_remove: Option<PendingRemovePhone>,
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
            pending_remove: None,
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
                    self.pending_remove = None;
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

    fn navigation(&mut self, ctx: &Context, modal_open: bool) {
        let pair = TopBottomPanel::top("console_navigation")
            .exact_height(48.0)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .inner_margin(Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for page in ConsolePage::ALL {
                        let selected = page == self.page;
                        let response = nav_tab(ui, page, selected, !modal_open);
                        if response.clicked() {
                            self.page = page;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled(
                            self.commands.is_some() && !modal_open,
                            theme::primary("Pair phone").min_size(vec2(92.0, 30.0)),
                        )
                        .clicked()
                    })
                    .inner
                })
                .inner
            })
            .inner;
        if pair {
            self.pending_remove = None;
            self.send(AppCommand::StartPairing);
        }
    }

    fn overview(&mut self, ui: &mut Ui, state: &RuntimeSnapshot, presence: Presence) {
        let controls =
            self.commands.is_some() && state.pairing.is_none() && self.pending_remove.is_none();
        let mut open_settings = false;
        let mut open_routing = false;

        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                phone_mark(ui, presence);
                ui.vertical(|ui| {
                    let (title, instruction) = connection_summary(state, presence);
                    let quality = format!("Quality: {}", codec_label(state.config.codec_preset));
                    let quality_clicked = ui
                        .horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let clicked = clickable_metric_tag(ui, quality, controls)
                                    .on_hover_text("Open Settings to change audio quality")
                                    .clicked();
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        Label::new(RichText::new(title).size(16.0).strong())
                                            .truncate(),
                                    )
                                    .on_hover_text(title);
                                });
                                clicked
                            })
                            .inner
                        })
                        .inner;
                    if quality_clicked {
                        open_settings = true;
                    }
                    ui.label(theme::secondary(instruction));
                    if matches!(state.connection, ConnectionStatus::Connected { .. })
                        && (state.rtt_ms.is_some()
                            || state.phone_battery_pct.is_some()
                            || state.phone_route.is_some())
                    {
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            if let Some(rtt) = state.rtt_ms {
                                metric_tag(ui, format!("Ping {rtt:.0} ms")).on_hover_text(
                                    "Network round-trip ping. Actual audio delay also includes buffering and codec framing.",
                                );
                            }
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
                        });
                    }
                });
            });
        });

        let [mic_render, mic_monitor, speaker_source, speaker_loopback] =
            state.resolved_audio_endpoints(&state.config);
        let mic_disabled = disabled(&state.config.mic_render_endpoint_id);
        let speaker_disabled = state.speaker_disabled(&state.config);
        ui.label(RichText::new("Audio controls").size(14.5).strong());
        ui.columns(2, |cols| {
            let mic = theme::card(&mut cols[0], |ui| {
                let mic_muted = matches!(state.config.mic_override, OverrideMode::Muted)
                    || state.phone_privacy_muted;
                let status = stream_status(
                    state,
                    mic_disabled,
                    mic_render.is_none(),
                    mic_muted,
                    state.mic_active,
                    true,
                );
                stream_header(ui, StreamKind::Mic, "Microphone", "Phone to PC", status);
                let capture = mic_monitor.or(mic_render);
                endpoint_caption(
                    ui,
                    capture,
                    false,
                    if mic_disabled {
                        "Disabled"
                    } else {
                        "No virtual input selected"
                    },
                );
                segmented_level_meter(
                    ui,
                    if !mic_disabled && !mic_muted && state.mic_active {
                        self.peaks[0]
                    } else {
                        0.0
                    },
                    theme::AMBER,
                );
                let mode =
                    override_control(ui, &state.config.mic_override, controls && !mic_disabled);
                let (text, color, tip) = if state.phone_privacy_muted && !mic_disabled {
                    (
                        "Muted on phone",
                        theme::RED,
                        "Microphone is muted on your phone. Unmute it on the phone to resume.",
                    )
                } else if mic_disabled {
                    (
                        "Disabled in Routing",
                        theme::SECONDARY,
                        "Open Routing to enable the virtual microphone.",
                    )
                } else if capture.is_some_and(|endpoint| endpoint.is_default) {
                    (
                        "Windows default mic",
                        theme::GREEN,
                        "Windows apps using the default microphone receive your phone audio.",
                    )
                } else if has_virtual_cable(state) {
                    (
                        "Select CABLE Output in apps",
                        theme::SECONDARY,
                        "Choose CABLE Output as the microphone in your call or recording app.",
                    )
                } else {
                    (
                        "Install VB-Cable in Routing",
                        theme::AMBER,
                        "Install VB-Cable so Windows apps can use your phone as a microphone.",
                    )
                };
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 28.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(Label::new(RichText::new(text).size(11.0).color(color)).truncate())
                            .on_hover_text(tip);
                    },
                );
                mode
            })
            .inner;
            let (speaker, test) = theme::card(&mut cols[1], |ui| {
                let speaker_muted = matches!(state.config.speaker_override, OverrideMode::Muted);
                let status = stream_status(
                    state,
                    speaker_disabled,
                    speaker_loopback.is_none() && speaker_source.is_none(),
                    speaker_muted,
                    state.speaker_active,
                    false,
                );
                stream_header(ui, StreamKind::Speaker, "Speaker", "PC to phone", status);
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
                segmented_level_meter(
                    ui,
                    if !speaker_disabled && !speaker_muted && state.speaker_active {
                        self.peaks[1]
                    } else {
                        0.0
                    },
                    theme::GREEN,
                );
                let mode = override_control(
                    ui,
                    &state.config.speaker_override,
                    controls && !speaker_disabled,
                );
                let can_test = controls
                    && !speaker_disabled
                    && !speaker_muted
                    && !state.testing_speaker
                    && matches!(state.connection, ConnectionStatus::Connected { .. });
                let disabled_tip = if speaker_muted {
                    "Unmute Speaker to play a test sound."
                } else if speaker_disabled {
                    "Enable Speaker in Routing to play a test sound."
                } else if state.testing_speaker {
                    "Playing test sound…"
                } else {
                    "Connect your phone to play a test sound."
                };
                let test = ui
                    .add_enabled_ui(can_test, |ui| {
                        ui.add_sized(
                            vec2(ui.available_width(), 28.0),
                            theme::secondary_button(if state.testing_speaker {
                                "Playing tone…"
                            } else {
                                "Test sound"
                            }),
                        )
                        .on_disabled_hover_text(disabled_tip)
                        .clicked()
                    })
                    .inner;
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

        let has_routing_warning = state.routing_note.is_some();
        let (auto, go_routing) = theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audio routing").strong());
                sample_rate_tag(
                    ui,
                    [mic_render, mic_monitor, speaker_source, speaker_loopback],
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let route_btn = if has_routing_warning {
                        ui.add_enabled(controls, theme::primary("Fix routing"))
                            .clicked()
                    } else {
                        ui.add_enabled(controls, theme::secondary_button("Routing"))
                            .clicked()
                    };
                    let auto_btn = if has_routing_warning {
                        false
                    } else {
                        ui.add_enabled(controls, theme::secondary_button("Auto-configure"))
                            .clicked()
                    };
                    (auto_btn, route_btn)
                })
                .inner
            })
            .inner
        })
        .inner;
        if auto {
            self.send(AppCommand::AutoConfigure);
        }
        if go_routing {
            open_routing = true;
        }
        if let Some(note) = self.warning(state) {
            notice(ui, note);
        }
        if open_settings {
            self.page = ConsolePage::Settings;
        } else if open_routing {
            self.page = ConsolePage::Routing;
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
                "Windows default"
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
            route_row(ui, "Phone to PC (microphone)", mic, mic_badge);
            route_row(
                ui,
                "PC to phone (speaker)",
                speaker_loopback.or(speaker_source),
                speaker_badge,
            );
            ui.horizontal_wrapped(|ui| {
                let auto = if automatic {
                    theme::secondary_button("Auto-configure")
                } else {
                    theme::primary("Auto-configure")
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
            egui::CollapsingHeader::new(RichText::new("Manual device override").strong())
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
                                    "Virtual mic input",
                                    &mut config.mic_render_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Render),
                                    automatic[0],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "Mic activity monitor",
                                    &mut config.mic_capture_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Capture),
                                    automatic[1],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "PC audio source",
                                    &mut config.speaker_render_endpoint_id,
                                    &state.endpoints,
                                    Some(EndpointFlow::Render),
                                    automatic[2],
                                );
                                changed |= endpoint_picker(
                                    ui,
                                    "Loopback capture",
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
        let controls =
            self.commands.is_some() && state.pairing.is_none() && self.pending_remove.is_none();
        let mut config = state.config.clone();
        let quality_changed = theme::card(ui, |ui| {
            card_title(ui, "Audio quality");
            ui.label(theme::secondary(
                "Shared with your connected phone. Applies on the next audio stream.",
            ));
            ui.add_enabled_ui(controls, |ui| {
                let mut changed = false;
                for (preset, label, description) in [
                    (
                        CodecPreset::Opus5ms,
                        "Fast",
                        "Favors low delay for calls and games. Best on strong, stable Wi-Fi.",
                    ),
                    (
                        CodecPreset::Opus10ms,
                        "Balanced (recommended)",
                        "Clear audio with lower Wi-Fi use and recovery from brief packet loss.",
                    ),
                    (
                        CodecPreset::RawPcm5ms,
                        "Lossless",
                        "Uncompressed audio. Uses more bandwidth and adds delay. Best on strong Wi-Fi.",
                    ),
                ] {
                    changed |= ui
                        .radio_value(&mut config.codec_preset, preset, label)
                        .changed();
                    ui.indent(label, |ui| {
                        ui.label(theme::secondary(description));
                    });
                }
                changed
            })
            .inner
        })
        .inner;
        let mic_changed = theme::card(ui, |ui| {
            card_title(ui, "Microphone");
            ui.add_enabled_ui(controls, |ui| {
                let mut changed = settings_slider(
                    ui,
                    &mut config.mic_gain_db,
                    -12.0..=24.0,
                    "Mic boost",
                    " dB",
                );
                changed |= settings_slider(
                    ui,
                    &mut config.noise_gate_db,
                    -80.0..=-20.0,
                    "Noise gate",
                    " dB",
                );
                changed |= ui
                    .checkbox(&mut config.noise_suppression, "Noise suppression")
                    .changed();
                changed
            })
            .inner
        })
        .inner;
        let (power_changed, startup) = theme::card(ui, |ui| {
            card_title(ui, "Startup and power");
            let changed = ui
                .add_enabled_ui(controls, |ui| {
                    let mic = settings_slider(
                        ui,
                        &mut config.mic_idle_timeout_ms,
                        0..=10_000,
                        "Mic auto-sleep",
                        " ms",
                    );
                    let speaker = settings_slider(
                        ui,
                        &mut config.speaker_idle_timeout_ms,
                        0..=15_000,
                        "Speaker auto-sleep",
                        " ms",
                    );
                    let sync = ui
                        .checkbox(&mut config.sync_speaker_volume, "Sync PC volume to phone")
                        .changed();
                    mic || speaker || sync
                })
                .inner;
            let mut autostart = self.autostart;
            let startup = ui.checkbox(&mut autostart, "Start with Windows").changed();
            (changed, startup.then_some(autostart))
        })
        .inner;
        if quality_changed || mic_changed || power_changed {
            self.send(AppCommand::ApplyConfig(Box::new(config)));
        }
        if let Some(enabled) = startup {
            self.set_autostart(enabled);
        }

        telemetry(ui, state);
        let (start_pair, remove_target) = theme::card(ui, |ui| {
            card_title(ui, "Paired phones");
            if state.config.paired_phones.is_empty() {
                ui.label(theme::secondary("No phones paired yet."));
                let pair = ui
                    .add_enabled(controls, theme::secondary_button("Pair phone"))
                    .clicked();
                return (pair, None);
            }
            let mut remove = None;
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
                                remove = Some(PendingRemovePhone {
                                    id: phone.id.clone(),
                                    name: phone.name.clone(),
                                });
                            }
                        });
                    });
                });
            }
            (false, remove)
        })
        .inner;
        if start_pair {
            self.pending_remove = None;
            self.send(AppCommand::StartPairing);
        } else if let Some(target) = remove_target {
            self.pending_remove = Some(target);
        }
        if let Some(note) = self.warning(state) {
            notice(ui, note);
        }
    }

    fn remove_phone_modal(&mut self, ctx: &Context) {
        let Some(target) = self.pending_remove.clone() else {
            return;
        };
        let controls = self.commands.is_some();
        let escape_pressed = ctx.input(|input| input.key_pressed(Key::Escape));
        let modal = Modal::new(Id::new("wren_remove_phone_modal"))
            .backdrop_color(Color32::from_black_alpha(170))
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(300.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Remove phone").size(18.0).strong());
                    ui.add_space(4.0);
                    ui.label(theme::secondary(format!(
                        "Remove {}? You will need to pair it again before it can reconnect.",
                        target.name
                    )));
                    ui.add_space(6.0);
                    let short_id: String = target.id.chars().take(16).collect();
                    metric_tag(ui, format!("ID {short_id}")).on_hover_text(target.id.as_str());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 8.0) / 2.0;
                        let cancel = ui
                            .add(theme::secondary_button("Cancel").min_size(vec2(width, 32.0)))
                            .clicked();
                        let confirm = ui
                            .add_enabled(
                                controls,
                                theme::danger("Remove").min_size(vec2(width, 32.0)),
                            )
                            .clicked();
                        (confirm, cancel)
                    })
                    .inner
                })
                .inner
            });
        let (confirm, cancel) = modal.inner;
        if confirm {
            self.pending_remove = None;
            self.send(AppCommand::Revoke(target.id));
        } else if cancel || escape_pressed || modal.should_close() {
            self.pending_remove = None;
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
        PendingRemovePhone::sync(&mut self.pending_remove, &state);
        if self.quitting || hidden {
            return;
        }

        let presence = Presence::from_snapshot(&state);
        let modal_open = state.pairing.is_some() || self.pending_remove.is_some();
        self.navigation(ctx, modal_open);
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
        } else if self.pending_remove.is_some() {
            self.remove_phone_modal(ctx);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Offline,
    Waiting,
    Ready,
    Mic,
    Speaker,
    Duplex,
    Muted,
}

impl Presence {
    fn from_snapshot(state: &RuntimeSnapshot) -> Self {
        match state.connection {
            ConnectionStatus::Offline => Self::Offline,
            ConnectionStatus::Listening => Self::Waiting,
            ConnectionStatus::Connected { .. } => {
                let mic_disabled = disabled(&state.config.mic_render_endpoint_id);
                let speaker_disabled = state.speaker_disabled(&state.config);
                let mic_muted = !mic_disabled
                    && (state.phone_privacy_muted
                        || matches!(state.config.mic_override, OverrideMode::Muted));
                let speaker_muted = !speaker_disabled
                    && matches!(state.config.speaker_override, OverrideMode::Muted);
                match (
                    !mic_disabled && state.mic_active && !mic_muted,
                    !speaker_disabled && state.speaker_active && !speaker_muted,
                ) {
                    (true, true) => Self::Duplex,
                    (true, false) => Self::Mic,
                    (false, true) => Self::Speaker,
                    (false, false) if mic_muted || speaker_muted => Self::Muted,
                    (false, false) => Self::Ready,
                }
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Waiting => "Waiting",
            Self::Ready => "Ready",
            Self::Mic => "Microphone live",
            Self::Speaker => "Speaker live",
            Self::Duplex => "Two-way audio",
            Self::Muted => "Muted",
        }
    }

    fn description(self, state: &RuntimeSnapshot) -> &'static str {
        match self {
            Self::Offline => "Audio service is offline. Restart WrenAudio to reconnect.",
            Self::Waiting => {
                if state.config.paired_phones.is_empty() {
                    "Choose Pair phone to link your Android phone."
                } else {
                    "Open WrenAudio on your phone to connect automatically."
                }
            }
            Self::Ready => "Connected. Audio starts automatically when Windows needs it.",
            Self::Mic => "Streaming phone microphone to Windows.",
            Self::Speaker => "Playing Windows audio on your phone.",
            Self::Duplex => {
                "Streaming phone microphone to Windows and playing Windows audio on your phone."
            }
            Self::Muted => {
                let mic_muted = !disabled(&state.config.mic_render_endpoint_id)
                    && (state.phone_privacy_muted
                        || matches!(state.config.mic_override, OverrideMode::Muted));
                let speaker_muted = !state.speaker_disabled(&state.config)
                    && matches!(state.config.speaker_override, OverrideMode::Muted);
                match (mic_muted, speaker_muted) {
                    (true, true) => "Microphone and speaker are muted.",
                    (true, false) if state.phone_privacy_muted => {
                        "Microphone is muted on your phone."
                    }
                    (true, false) => "Microphone is muted.",
                    (false, true) => "Speaker is muted.",
                    (false, false) => "Audio is muted.",
                }
            }
        }
    }

    fn colors(self) -> (Color32, Color32) {
        match self {
            Self::Offline => (theme::RED, theme::RED_BG),
            Self::Waiting => (theme::SECONDARY, theme::SUBTLE),
            Self::Ready => (theme::ACCENT, theme::ACCENT_BG),
            Self::Mic => (theme::AMBER, theme::AMBER_BG),
            Self::Speaker => (theme::GREEN, theme::GREEN_BG),
            Self::Duplex => (theme::ACCENT, theme::ACCENT_BG),
            Self::Muted => (theme::RED, theme::RED_BG),
        }
    }
}

fn connection_summary(state: &RuntimeSnapshot, presence: Presence) -> (&str, &'static str) {
    let title = match &state.connection {
        ConnectionStatus::Connected { phone_name, .. } => phone_name.as_str(),
        ConnectionStatus::Listening if state.config.paired_phones.is_empty() => "No phone paired",
        ConnectionStatus::Listening => "Waiting for phone",
        ConnectionStatus::Offline => "Audio service offline",
    };
    (title, presence.description(state))
}

fn codec_label(preset: CodecPreset) -> &'static str {
    match preset {
        CodecPreset::Opus5ms => "Fast",
        CodecPreset::Opus10ms => "Balanced",
        CodecPreset::RawPcm5ms => "Lossless",
    }
}

#[derive(Clone, Copy)]
enum StreamKind {
    Mic,
    Speaker,
}

fn stream_status(
    state: &RuntimeSnapshot,
    is_disabled: bool,
    needs_setup: bool,
    is_muted: bool,
    is_active: bool,
    is_mic: bool,
) -> (&'static str, Color32, Color32) {
    if is_disabled {
        ("Disabled", theme::SECONDARY, theme::SUBTLE)
    } else if needs_setup {
        ("Setup", theme::AMBER, theme::AMBER_BG)
    } else if is_muted {
        ("Muted", theme::RED, theme::RED_BG)
    } else {
        match state.connection {
            ConnectionStatus::Offline => ("Offline", theme::RED, theme::RED_BG),
            ConnectionStatus::Listening => ("Waiting", theme::SECONDARY, theme::SUBTLE),
            ConnectionStatus::Connected { .. } if is_active => {
                if is_mic {
                    ("Live", theme::AMBER, theme::AMBER_BG)
                } else {
                    ("Live", theme::GREEN, theme::GREEN_BG)
                }
            }
            ConnectionStatus::Connected { .. } => ("Ready", theme::ACCENT, theme::ACCENT_BG),
        }
    }
}

fn nav_tab(ui: &mut Ui, page: ConsolePage, selected: bool, enabled: bool) -> Response {
    let label = page.label();
    let font_id = egui::FontId::proportional(13.0);
    let text_color = if !enabled {
        theme::BORDER_STRONG
    } else if selected {
        theme::PRIMARY
    } else {
        theme::SECONDARY
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, text_color);
    let icon_space = 15.0;
    let icon_gap = 7.0;
    let pad_x = 12.0;
    let desired = vec2(
        (pad_x * 2.0 + icon_space + icon_gap + galley.size().x).max(82.0),
        32.0,
    );
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label)
    });

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = enabled && response.hovered();
        let focused = enabled && response.has_focus();
        if hovered && !selected {
            painter.rect_filled(rect, CornerRadius::same(4), theme::SUBTLE);
        }
        if focused {
            painter.rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(4),
                Stroke::new(1.5_f32, theme::ACCENT),
                StrokeKind::Inside,
            );
        }

        let fg = if !enabled {
            theme::BORDER_STRONG
        } else if selected || hovered || focused {
            theme::PRIMARY
        } else {
            theme::SECONDARY
        };
        let icon_color = if !enabled {
            theme::BORDER_STRONG
        } else if selected {
            theme::ACCENT
        } else {
            fg
        };

        let content_w = icon_space + icon_gap + galley.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        let icon_center = pos2(start_x + icon_space * 0.5, rect.center().y);
        paint_nav_symbol(painter, page, icon_center, icon_color);

        let text_galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), egui::FontId::proportional(13.0), fg);
        let text_pos = pos2(
            start_x + icon_space + icon_gap,
            rect.center().y - text_galley.size().y * 0.5,
        );
        painter.galley(text_pos, text_galley, fg);

        if selected {
            let line = Rect::from_center_size(
                rect.center_bottom() - vec2(0.0, 1.0),
                vec2((rect.width() - 18.0).max(16.0), 2.0),
            );
            painter.rect_filled(line, CornerRadius::same(1), theme::ACCENT);
        }
    }
    response
}

fn paint_nav_symbol(painter: &egui::Painter, page: ConsolePage, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.35_f32, color);
    match page {
        ConsolePage::Overview => {
            // Three crisp signal bars suggesting live audio overview.
            painter.line_segment([c + vec2(-4.5, 4.5), c + vec2(-4.5, 0.0)], stroke);
            painter.line_segment([c + vec2(0.0, 4.5), c + vec2(0.0, -4.5)], stroke);
            painter.line_segment([c + vec2(4.5, 4.5), c + vec2(4.5, -1.8)], stroke);
        }
        ConsolePage::Routing => {
            // Opposite horizontal route arrows (Phone <-> PC).
            painter.line_segment([c + vec2(-5.5, -2.5), c + vec2(4.5, -2.5)], stroke);
            painter.line_segment([c + vec2(2.0, -5.0), c + vec2(4.8, -2.5)], stroke);
            painter.line_segment([c + vec2(2.0, 0.0), c + vec2(4.8, -2.5)], stroke);
            painter.line_segment([c + vec2(5.5, 2.5), c + vec2(-4.5, 2.5)], stroke);
            painter.line_segment([c + vec2(-2.0, 0.0), c + vec2(-4.8, 2.5)], stroke);
            painter.line_segment([c + vec2(-2.0, 5.0), c + vec2(-4.8, 2.5)], stroke);
        }
        ConsolePage::Settings => {
            // Minimal dual-slider tuning glyph.
            painter.line_segment([c + vec2(-5.5, -2.8), c + vec2(5.5, -2.8)], stroke);
            painter.circle_filled(c + vec2(-1.5, -2.8), 2.0, color);
            painter.line_segment([c + vec2(-5.5, 2.8), c + vec2(5.5, 2.8)], stroke);
            painter.circle_filled(c + vec2(2.0, 2.8), 2.0, color);
        }
    }
}

fn paint_stream_icon(painter: &egui::Painter, kind: StreamKind, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    match kind {
        StreamKind::Mic => {
            let capsule = Rect::from_center_size(c + vec2(0.0, -2.5), vec2(5.5, 8.5));
            painter.rect_stroke(capsule, CornerRadius::same(3), stroke, StrokeKind::Middle);
            // U-cradle approximated by clean bottom segments.
            painter.line_segment([c + vec2(-5.0, -1.0), c + vec2(-5.0, 2.0)], stroke);
            painter.line_segment([c + vec2(-5.0, 2.0), c + vec2(-2.5, 4.2)], stroke);
            painter.line_segment([c + vec2(-2.5, 4.2), c + vec2(2.5, 4.2)], stroke);
            painter.line_segment([c + vec2(2.5, 4.2), c + vec2(5.0, 2.0)], stroke);
            painter.line_segment([c + vec2(5.0, 2.0), c + vec2(5.0, -1.0)], stroke);
            painter.line_segment([c + vec2(0.0, 4.2), c + vec2(0.0, 6.5)], stroke);
            painter.line_segment([c + vec2(-2.8, 6.5), c + vec2(2.8, 6.5)], stroke);
        }
        StreamKind::Speaker => {
            // Geometric speaker cone + two crisp wave strokes.
            let body = [
                c + vec2(-5.5, -2.2),
                c + vec2(-2.5, -2.2),
                c + vec2(0.8, -5.0),
                c + vec2(0.8, 5.0),
                c + vec2(-2.5, 2.2),
                c + vec2(-5.5, 2.2),
                c + vec2(-5.5, -2.2),
            ];
            for edge in body.windows(2) {
                painter.line_segment([edge[0], edge[1]], stroke);
            }
            painter.line_segment([c + vec2(3.4, -2.2), c + vec2(3.4, 2.2)], stroke);
            painter.line_segment([c + vec2(5.8, -4.0), c + vec2(5.8, 4.0)], stroke);
        }
    }
}

fn page_heading(ui: &mut Ui, page: ConsolePage, presence: Presence) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(page.label()).size(22.0).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (fg, bg) = presence.colors();
            theme::tag(ui, presence.label(), fg, bg);
        });
    });
}

fn phone_mark(ui: &mut Ui, presence: Presence) {
    let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
    let center = rect.center();
    let painter = ui.painter();
    let (fg, bg) = presence.colors();
    painter.rect_filled(rect, CornerRadius::same(6), bg);
    let phone = Rect::from_center_size(center, vec2(13.0, 21.0));
    painter.rect_stroke(
        phone,
        CornerRadius::same(3),
        Stroke::new(1.5_f32, fg),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [center + vec2(-2.0, 6.5), center + vec2(2.0, 6.5)],
        Stroke::new(1.5_f32, fg),
    );
}

fn stream_header(
    ui: &mut Ui,
    kind: StreamKind,
    title: &str,
    direction: &str,
    (status, fg, bg): (&str, Color32, Color32),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icon_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        paint_stream_icon(ui.painter(), kind, icon_rect.center(), fg);
        ui.label(RichText::new(title).size(14.0).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::tag(ui, status, fg, bg);
        });
    });
    ui.label(RichText::new(direction).size(11.0).color(theme::SECONDARY));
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
            if automatic {
                format!("Auto · {}", endpoint.name)
            } else {
                endpoint.name.clone()
            }
        },
    );
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 16.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(Label::new(theme::secondary(label).size(11.0)).truncate())
                .on_hover_text(endpoint.map_or(fallback, |endpoint| endpoint.name.as_str()));
        },
    );
}

fn segmented_level_meter(ui: &mut Ui, level: f32, color: Color32) {
    const SEGMENTS: usize = 16;
    const GAP: f32 = 2.0;
    let width = ui.available_width().max(32.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let seg_w = ((rect.width() - GAP * (SEGMENTS - 1) as f32) / SEGMENTS as f32).max(1.0);
    let clamped = level.clamp(0.0, 1.0);
    let lit = (clamped * SEGMENTS as f32).ceil() as usize;
    let painter = ui.painter();
    for idx in 0..SEGMENTS {
        let x = rect.min.x + idx as f32 * (seg_w + GAP);
        let seg = Rect::from_min_size(pos2(x, rect.min.y), vec2(seg_w, rect.height()));
        let fill = if idx < lit { color } else { theme::SUBTLE };
        painter.rect_filled(seg, CornerRadius::same(1), fill);
    }
}

fn override_control(ui: &mut Ui, current: &OverrideMode, enabled: bool) -> Option<OverrideMode> {
    Frame::new()
        .fill(theme::CANVAS)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding = vec2(4.0, 3.0);
                let width = ((ui.available_width() - 4.0) / 3.0).max(0.0);
                let mut change = None;
                for (label, mode, tip) in [
                    ("Auto", OverrideMode::Auto, "Stream only when needed"),
                    ("On", OverrideMode::ForceOn, "Keep this stream on"),
                    ("Mute", OverrideMode::Muted, "Keep this stream muted"),
                ] {
                    let selected = *current == mode;
                    let (fg, bg, edge) = if selected {
                        if mode == OverrideMode::Muted {
                            (theme::RED, theme::RED_BG, theme::RED)
                        } else {
                            (theme::ACCENT, theme::ACCENT_BG, theme::ACCENT)
                        }
                    } else {
                        (theme::SECONDARY, Color32::TRANSPARENT, Color32::TRANSPARENT)
                    };
                    let button = Button::new(RichText::new(label).size(11.0).color(fg))
                        .fill(bg)
                        .stroke(Stroke::new(1.0_f32, edge))
                        .corner_radius(CornerRadius::same(3))
                        .min_size(vec2(width, 24.0))
                        .selected(selected);
                    if ui.add_enabled(enabled, button).on_hover_text(tip).clicked() && !selected {
                        change = Some(mode);
                    }
                }
                change
            })
            .inner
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
        .stroke(Stroke::new(1.0_f32, theme::AMBER.gamma_multiply(0.45)))
        .inner_margin(Margin::symmetric(10, 7))
        .corner_radius(CornerRadius::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(note).size(11.5).color(theme::AMBER));
        });
}

fn card_title(ui: &mut Ui, label: &str) {
    ui.set_width(ui.available_width());
    ui.label(RichText::new(label).size(14.5).strong());
}

fn metric_tag(ui: &mut Ui, text: impl Into<String>) -> Response {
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
        })
        .response
}

fn clickable_metric_tag(ui: &mut Ui, text: impl Into<String>, enabled: bool) -> Response {
    ui.add_enabled(
        enabled,
        Button::new(
            RichText::new(text)
                .monospace()
                .size(11.0)
                .color(theme::ACCENT),
        )
        .fill(theme::ACCENT_BG)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(CornerRadius::same(4)),
    )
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

fn telemetry_values(state: &RuntimeSnapshot) -> [(&'static str, String); 4] {
    let connected = matches!(state.connection, ConnectionStatus::Connected { .. });
    let rtt = state
        .rtt_ms
        .filter(|_| connected)
        .map_or_else(|| "—".to_owned(), |n| format!("{n:.0} ms"));
    let mic_streaming = connected && state.mic_active;
    let jitter = if mic_streaming {
        format!("{:.1} ms", state.jitter_ms)
    } else {
        "—".to_owned()
    };
    let loss = if mic_streaming {
        format!("{:.1}%", state.loss_pct)
    } else {
        "—".to_owned()
    };
    let frame = if connected && (state.mic_active || state.speaker_active) {
        match state.config.codec_preset {
            CodecPreset::Opus5ms | CodecPreset::RawPcm5ms => "5 ms",
            CodecPreset::Opus10ms => "10 ms",
        }
    } else {
        "—"
    };
    [
        ("Network ping", rtt),
        ("Mic jitter", jitter),
        ("Mic loss", loss),
        ("Frame", frame.to_owned()),
    ]
}

fn telemetry(ui: &mut Ui, state: &RuntimeSnapshot) {
    theme::card(ui, |ui| {
        card_title(ui, "Signal telemetry");
        let metrics = telemetry_values(state);
        ui.columns(4, |columns| {
            for (col, (label, value)) in columns.iter_mut().zip(metrics.iter()) {
                col.label(theme::section_label(label));
                let response = col.add(
                    Label::new(RichText::new(value.as_str()).monospace().strong().size(13.0))
                        .truncate(),
                );
                if *label == "Network ping" {
                    let _ = response.on_hover_text(
                        "Network round-trip ping. Actual audio delay also includes buffering and codec framing.",
                    );
                } else if *label == "Frame" {
                    let _ = response.on_hover_text(
                        "Configured audio packet frame size (5 ms or 10 ms) while streaming.",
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

#[cfg(test)]
mod tests {
    use super::*;
    use wrenaudio_net::{AppConfig, PairedPhone};

    fn connected_snapshot() -> RuntimeSnapshot {
        let mut state = RuntimeSnapshot::offline(AppConfig::default(), None);
        state.connection = ConnectionStatus::Connected {
            phone_id: "phone-1".into(),
            phone_name: "Pixel 9".into(),
        };
        state
    }

    #[test]
    fn presence_distinguishes_offline_waiting_and_ready() {
        let mut state = RuntimeSnapshot::offline(AppConfig::default(), None);
        assert_eq!(Presence::from_snapshot(&state), Presence::Offline);
        assert_eq!(Presence::from_snapshot(&state).label(), "Offline");

        state.connection = ConnectionStatus::Listening;
        assert_eq!(Presence::from_snapshot(&state), Presence::Waiting);
        assert_eq!(Presence::from_snapshot(&state).label(), "Waiting");

        let ready = connected_snapshot();
        assert_eq!(Presence::from_snapshot(&ready), Presence::Ready);
        assert_eq!(Presence::from_snapshot(&ready).label(), "Ready");
    }

    #[test]
    fn phone_privacy_mute_only_affects_microphone_presence() {
        let mut state = connected_snapshot();
        state.phone_privacy_muted = true;
        state.speaker_active = true;
        assert_eq!(Presence::from_snapshot(&state), Presence::Speaker);

        state.speaker_active = false;
        assert_eq!(Presence::from_snapshot(&state), Presence::Muted);
        assert_eq!(
            Presence::Muted.description(&state),
            "Microphone is muted on your phone."
        );
    }

    #[test]
    fn stream_status_separates_disabled_setup_muted_waiting_and_ready() {
        let mut state = RuntimeSnapshot::offline(AppConfig::default(), None);
        assert_eq!(
            stream_status(&state, true, true, true, false, true).0,
            "Disabled"
        );
        assert_eq!(
            stream_status(&state, false, true, false, false, true).0,
            "Setup"
        );
        assert_eq!(
            stream_status(&state, false, false, true, false, true).0,
            "Muted"
        );
        assert_eq!(
            stream_status(&state, false, false, false, false, true).0,
            "Offline"
        );

        state.connection = ConnectionStatus::Listening;
        assert_eq!(
            stream_status(&state, false, false, false, false, true).0,
            "Waiting"
        );

        let connected = connected_snapshot();
        assert_eq!(
            stream_status(&connected, false, false, false, false, true).0,
            "Ready"
        );
        assert_eq!(
            stream_status(&connected, false, false, false, true, true).0,
            "Live"
        );
        assert_eq!(
            stream_status(&connected, false, false, false, true, false).0,
            "Live"
        );
    }

    #[test]
    fn pending_remove_sync_clears_on_pairing_and_stale_target() {
        let mut config = AppConfig::default();
        config.paired_phones.push(PairedPhone {
            id: "abc123".into(),
            name: "Pixel".into(),
            public_key_b64: String::new(),
            paired_at_unix: 1,
        });
        let mut state = RuntimeSnapshot::offline(config, None);
        let mut pending = Some(PendingRemovePhone {
            id: "abc123".into(),
            name: "Old Name".into(),
        });

        PendingRemovePhone::sync(&mut pending, &state);
        assert_eq!(
            pending,
            Some(PendingRemovePhone {
                id: "abc123".into(),
                name: "Pixel".into(),
            })
        );

        state.pairing = Some(PairingStatus {
            pin: "123456".into(),
            uri: "wrenaudio://pair".into(),
            remaining_seconds: 60,
            verification_code: None,
        });
        PendingRemovePhone::sync(&mut pending, &state);
        assert_eq!(pending, None);

        state.pairing = None;
        pending = Some(PendingRemovePhone {
            id: "missing-id".into(),
            name: "Ghost".into(),
        });
        PendingRemovePhone::sync(&mut pending, &state);
        assert_eq!(pending, None);
    }

    #[test]
    fn codec_labels_match_quality_tiers() {
        assert_eq!(codec_label(CodecPreset::Opus5ms), "Fast");
        assert_eq!(codec_label(CodecPreset::Opus10ms), "Balanced");
        assert_eq!(codec_label(CodecPreset::RawPcm5ms), "Lossless");
    }

    #[test]
    fn telemetry_hides_mic_jitter_and_loss_when_mic_inactive() {
        let mut state = connected_snapshot();
        state.rtt_ms = Some(12.0);
        state.jitter_ms = 0.0;
        state.loss_pct = 0.0;
        state.speaker_active = true;
        state.mic_active = false;
        state.config.codec_preset = CodecPreset::Opus10ms;
        assert_eq!(
            telemetry_values(&state),
            [
                ("Network ping", "12 ms".to_owned()),
                ("Mic jitter", "—".to_owned()),
                ("Mic loss", "—".to_owned()),
                ("Frame", "10 ms".to_owned()),
            ]
        );

        state.mic_active = true;
        state.jitter_ms = 1.4;
        state.loss_pct = 0.2;
        state.config.codec_preset = CodecPreset::Opus5ms;
        assert_eq!(
            telemetry_values(&state),
            [
                ("Network ping", "12 ms".to_owned()),
                ("Mic jitter", "1.4 ms".to_owned()),
                ("Mic loss", "0.2%".to_owned()),
                ("Frame", "5 ms".to_owned()),
            ]
        );
    }
}
