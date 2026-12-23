use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2,
};

use crate::icons::Icon;
use crate::state::{ActionBanner, BannerKind};
use crate::theme::DesignTokens;

/// Resolved visual palette for a button state (exposed for headless contrast checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonStyle {
    pub fill: Color32,
    pub stroke: Color32,
    pub fg: Color32,
}

/// Shared muted style for disabled buttons across primary, secondary, and icon variants.
pub fn disabled_button_style(t: &DesignTokens) -> ButtonStyle {
    ButtonStyle {
        fill: t.bg_canvas,
        stroke: t.border.gamma_multiply(0.75),
        fg: t.text_muted,
    }
}

/// Visual style for framed icon buttons in elevated toolbars and banners.
pub fn icon_button_style(t: &DesignTokens, enabled: bool) -> ButtonStyle {
    if enabled {
        ButtonStyle {
            fill: t.bg_elevated,
            stroke: t.border,
            fg: t.text_strong,
        }
    } else {
        disabled_button_style(t)
    }
}

/// Framed icon button with consistent surface contrast and hover/active states in both themes.
pub fn icon_button(
    ui: &mut Ui,
    t: &DesignTokens,
    icon: Icon,
    icon_size: f32,
    enabled: bool,
) -> egui::Response {
    let style = icon_button_style(t, enabled);
    let side = (icon_size + 14.0).max(28.0);
    let mut btn = egui::Button::image(icon.image(icon_size, style.fg))
        .min_size(Vec2::splat(side))
        .corner_radius(CornerRadius::same(t.radius_sm));
    if !enabled {
        btn = btn.fill(style.fill).stroke(Stroke::new(1.0, style.stroke));
    }
    ui.add_enabled(enabled, btn)
}

/// Flat card container with 1 px hairline border (no heavy drop shadows).
pub fn card_frame(t: &DesignTokens) -> Frame {
    Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.radius_lg))
        .inner_margin(Margin::same(t.space_md as i8))
}

/// Emphasized card container highlighting the primary workflow section with a single accent border.
pub fn emphasized_card_frame(t: &DesignTokens) -> Frame {
    Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(t.radius_lg))
        .inner_margin(Margin::same(t.space_md as i8))
}

/// Visual style for solid accent primary buttons.
pub fn primary_button_style(t: &DesignTokens, enabled: bool) -> ButtonStyle {
    if enabled {
        ButtonStyle {
            fill: t.accent,
            stroke: t.accent,
            fg: Color32::WHITE,
        }
    } else {
        disabled_button_style(t)
    }
}

/// Visual style for bordered secondary buttons.
pub fn secondary_button_style(t: &DesignTokens, enabled: bool) -> ButtonStyle {
    if enabled {
        ButtonStyle {
            fill: t.bg_elevated,
            stroke: t.border,
            fg: t.text_primary,
        }
    } else {
        disabled_button_style(t)
    }
}

/// Bordered container frame for inline numeric controls such as BPM `DragValue`.
pub fn numeric_input_frame(t: &DesignTokens) -> Frame {
    Frame::new()
        .fill(t.bg_elevated)
        .stroke(Stroke::new(1.0, t.border_strong))
        .corner_radius(CornerRadius::same(t.radius_sm))
        .inner_margin(Margin::symmetric(8, 3))
}

