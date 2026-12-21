use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2,
};

use crate::icons::Icon;
use crate::state::{ActionBanner, BannerKind};
use crate::theme::DesignTokens;

/// Flat card container with 1 px hairline border (no heavy drop shadows).
pub fn card_frame(t: &DesignTokens) -> Frame {
    Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.radius_lg))
        .inner_margin(Margin::same(t.space_lg as i8))
}

/// Primary solid accent button (use at most once per logical view region).
pub fn primary_button(ui: &mut Ui, t: &DesignTokens, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong())
        .fill(if enabled { t.accent } else { t.bg_elevated })
        .stroke(Stroke::new(1.0, if enabled { t.accent } else { t.border }))
        .corner_radius(CornerRadius::same(t.radius_md));
    ui.add_enabled(enabled, btn)
}

/// Secondary bordered elevated button.
pub fn secondary_button(
    ui: &mut Ui,
    t: &DesignTokens,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).color(t.text_primary))
        .fill(t.bg_elevated)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.radius_md));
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

/// Custom painted waveform envelope viewport with live peak readout and empty guidance.
pub fn waveform_view(
    ui: &mut Ui,
    t: &DesignTokens,
    peaks: &[(f32, f32)],
    live_peak: f32,
    is_capturing: bool,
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
        let msg = if is_capturing {
            "Capturing live audio..."
        } else {
            "Import an audio file or start capture to preview waveform"
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(12.0),
            t.text_muted,
        );
    } else {
        let inner = rect.shrink2(Vec2::new(10.0, 10.0));
        let bar_w = inner.width() / peaks.len().max(1) as f32;
        let half_h = inner.height() * 0.48;
        for (i, &(min_v, max_v)) in peaks.iter().enumerate() {
            let x = inner.left() + (i as f32 + 0.5) * bar_w;
            let y1 = mid_y - max_v.clamp(0.0, 1.0) * half_h;
            let y2 = mid_y - min_v.clamp(-1.0, 0.0) * half_h;
            painter.line_segment(
                [pos2(x, y1), pos2(x, y2.max(y1 + 1.5))],
                Stroke::new((bar_w * 0.72).clamp(1.0, 3.0), t.accent),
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
        .corner_radius(CornerRadius::same(t.radius_md))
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
                    if ui
                        .add(egui::Button::image(Icon::X.image(14.0, t.text_muted)).frame(false))
                        .clicked()
                    {
                        dismissed = true;
                    }
                });
            });
        });
    dismissed
}
