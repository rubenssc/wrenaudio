use egui::{
    Button, Color32, Context, CornerRadius, Frame, InnerResponse, Margin, RichText, Stroke, Ui,
    Visuals, vec2,
};

pub const CANVAS: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0C);
pub const SURFACE: Color32 = Color32::from_rgb(0x16, 0x16, 0x19);
pub const SURFACE_ELEVATED: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x20);
pub const SUBTLE: Color32 = Color32::from_rgb(0x22, 0x22, 0x26);
pub const BORDER: Color32 = translucent(0xFF, 0xFF, 0xFF, 0x17);
pub const BORDER_STRONG: Color32 = translucent(0xFF, 0xFF, 0xFF, 0x28);
pub const ACCENT: Color32 = Color32::from_rgb(0x0A, 0x84, 0xFF);
pub const ACCENT_BG: Color32 = translucent(0x0A, 0x84, 0xFF, 0x26);
pub const GREEN: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const GREEN_BG: Color32 = translucent(0x30, 0xD1, 0x58, 0x22);
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub const AMBER_BG: Color32 = translucent(0xFF, 0x9F, 0x0A, 0x24);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub const RED_BG: Color32 = translucent(0xFF, 0x45, 0x3A, 0x22);
pub const PRIMARY: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
pub const SECONDARY: Color32 = Color32::from_rgb(0x8E, 0x8E, 0x93);
pub const TERTIARY: Color32 = Color32::from_rgb(0x63, 0x63, 0x66);

// Transitional aliases for existing console widgets.
#[allow(dead_code)]
pub const CYAN: Color32 = ACCENT;
#[allow(dead_code)]
pub const CYAN_BG: Color32 = ACCENT_BG;

// Const equivalent of Color32::from_rgba_unmultiplied.
const fn translucent(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    const fn premultiply(channel: u8, alpha: u8) -> u8 {
        ((channel as u16 * alpha as u16 + 127) / 255) as u8
    }
    Color32::from_rgba_premultiplied(
        premultiply(r, a),
        premultiply(g, a),
        premultiply(b, a),
        a,
    )
}

pub fn install(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(10.0, 10.0);
    style.spacing.button_padding = vec2(12.0, 6.0);

    let mut visuals = Visuals::dark();
    visuals.panel_fill = CANVAS;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = CANVAS;
    visuals.faint_bg_color = SURFACE_ELEVATED;
    visuals.code_bg_color = SUBTLE;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);

    let rim = Stroke::new(1.0_f32, BORDER);
    let radius = CornerRadius::same(10);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = SURFACE;
    widgets.noninteractive.weak_bg_fill = SURFACE;
    widgets.noninteractive.bg_stroke = rim;
    widgets.noninteractive.fg_stroke.color = PRIMARY;
    widgets.noninteractive.corner_radius = radius;
    widgets.inactive.bg_fill = SUBTLE;
    widgets.inactive.weak_bg_fill = SUBTLE;
    widgets.inactive.bg_stroke = rim;
    widgets.inactive.fg_stroke.color = PRIMARY;
    widgets.inactive.corner_radius = radius;
    widgets.hovered = widgets.inactive;
    widgets.hovered.bg_fill = Color32::from_rgb(0x29, 0x29, 0x2D);
    widgets.hovered.weak_bg_fill = widgets.hovered.bg_fill;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    widgets.hovered.expansion = 1.0;
    widgets.active = widgets.hovered;
    widgets.active.bg_fill = SURFACE_ELEVATED;
    widgets.active.weak_bg_fill = SURFACE_ELEVATED;
    widgets.active.expansion = 0.0;
    widgets.open = widgets.active;

    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_highlight(ui, BORDER, content)
}

pub fn card_highlight<R>(
    ui: &mut Ui,
    border_color: Color32,
    content: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    Frame::new()
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(14))
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, border_color))
        .show(ui, content)
}

pub fn pill(ui: &mut Ui, label: impl Into<String>, fg: Color32, bg: Color32) {
    Frame::new()
        .corner_radius(CornerRadius::same(100))
        .inner_margin(Margin::symmetric(9, 3))
        .fill(bg)
        .show(ui, |ui| ui.label(RichText::new(label).size(11.5).color(fg)));
}

pub fn primary(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(ACCENT)
        .corner_radius(CornerRadius::same(100))
        .stroke(Stroke::NONE)
}

#[allow(dead_code)]
pub fn secondary_button(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(PRIMARY))
        .fill(SUBTLE)
        .corner_radius(CornerRadius::same(100))
        .stroke(Stroke::new(1.0_f32, BORDER))
}

pub fn danger(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(RED).strong())
        .fill(RED_BG)
        .corner_radius(CornerRadius::same(100))
        .stroke(Stroke::new(1.0_f32, RED))
}

pub fn secondary(label: impl Into<String>) -> RichText {
    RichText::new(label).color(SECONDARY)
}

#[allow(dead_code)]
pub fn section_label(label: impl AsRef<str>) -> RichText {
    RichText::new(label.as_ref().to_uppercase())
        .size(11.0)
        .color(TERTIARY)
}
