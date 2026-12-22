use egui::{Color32, Image, ImageSource, Vec2};

use crate::theme::ThemeMode;

/// Embedded Lucide vector icons (`lucide-static` v1.78.0, ISC License).
/// All SVG strokes are `#FFFFFF` so multiplicative `Image::tint` colors them accurately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    Square,
    Settings,
    Sun,
    Moon,
    RefreshCw,
    OctagonAlert,
    Copy,
    Minus,
    X,
}

impl Icon {
    pub fn source(self) -> ImageSource<'static> {
        match self {
            Self::Play => egui::include_image!("../../../assets/icons/play.svg"),
            Self::Pause => egui::include_image!("../../../assets/icons/pause.svg"),
            Self::Square => egui::include_image!("../../../assets/icons/square.svg"),
            Self::Settings => egui::include_image!("../../../assets/icons/settings.svg"),
            Self::Sun => egui::include_image!("../../../assets/icons/sun.svg"),
            Self::Moon => egui::include_image!("../../../assets/icons/moon.svg"),
            Self::RefreshCw => egui::include_image!("../../../assets/icons/refresh-cw.svg"),
            Self::OctagonAlert => egui::include_image!("../../../assets/icons/octagon-alert.svg"),
            Self::Copy => egui::include_image!("../../../assets/icons/copy.svg"),
            Self::Minus => egui::include_image!("../../../assets/icons/minus.svg"),
            Self::X => egui::include_image!("../../../assets/icons/x.svg"),
        }
    }

    pub fn image(self, size: f32, tint: Color32) -> Image<'static> {
        Image::new(self.source())
            .fit_to_exact_size(Vec2::splat(size))
            .tint(tint)
    }
}

/// Embedded theme-matched Loopforge SVG brand mark (no tint applied).
pub fn brand_mark_image(theme: ThemeMode, size: f32) -> Image<'static> {
    let source = match theme {
        ThemeMode::Dark => egui::include_image!("../../../assets/brand/loopforge_dark.svg"),
        ThemeMode::Light => egui::include_image!("../../../assets/brand/loopforge_light.svg"),
    };
    Image::new(source).fit_to_exact_size(Vec2::splat(size))
}
