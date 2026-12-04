use std::{f32::consts::PI, time::Instant};

use egui::{
    Align2, Area, Color32, Context, CornerRadius, CursorIcon, FontId, Id, Mesh, Order, Painter,
    Pos2, Rect, Sense, Shape, Stroke, pos2, vec2,
};

use crate::theme;

const CAPSULE_WIDTH: f32 = 306.0;
const HEIGHT: f32 = 54.0;
const RADIUS: f32 = 27.0;
const GAP: f32 = 10.0;
const SLOT_WIDTH: f32 = CAPSULE_WIDTH / 3.0;
const INSET: f32 = 4.0;

const SPRING_MS: f64 = 600.0_f64;
const SPRING_SPEED: f64 = std::f64::consts::TAU / 0.4;
const SPRING_DAMPING: f64 = 0.65_f64;
const STRETCH_SHARE: f32 = 0.22_f32;
const STRETCH_THIN: f32 = 0.12_f32;
const BUBBLE_SWELL: f32 = 0.08_f32;
const SLIDE_MS: f32 = 280.0_f32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavTab {
    Overview,
    Routing,
    Settings,
}

impl NavTab {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Routing, Self::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Routing => "Routing",
            Self::Settings => "Settings",
        }
    }

    fn center_x(self) -> f32 {
        let index = match self {
            Self::Overview => 0.0,
            Self::Routing => 1.0,
            Self::Settings => 2.0,
        };
        (index + 0.5) * SLOT_WIDTH
    }
}

pub struct FloatingGlassNavState {
    current: NavTab,
    from_x: f32,
    to_x: f32,
    anim_start: Option<Instant>,
    initialized: bool,
    pressed: bool,
    hold_amount: f32,
}

impl Default for FloatingGlassNavState {
    fn default() -> Self {
        Self::new(NavTab::Overview)
    }
}

impl FloatingGlassNavState {
    pub fn new(current: NavTab) -> Self {
        Self {
            current,
            from_x: 0.0,
            to_x: 0.0,
            anim_start: None,
            initialized: false,
            pressed: false,
            hold_amount: 0.0,
        }
    }

    pub fn current(&self) -> NavTab {
        self.current
    }

    fn elapsed_ms(&self, now: Instant) -> f64 {
        self.anim_start.map_or(SPRING_MS, |start| {
            now.saturating_duration_since(start).as_secs_f64() * 1000.0
        })
    }

    fn center_x(&self, elapsed_ms: f64) -> f32 {
        self.from_x + (self.to_x - self.from_x) * spring_progress(elapsed_ms) as f32
    }