/// Primary solid accent button (use at most once per logical view region).
pub fn primary_button(ui: &mut Ui, t: &DesignTokens, label: &str, enabled: bool) -> egui::Response {
    let style = primary_button_style(t, enabled);
    if enabled {
        ui.scope(|ui| {
            let v = ui.visuals_mut();
            v.widgets.inactive.bg_fill = t.accent;
            v.widgets.inactive.weak_bg_fill = t.accent;
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.accent);
            v.widgets.inactive.fg_stroke = Stroke::new(1.0, style.fg);
            v.widgets.hovered.bg_fill = t.accent_hover;
            v.widgets.hovered.weak_bg_fill = t.accent_hover;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.accent_hover);
            v.widgets.hovered.fg_stroke = Stroke::new(1.0, style.fg);
            v.widgets.active.bg_fill = t.accent;
            v.widgets.active.weak_bg_fill = t.accent;
            v.widgets.active.bg_stroke = Stroke::new(1.0, t.text_strong);
            v.widgets.active.fg_stroke = Stroke::new(1.0, style.fg);
            ui.add(
                egui::Button::new(egui::RichText::new(label).color(style.fg).strong())
                    .corner_radius(CornerRadius::same(t.radius_sm)),
            )
        })
        .inner
    } else {
        let btn = egui::Button::new(egui::RichText::new(label).color(style.fg).strong())
            .fill(style.fill)
            .stroke(Stroke::new(1.0, style.stroke))
            .corner_radius(CornerRadius::same(t.radius_sm));
        ui.add_enabled(false, btn)
    }
}

/// Secondary bordered elevated button.
pub fn secondary_button(
    ui: &mut Ui,
    t: &DesignTokens,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let style = secondary_button_style(t, enabled);
    let mut btn = egui::Button::new(egui::RichText::new(label).color(style.fg))
        .corner_radius(CornerRadius::same(t.radius_sm));
    if !enabled {
        btn = btn.fill(style.fill).stroke(Stroke::new(1.0, style.stroke));
    }
    ui.add_enabled(enabled, btn)
}

/// Small tinted pill badge used for status and license tags.
pub fn status_pill(ui: &mut Ui, t: &DesignTokens, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(t.radius_sm))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(fg).strong());
        });
}

/// Compute gentle visual auto-zoom gain for quiet waveforms so `-24 dB` captures stay readable
/// while leaving silence and normal-level tracks unscaled.
pub fn waveform_visual_gain(max_abs: f32) -> f32 {
    if max_abs > 0.002 && max_abs < 0.5 {
        (0.85 / max_abs).clamp(1.0, 8.0)
    } else {
        1.0
    }
}

/// Sleek progress bar with high-contrast label rendered above the track so text never clips
/// or turns illegible against the accent fill at low percentages.
pub fn labeled_progress_bar(ui: &mut Ui, t: &DesignTokens, fraction: f32, label: &str) {
    ui.label(egui::RichText::new(label).size(11.5).color(t.text_primary));
    ui.add_space(2.0);
    ui.add(egui::ProgressBar::new(fraction.clamp(0.0, 1.0)).desired_height(6.0));
}

