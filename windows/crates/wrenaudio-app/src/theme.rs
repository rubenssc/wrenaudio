use egui::{
    vec2, Button, Color32, Context, CornerRadius, Frame, InnerResponse, Margin, RichText, Stroke,
    Ui, Visuals,
};

pub const CANVAS: Color32 = Color32::from_rgb(0x15, 0x18, 0x1C);
pub const SURFACE: Color32 = Color32::from_rgb(0x1E, 0x23, 0x29);
pub const SURFACE_ELEVATED: Color32 = Color32::from_rgb(0x27, 0x2D, 0x35);
pub const SUBTLE: Color32 = Color32::from_rgb(0x2A, 0x31, 0x3A);
pub const BORDER: Color32 = Color32::from_rgb(0x36, 0x40, 0x4B);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x54, 0x64, 0x75);
pub const ACCENT: Color32 = Color32::from_rgb(0x89, 0xC4, 0xFF);
pub const ACCENT_BG: Color32 = Color32::from_rgb(0x23, 0x3B, 0x53);
pub const GREEN: Color32 = Color32::from_rgb(0x67, 0xDD, 0x9D);
pub const GREEN_BG: Color32 = Color32::from_rgb(0x20, 0x3A, 0x32);
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xC2, 0x71);
pub const AMBER_BG: Color32 = Color32::from_rgb(0x42, 0x34, 0x24);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0xA2, 0x9E);
pub const RED_BG: Color32 = Color32::from_rgb(0x45, 0x2D, 0x31);
pub const PRIMARY: Color32 = Color32::from_rgb(0xF2, 0xF5, 0xF8);
pub const SECONDARY: Color32 = Color32::from_rgb(0xBB, 0xC5, 0xD0);

pub fn install(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(10.0, 10.0);
    style.spacing.button_padding = vec2(10.0, 5.0);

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
    let radius = CornerRadius::same(4);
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
    widgets.hovered.bg_fill = BORDER;
    widgets.hovered.weak_bg_fill = widgets.hovered.bg_fill;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    widgets.hovered.expansion = 0.0;
    widgets.active = widgets.hovered;
    widgets.active.bg_fill = SURFACE_ELEVATED;
    widgets.active.weak_bg_fill = SURFACE_ELEVATED;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.open = widgets.active;

    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    Frame::new()
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
}

pub fn tag(ui: &mut Ui, label: impl Into<String>, fg: Color32, bg: Color32) {
    Frame::new()
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 3))
        .fill(bg)
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.0).strong().color(fg))
        });
}

pub fn primary(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(CANVAS).strong())
        .fill(ACCENT)
        .corner_radius(CornerRadius::same(4))
        .stroke(Stroke::new(1.0_f32, ACCENT))
}

pub fn secondary_button(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(PRIMARY)).corner_radius(CornerRadius::same(4))
}

pub fn danger(label: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(label).color(RED).strong())
        .fill(RED_BG)
        .corner_radius(CornerRadius::same(4))
        .stroke(Stroke::new(1.0_f32, RED))
}

pub fn secondary(label: impl Into<String>) -> RichText {
    RichText::new(label).size(12.0).color(SECONDARY)
}

pub fn section_label(label: impl AsRef<str>) -> RichText {
    RichText::new(label.as_ref()).size(11.5).color(SECONDARY)
}