    fn select(&mut self, tab: NavTab, now: Instant) {
        if self.current != tab {
            // Retarget from the rendered position even if the prior spring is still in flight.
            self.from_x = self.center_x(self.elapsed_ms(now));
            self.to_x = tab.center_x();
            self.current = tab;
            self.anim_start = Some(now);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassNavAction {
    None,
    PairPhone,
}

pub fn show(
    ctx: &Context,
    state: &mut FloatingGlassNavState,
    enabled: bool,
    pair_enabled: bool,
) -> GlassNavAction {
    Area::new(Id::new("wren_liquid_glass_nav"))
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))
        .order(Order::Foreground)
        .movable(false)
        .show(ctx, |ui| {
            let now = Instant::now();
            if !state.initialized {
                state.to_x = state.current.center_x();
                state.from_x = state.to_x;
                state.initialized = true;
            }

            let origin = ui.min_rect().min;
            ui.set_min_size(vec2(CAPSULE_WIDTH + GAP + HEIGHT, HEIGHT));
            let capsule = Rect::from_min_size(origin, vec2(CAPSULE_WIDTH, HEIGHT));
            let pair = Rect::from_min_size(
                origin + vec2(CAPSULE_WIDTH + GAP, 0.0),
                vec2(HEIGHT, HEIGHT),
            );

            state.pressed = false;
            let tab_sense = if enabled { Sense::click() } else { Sense::hover() };
            let tabs = NavTab::ALL.map(|tab| {
                let rect = Rect::from_center_size(
                    pos2(origin.x + tab.center_x(), capsule.center().y),
                    vec2(SLOT_WIDTH, HEIGHT),
                );
                let response = ui.allocate_rect(rect, tab_sense);
                if enabled {
                    if response.clicked() {
                        state.select(tab, now);
                    }
                    state.pressed |= response.is_pointer_button_down_on();
                    response.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    response
                }
            });
            let pair_response = ui.allocate_rect(
                pair,
                if pair_enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let on_pair = |pointer: Pos2| (pointer - pair.center()).length_sq() <= RADIUS * RADIUS;
            let pair_hovered = pair_enabled
                && pair_response.hovered()
                && pair_response.hover_pos().is_some_and(on_pair);
            let pair_clicked = pair_enabled
                && pair_response.clicked()
                && pair_response.interact_pointer_pos().is_none_or(on_pair);
            if pair_hovered {
                let _ = pair_response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Pair a new phone");
            }

            let hold_target = if state.pressed { 1.0 } else { 0.0 };
            let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.05);
            state.hold_amount += (hold_target - state.hold_amount) * (1.0 - (-24.0 * dt).exp());
            if (hold_target - state.hold_amount).abs() < 0.005 {
                state.hold_amount = hold_target;
            } else {
                ctx.request_repaint();
            }

            let elapsed = state.elapsed_ms(now);
            if elapsed < SPRING_MS {
                ctx.request_repaint();
            } else {
                state.anim_start = None;
                state.from_x = state.to_x;
            }

            let painter = ui.painter();
            glass_base(painter, capsule);
            glass_base(painter, pair);
            if pair_hovered {
                painter.rect_filled(pair.shrink(1.0), CornerRadius::same(26), white(12));
            }
            selection(painter, capsule, state, elapsed);
            glass_rim(painter, capsule);
            glass_rim(painter, pair);

            for (tab, response) in NavTab::ALL.into_iter().zip(tabs) {
                let color = if !enabled {
                    theme::TERTIARY
                } else if state.current == tab || response.hovered() {
                    theme::PRIMARY
                } else {
                    theme::SECONDARY
                };
                let center = response.rect.center();
                icon(painter, tab, center - vec2(0.0, 7.0), color);
                painter.text(
                    center + vec2(0.0, 12.0),
                    Align2::CENTER_CENTER,
                    tab.label(),
                    FontId::proportional(11.0),
                    color,
                );
            }

            let plus_color = if pair_hovered {
                Color32::WHITE
            } else if pair_enabled {
                theme::PRIMARY
            } else {
                theme::TERTIARY
            };
            let center = pair.center();
            round_line(
                painter,
                center,
                vec2(-7.0, 0.0),
                vec2(7.0, 0.0),
                1.8,
                plus_color,
            );
            round_line(
                painter,
                center,
                vec2(0.0, -7.0),
                vec2(0.0, 7.0),
                1.8,
                plus_color,
            );

            if pair_clicked {
                GlassNavAction::PairPhone
            } else {
                GlassNavAction::None
            }
        })
        .inner
}

fn spring_progress(elapsed_ms: f64) -> f64 {
    if elapsed_ms >= SPRING_MS {
        return 1.0;
    }
    let t = elapsed_ms.max(0.0) / 1000.0;
    let fade = SPRING_SPEED * SPRING_DAMPING;
    let swing = SPRING_SPEED * (1.0 - SPRING_DAMPING * SPRING_DAMPING).sqrt();
    1.0 - (-fade * t).exp() * ((swing * t).cos() + (fade / swing) * (swing * t).sin())
}

fn selection(painter: &Painter, capsule: Rect, state: &FloatingGlassNavState, elapsed: f64) {
    let p = spring_progress(elapsed) as f32;
    let stretch = if p > 0.0 && p < 1.0 {
        (PI * p).sin()
    } else {
        0.0
    };
    let travel = (state.to_x - state.from_x).abs();
    let swell = if elapsed < f64::from(SLIDE_MS) {
        BUBBLE_SWELL * (PI * elapsed as f32 / SLIDE_MS).sin()
    } else {
        0.0
    };
    let width = (SLOT_WIDTH - 2.0 * INSET + travel * STRETCH_SHARE * stretch) * (1.0 + swell);
    let height = (HEIGHT - 2.0 * INSET)
        * (1.0 - STRETCH_THIN * stretch + swell - 0.04 * state.hold_amount);

    let center = pos2(capsule.left() + state.center_x(elapsed), capsule.center().y);
    let mut bubble = Rect::from_center_size(center, vec2(width, height));
    // Keep the rounded droplet inside the glass even when the spring overshoots.
    let edge_inset = ((HEIGHT - height) * 0.5).max(1.5);
    bubble.min.x = bubble.min.x.max(capsule.left() + edge_inset);
    bubble.max.x = bubble.max.x.min(capsule.right() - edge_inset);

    painter.rect_filled(
        bubble,
        CornerRadius::same((bubble.height() * 0.5).floor() as u8),
        white(34),
    );
    lit_rim(painter, bubble, 1.0_f32, 115, 26);
    let glint = bubble.center_top() + vec2(0.0, 2.0);
    let span = (bubble.width() - bubble.height()).max(0.0) * 0.24;
    round_line(painter, glint, vec2(-span, 0.0), vec2(span, 0.0), 0.75, white(42));
}

fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
}