/// Custom painted waveform envelope viewport with live peak readout, auto visual zoom, and empty guidance.
pub fn waveform_view(
    ui: &mut Ui,
    t: &DesignTokens,
    peaks: &[(f32, f32)],
    live_peak: f32,
    empty_hint: &str,
    zoom_prefix: &str,
) {
    let desired = Vec2::new(ui.available_width().max(120.0), 112.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect(
        rect,
        CornerRadius::same(t.radius_lg),
        t.bg_canvas,
        Stroke::new(1.0, t.border),
        egui::StrokeKind::Inside,
    );

    let mid_y = rect.center().y;
    painter.line_segment(
        [
            pos2(rect.left() + 8.0, mid_y),
            pos2(rect.right() - 8.0, mid_y),
        ],
        Stroke::new(1.0, t.border),
    );

    if peaks.is_empty() {
        let dash_rect = rect.shrink(6.0);
        paint_dashed_rect(
            &painter,
            dash_rect,
            Stroke::new(1.0, t.border_strong.gamma_multiply(0.65)),
            6.0,
            4.0,
        );
        // Subtle decorative waveform silhouette so empty space reads immediately as an audio view.
        let bars: [f32; 24] = [
            0.14, 0.24, 0.42, 0.28, 0.56, 0.72, 0.46, 0.30, 0.62, 0.84, 0.58, 0.36, 0.52, 0.78,
            0.66, 0.38, 0.28, 0.50, 0.64, 0.40, 0.26, 0.32, 0.18, 0.12,
        ];
        let inner = rect.shrink2(Vec2::new(28.0, 18.0));
        let bar_step = inner.width() / bars.len() as f32;
        let max_half = inner.height() * 0.42;
        let sil_stroke = Stroke::new(
            (bar_step * 0.36).clamp(1.5, 4.0),
            t.text_muted.gamma_multiply(0.18),
        );
        for (i, amp) in bars.iter().enumerate() {
            let x = inner.left() + (i as f32 + 0.5) * bar_step;
            let dy = amp * max_half;
            painter.line_segment([pos2(x, mid_y - dy), pos2(x, mid_y + dy)], sil_stroke);
        }
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            empty_hint,
            FontId::proportional(12.0),
            t.text_muted,
        );
    } else {
        let max_abs = peaks
            .iter()
            .fold(0.0_f32, |acc, &(lo, hi)| acc.max(lo.abs()).max(hi.abs()));
        let gain = waveform_visual_gain(max_abs);
        let inner = rect.shrink2(Vec2::new(10.0, 10.0));
        let bar_w = inner.width() / peaks.len().max(1) as f32;
        let half_h = inner.height() * 0.48;
        for (i, &(min_v, max_v)) in peaks.iter().enumerate() {
            let x = inner.left() + (i as f32 + 0.5) * bar_w;
            let y1 = mid_y - (max_v * gain).clamp(0.0, 1.0) * half_h;
            let y2 = mid_y - (min_v * gain).clamp(-1.0, 0.0) * half_h;
            painter.line_segment(
                [pos2(x, y1), pos2(x, y2.max(y1 + 1.5))],
                Stroke::new((bar_w * 0.72).clamp(1.0, 3.0), t.accent),
            );
        }
        if gain > 1.15 {
            painter.text(
                pos2(rect.right() - 10.0, rect.top() + 8.0),
                Align2::RIGHT_TOP,
                format!("{zoom_prefix} ×{gain:.1}"),
                FontId::proportional(10.5),
                t.text_muted,
            );
        }
    }

    // Live peak meter bar along bottom edge.
    let meter_bg = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.bottom() - 8.0),
        pos2(rect.right() - 10.0, rect.bottom() - 4.0),
    );
    painter.rect_filled(meter_bg, CornerRadius::same(2), t.bg_elevated);
    let fill_w = meter_bg.width() * live_peak.clamp(0.0, 1.0);
    if fill_w > 0.5 {
        let meter_color = if live_peak > 0.92 {
            t.danger
        } else if live_peak > 0.72 {
            t.warn
        } else {
            t.ok
        };
        let fill_rect =
            Rect::from_min_max(meter_bg.min, pos2(meter_bg.left() + fill_w, meter_bg.max.y));
        painter.rect_filled(fill_rect, CornerRadius::same(2), meter_color);
    }
}

/// Dismissible actionable feedback banner.
pub fn actionable_banner(ui: &mut Ui, t: &DesignTokens, banner: &ActionBanner) -> bool {
    let accent = match banner.kind {
        BannerKind::Info => t.accent,
        BannerKind::Success => t.ok,
        BannerKind::Warning => t.warn,
        BannerKind::Error => t.danger,
    };
    let mut dismissed = false;
    Frame::new()
        .fill(accent.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, accent.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(t.radius_sm))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Icon::OctagonAlert.image(16.0, accent));
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(&banner.title)
                            .color(t.text_strong)
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(&banner.detail)
                            .size(12.0)
                            .color(t.text_primary),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, t, Icon::X, 14.0, true).clicked() {
                        dismissed = true;
                    }
                });
            });
        });
    dismissed
}

fn paint_dashed_rect(painter: &egui::Painter, rect: Rect, stroke: Stroke, dash: f32, gap: f32) {
    let edges = [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ];
    for (start, end) in edges {
        let delta = end - start;
        let len = delta.length();
        if len <= 0.5 {
            continue;
        }
        let dir = delta / len;
        let mut d = 0.0_f32;
        while d < len {
            let seg_end = (d + dash).min(len);
            painter.line_segment([start + dir * d, start + dir * seg_end], stroke);
            d += dash + gap;
        }
    }
}
