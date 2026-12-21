use egui::{Color32, Context, CornerRadius, Margin, Stroke, Style, TextStyle, Theme, Visuals};
use serde::{Deserialize, Serialize};

/// Supported UI color themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Loopforge design tokens inspired by `ui-vault`'s `kiro-dark` hierarchy
/// and `shadcn-tokens` derived border radius scale (`radius_base = 8.0`).
#[derive(Debug, Clone, Copy)]
pub struct DesignTokens {
    pub bg_canvas: Color32,
    pub bg_panel: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_strong: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_subtle: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub radius_sm: u8,
    pub radius_md: u8,
    pub radius_lg: u8,
    pub radius_xl: u8,
    pub space_xs: f32,
    pub space_sm: f32,
    pub space_md: f32,
    pub space_lg: f32,
    pub space_xl: f32,
}

impl DesignTokens {
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg_canvas: Color32::from_rgb(0x19, 0x16, 0x1D),
                bg_panel: Color32::from_rgb(0x21, 0x1D, 0x25),
                bg_elevated: Color32::from_rgb(0x28, 0x24, 0x2E),
                bg_hover: Color32::from_rgb(0x31, 0x2C, 0x38),
                border: Color32::from_rgb(0x35, 0x2F, 0x3D),
                border_strong: Color32::from_rgb(0x4A, 0x46, 0x4F),
                text_primary: Color32::from_rgb(0xDC, 0xDA, 0xDF),
                text_strong: Color32::from_rgb(0xF2, 0xF1, 0xF4),
                text_muted: Color32::from_rgb(0x93, 0x8F, 0x9B),
                accent: Color32::from_rgb(0x8E, 0x48, 0xFF),
                accent_hover: Color32::from_rgb(0x9F, 0x63, 0xFF),
                accent_subtle: Color32::from_rgba_premultiplied(0x24, 0x13, 0x40, 0x42),
                ok: Color32::from_rgb(0x22, 0xC5, 0x5E),
                warn: Color32::from_rgb(0xE0, 0xB9, 0x4D),
                danger: Color32::from_rgb(0xF9, 0x43, 0x59),
                radius_sm: 5,
                radius_md: 6,
                radius_lg: 8,
                radius_xl: 12,
                space_xs: 4.0,
                space_sm: 8.0,
                space_md: 12.0,
                space_lg: 16.0,
                space_xl: 24.0,
            },
            ThemeMode::Light => Self {
                bg_canvas: Color32::from_rgb(0xF6, 0xF7, 0xFA),
                bg_panel: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_elevated: Color32::from_rgb(0xEE, 0xF0, 0xF5),
                bg_hover: Color32::from_rgb(0xE5, 0xE8, 0xF0),
                border: Color32::from_rgb(0xCB, 0xD5, 0xE1),
                border_strong: Color32::from_rgb(0x94, 0xA3, 0xB8),
                text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A),
                text_strong: Color32::from_rgb(0x02, 0x06, 0x17),
                text_muted: Color32::from_rgb(0x47, 0x55, 0x69),
                accent: Color32::from_rgb(0x7C, 0x3A, 0xED),
                accent_hover: Color32::from_rgb(0x6D, 0x28, 0xD9),
                accent_subtle: Color32::from_rgba_premultiplied(0x18, 0x0B, 0x2E, 0x1F),
                ok: Color32::from_rgb(0x15, 0x80, 0x3D),
                warn: Color32::from_rgb(0xB4, 0x53, 0x09),
                danger: Color32::from_rgb(0xDC, 0x26, 0x26),
                radius_sm: 5,
                radius_md: 6,
                radius_lg: 8,
                radius_xl: 12,
                space_xs: 4.0,
                space_sm: 8.0,
                space_md: 12.0,
                space_lg: 16.0,
                space_xl: 24.0,
            },
        }
    }
}

/// Apply Loopforge visual tokens to the `egui::Context`.
/// Call only when the active `ThemeMode` changes to avoid per-frame style reallocation.
pub fn apply_theme(ctx: &Context, mode: ThemeMode) {
    let t = DesignTokens::for_mode(mode);
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };

    visuals.panel_fill = t.bg_canvas;
    visuals.window_fill = t.bg_panel;
    visuals.extreme_bg_color = t.bg_canvas;
    visuals.faint_bg_color = t.bg_elevated;
    visuals.override_text_color = Some(t.text_primary);
    visuals.hyperlink_color = t.accent;
    visuals.warn_fg_color = t.warn;
    visuals.error_fg_color = t.danger;
    visuals.selection.bg_fill = t.accent;
    visuals.selection.stroke = Stroke::new(1.0, t.text_strong);

    let r_md = CornerRadius::same(t.radius_md);
    let r_lg = CornerRadius::same(t.radius_lg);

    visuals.widgets.noninteractive.bg_fill = t.bg_panel;
    visuals.widgets.noninteractive.weak_bg_fill = t.bg_panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.noninteractive.corner_radius = r_md;

    visuals.widgets.inactive.bg_fill = t.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = t.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_primary);
    visuals.widgets.inactive.corner_radius = r_md;

    visuals.widgets.hovered.bg_fill = t.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = t.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text_strong);
    visuals.widgets.hovered.corner_radius = r_md;

    visuals.widgets.active.bg_fill = t.accent_subtle;
    visuals.widgets.active.weak_bg_fill = t.accent_subtle;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, t.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, t.text_strong);
    visuals.widgets.active.corner_radius = r_md;

    visuals.window_corner_radius = CornerRadius::same(t.radius_xl);
    visuals.window_stroke = Stroke::new(1.0, t.border_strong);
    visuals.menu_corner_radius = r_lg;

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(t.space_sm, t.space_sm);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = Margin::same(t.space_lg as i8);
    style.spacing.interact_size = egui::vec2(40.0, 30.0);

    style
        .text_styles
        .insert(TextStyle::Small, egui::FontId::proportional(11.0));
    style
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Heading, egui::FontId::proportional(16.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, egui::FontId::monospace(12.0));

    let egui_theme = match mode {
        ThemeMode::Dark => Theme::Dark,
        ThemeMode::Light => Theme::Light,
    };
    ctx.set_theme(egui_theme);
    ctx.set_style_of(egui_theme, style);
}

/// Register the first available system CJK font as a fallback for proportional and monospace text.
/// Safe no-op on minimal headless environments without system CJK fonts.
pub fn load_system_cjk_fonts(ctx: &Context) {
    let candidates: &[&str] = &[
        // Windows
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\YuGothM.ttc",
        // Linux
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];

    let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "loopforge_cjk".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push("loopforge_cjk".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push("loopforge_cjk".to_owned());
    ctx.set_fonts(fonts);
}
