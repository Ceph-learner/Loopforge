# Loopforge Design System

Native `egui` design tokens inspired by `ui-vault`'s `kiro-dark` surface hierarchy and `shadcn-tokens` derived radius scale, paired with Lucide SVG icons (`assets/icons/`).

## Spacing Grid (4 px base)
`4 / 8 / 12 / 16 / 24 / 32 px`

## Derived Border Radius Scale (`radius_base = 8.0`)
- `sm`: `5 px` (small badges, pills, micro-controls)
- `md`: `6 px` (buttons, inputs, dropdowns)
- `lg`: `8 px` (standard cards, waveform viewport)
- `xl`: `12 px` (modal dialogs, hero panels)

## Typography Scale
- `11 px`: micro-labels, telemetry axes, license badges
- `12 px`: compact table rows, metadata
- `13 px`: default body text, buttons, controls
- `14 px`: emphasized rows
- `16 px`: card titles
- `20 px`: secondary metrics (Camelot code, relative key)
- `28 px`: primary key/tonic readout

## Color Tokens

| Token | Dark Mode | Light Mode | Usage |
|---|---|---|---|
| `bg_canvas` | `#19161D` | `#F6F7FA` | Main window background |
| `bg_panel` | `#211D25` | `#FFFFFF` | Cards and panels (1 px border, no heavy shadows) |
| `bg_elevated` | `#28242E` | `#EEF0F5` | Inputs, secondary buttons, nested wells |
| `bg_hover` | `#312C38` | `#E5E8F0` | Interactive row hover |
| `border` | `#352F3D` | `#CBD5E1` | Hairlines and panel borders |
| `border_strong` | `#4A464F` | `#94A3B8` | Focused / active borders |
| `text_primary` | `#DCDADF` | `#0F172A` | Body text |
| `text_strong` | `#F2F1F4` | `#020617` | Headings and hero readouts |
| `text_muted` | `#938F9B` | `#475569` | Secondary labels |
| `accent` | `#8E48FF` | `#7C3AED` | Single primary action per view, active highlights |
| `accent_hover` | `#9F63FF` | `#6D28D9` | Hover state for primary CTA |
| `accent_subtle` | `rgba(142,72,255,0.16)` | `rgba(124,58,237,0.12)` | Selected pills and active chips |
| `ok` | `#22C55E` | `#15803D` | Verified checksum / ready state |
| `warn` | `#E0B94D` | `#B45309` | Non-commercial license tag / optional upgrade |
| `danger` | `#F94359` | `#DC2626` | Errors / stop active capture |

## Component Rules
- At most one solid accent primary button per view region; secondary actions use bordered elevated surfaces.
- Theme tokens are applied to `egui::Context` only on mode change to avoid per-frame style allocation.
- Errors always render via actionable banners showing what happened and how to resolve it.
