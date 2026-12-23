//! Native `egui` design system, bilingual copy (`ZhCn` / `En`), Lucide SVG icons,
//! custom widgets, and testable UI state/views.

pub mod i18n;
pub mod icons;
pub mod state;
pub mod theme;
pub mod views;
pub mod widgets;

pub use i18n::{Language, UiText, text_for};
pub use icons::{Icon, brand_mark_image};
pub use state::{ActionBanner, BannerKind, LoopforgeUiState, ModelRowState, SourceMode, UiCommand};
pub use theme::{DesignTokens, ThemeMode, apply_theme, load_system_cjk_fonts};
pub use views::{model_manager_viewport_id, render_root};