fn glass_base(painter: &Painter, rect: Rect) {
    // Morphe Reddit Clear + Frosted look: translucent dark glass without drop shadow
    // so scrolled content remains softly visible behind the floating pill.
    painter.rect_filled(
        rect,
        CornerRadius::same(27),
        Color32::from_rgba_unmultiplied(0x1C, 0x1C, 0x1E, 155),
    );
    // Taper each row to the circular boundary rather than letting a rectangular gradient
    // spill into the corners. The inset leaves antialiasing of the silhouette to egui.
    let inner = rect.shrink(0.8);
    let radius = inner.height() * 0.5;
    let mut mesh = Mesh::default();
    const ROWS: u32 = 24;
    for row in 0..=ROWS {
        let t = row as f32 / ROWS as f32;
        let y = inner.top() + t * radius;
        let dx = radius * (t * (2.0 - t)).sqrt();
        let color = white((22.0 * (1.0 - t).powi(2)).round() as u8);
        mesh.colored_vertex(pos2(inner.left() + radius - dx, y), color);
        mesh.colored_vertex(pos2(inner.right() - radius + dx, y), color);
        if row > 0 {
            let i = 2 * row;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i, i - 1, i + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn glass_rim(painter: &Painter, rect: Rect) {
    // Morphe Reddit GlassStrength.CLEAR + Frosted: single 1px top-lit inner light edge
    // (0x40FFFFFF -> 0x0DFFFFFF) with no dark outer outline.
    lit_rim(painter, rect.shrink(0.5), 1.0_f32, 64, 13);
}

// Build a capsule-shaped strip with a top-lit alpha gradient. This also works when the
// straight segment has zero length (the detached Pair button).
fn lit_rim(painter: &Painter, rect: Rect, width: f32, top: u8, bottom: u8) {
    const STEPS: u32 = 28;
    let radius = rect.height() * 0.5;
    let centers = [
        pos2(rect.right() - radius, rect.center().y),
        pos2(rect.left() + radius, rect.center().y),
    ];
    let mut mesh = Mesh::default();
    for (half, center) in centers.into_iter().enumerate() {
        for step in 0..=STEPS {
            let angle = PI * (half as f32 + step as f32 / STEPS as f32 - 0.5);
            let (sin, cos) = angle.sin_cos();
            let normal = vec2(cos, sin);
            let light = (0.5 - sin * 0.5).powi(2);
            let alpha = f32::from(bottom) + (f32::from(top) - f32::from(bottom)) * light;
            let color = white(alpha.round() as u8);
            mesh.colored_vertex(center + normal * radius, color);
            mesh.colored_vertex(center + normal * (radius - width), color);
        }
    }
    let vertices = 4 * (STEPS + 1);
    for outer in (0..vertices).step_by(2) {
        let next = (outer + 2) % vertices;
        mesh.add_triangle(outer, next, outer + 1);
        mesh.add_triangle(outer + 1, next, next + 1);
    }
    painter.add(Shape::mesh(mesh));
}

fn round_line(
    painter: &Painter,
    center: Pos2,
    from: egui::Vec2,
    to: egui::Vec2,
    width: f32,
    color: Color32,
) {
    let a = center + from;
    let b = center + to;
    painter.line_segment([a, b], Stroke::new(width, color));
    painter.circle_filled(a, width * 0.5, color);
    painter.circle_filled(b, width * 0.5, color);
}

fn icon(painter: &Painter, tab: NavTab, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    match tab {
        NavTab::Overview => {
            for (x, half_height) in [(-4.5, 2.5), (0.0, 5.5), (4.5, 3.5)] {
                round_line(
                    painter,
                    center,
                    vec2(x, -half_height),
                    vec2(x, half_height),
                    1.6,
                    color,
                );
            }
        }
        NavTab::Routing => {
            for (y, node_x) in [(-3.5, -2.5), (3.5, 2.5)] {
                round_line(painter, center, vec2(-7.0, y), vec2(node_x - 2.0, y), 1.4, color);
                round_line(painter, center, vec2(node_x + 2.0, y), vec2(7.0, y), 1.4, color);
                painter.circle_stroke(center + vec2(node_x, y), 1.85, stroke);
            }
        }
        NavTab::Settings => {
            painter.circle_stroke(center, 3.35, stroke);
            painter.circle_filled(center, 0.9, color);
            for tooth in 0..8 {
                let angle = tooth as f32 * PI / 4.0;
                let (sin, cos) = angle.sin_cos();
                painter.circle_filled(center + vec2(cos, sin) * 6.35, 1.05, color);
            }
        }
    }
}
