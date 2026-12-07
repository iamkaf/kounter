//! Design tokens from BRIEF.md §7, and the gpui-component theme built from them.

use gpui::{App, Hsla, Pixels, Rgba, px, rgb};
use gpui_component::{Theme, ThemeMode, ThemeTokens};

pub const BG: u32 = 0x0E0F12;
pub const SURFACE: u32 = 0x15171B;
pub const SURFACE_2: u32 = 0x1B1E23;
pub const LINE: u32 = 0x262A31;
pub const LINE_SOFT: u32 = 0x1F2228;
pub const INSET_LINE: u32 = 0x22262C;
pub const TRACK: u32 = 0x23272E;
pub const GRID: u32 = 0x22262C;
pub const TEXT: u32 = 0xE9EBEE;
pub const TEXT_2: u32 = 0xC9CDD3;
pub const MUTED: u32 = 0xA2A8B3;
pub const KBD_LINE: u32 = 0x2C3038;
pub const ACCENT_CPU: u32 = 0x5CC8FF;
pub const LINK: u32 = 0x9BDCFF;
pub const ACCENT_GPU: u32 = 0xFFA94D;
pub const OK: u32 = 0x6EE7A8;
pub const DANGER_BG: u32 = 0x3A1E22;
pub const DANGER_LINE: u32 = 0x5A2A30;
pub const DANGER_TEXT: u32 = 0xFFC2C8;
/// The selected row in a table.
pub const SELECTED: u32 = 0x1A2530;
/// A chosen chip's border.
pub const CHIP_ON_LINE: u32 = 0x3A4A58;

pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

pub const CARD_RADIUS: Pixels = px(12.);
pub const CONTROL_RADIUS: Pixels = px(8.);
pub const GAP: Pixels = px(16.);
pub const PAGE_PADDING: Pixels = px(20.);

pub fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// `hex` with an alpha between 0 and 1.
pub fn alpha(hex: u32, a: f32) -> Hsla {
    Rgba { a, ..rgb(hex) }.into()
}

const FONTS: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf"),
];

/// Load the bundled fonts and set gpui-component's theme to the design tokens. Call after
/// `gpui_component::init`.
pub fn init(cx: &mut App) {
    if let Err(e) = cx
        .text_system()
        .add_fonts(FONTS.iter().map(|f| (*f).into()).collect())
    {
        eprintln!("kounter: loading the bundled fonts failed: {e}");
    }
    // Kounter has one look: dark, whatever the system scheme.
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = SANS.into();
    theme.font_size = px(14.);
    theme.mono_font_family = MONO.into();
    theme.radius = CONTROL_RADIUS;
    theme.radius_lg = CARD_RADIUS;
    let c = &mut theme.colors;
    c.background = hsla(BG);
    c.foreground = hsla(TEXT);
    c.border = hsla(LINE);
    c.input = hsla(LINE);
    c.ring = hsla(ACCENT_CPU);
    c.caret = hsla(ACCENT_CPU);
    c.selection = alpha(ACCENT_CPU, 0.3);
    c.muted = hsla(SURFACE_2);
    c.muted_foreground = hsla(MUTED);
    c.title_bar = hsla(BG);
    c.title_bar_border = hsla(LINE_SOFT);
    c.window_border = hsla(LINE);
    c.popover = hsla(SURFACE);
    c.popover_foreground = hsla(TEXT);
    c.secondary = hsla(SURFACE_2);
    c.secondary_hover = hsla(TRACK);
    c.secondary_foreground = hsla(TEXT);
    c.link = hsla(LINK);
    c.table = hsla(BG);
    c.table_head = hsla(BG);
    c.table_head_foreground = hsla(MUTED);
    c.table_row_border = hsla(LINE_SOFT);
    c.table_hover = hsla(SURFACE);
    c.table_active = hsla(SELECTED);
    c.table_active_border = hsla(SELECTED);
    c.table_even = hsla(BG);
    c.scrollbar = gpui::transparent_black();
    c.scrollbar_thumb = hsla(KBD_LINE);
    c.scrollbar_thumb_hover = hsla(MUTED);
    // Components read these tokens, not `colors`; bring them in line.
    theme.tokens = ThemeTokens::from(&theme.colors);
}
