//! Native `egui` design system, Lucide SVG icons, custom widgets, and testable UI state/views.

pub mod icons;
pub mod state;
pub mod theme;
pub mod views;
pub mod widgets;

pub use icons::Icon;
pub use state::{ActionBanner, BannerKind, LoopforgeUiState, ModelRowState, SourceMode, UiCommand};
pub use theme::{DesignTokens, ThemeMode, apply_theme};
pub use views::render_root;
