//! Kounter's design tokens, and the gpui-component theme built from them.

use gpui::{App, Hsla, Pixels, Rgba, px, rgb};
use gpui_component::{Theme, ThemeMode, ThemeTokens};
use std::sync::atomic::{AtomicU32, Ordering};

static ACCENT: AtomicU32 = AtomicU32::new(ACCENT_CPU);

/// The accent in use: [`ACCENT_CPU`] or the system's.
pub fn accent() -> u32 {
    ACCENT.load(Ordering::Relaxed)
}

/// The color of links: a lighter accent.
pub fn link() -> u32 {
    match accent() {
        ACCENT_CPU => LINK,
        a => mix(a, 0xFFFFFF, 0.4),
    }
}

/// The second line of a pair drawn in one metric's color (write next to read, up next to
/// down): the same hue, darker, so the two tell apart in a chart and a legend.
pub fn second(color: u32) -> u32 {
    mix(color, BG, 0.34)
}

/// `a` moved `t` (0 to 1) of the way to `b`, per channel.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Use `hex` as the accent from now on, in Kounter's views and in gpui-component's.
/// Returns false if it already was.
pub fn set_accent(hex: u32, cx: &mut App) -> bool {
    if ACCENT.swap(hex, Ordering::Relaxed) == hex {
        return false;
    }
    if cx.has_global::<Theme>() {
        apply_accent(Theme::global_mut(cx));
    }
    true
}

fn apply_accent(theme: &mut Theme) {
    let c = &mut theme.colors;
    c.ring = hsla(accent());
    c.caret = hsla(accent());
    c.selection = alpha(accent(), 0.3);
    c.link = hsla(link());
    theme.tokens = ThemeTokens::from(&theme.colors);
}

pub const BG: u32 = 0x101216;
pub const SURFACE: u32 = 0x191C21;
pub const SURFACE_2: u32 = 0x252930;
pub const LINE: u32 = 0x31363E;
pub const LINE_SOFT: u32 = 0x262B32;
pub const INSET_LINE: u32 = 0x292F37;
pub const TRACK: u32 = 0x343942;
pub const GRID: u32 = 0x292F37;
pub const TEXT: u32 = 0xF3F5F8;
pub const TEXT_2: u32 = 0xD6DCE5;
pub const MUTED: u32 = 0xA4AEBC;
pub const KBD_LINE: u32 = 0x414B5A;
/// Kounter's own accent: the CPU series, heat grid and focus rings, unless the system accent
/// is followed. See [`accent`].
pub const ACCENT_CPU: u32 = 0x62C8FF;
/// Links, with Kounter's accent.
pub const LINK: u32 = 0x9BDCFF;
pub const ACCENT_GPU: u32 = 0xFFA94D;
/// Each metric's own color, so a graph says what it is before its label does.
pub const ACCENT_MEMORY: u32 = 0xB599FF;
pub const ACCENT_NETWORK: u32 = 0x4FE0B1;
pub const ACCENT_DISK: u32 = 0xF38EAE;
/// A reading near its limit (a hot sensor), and one at it.
pub const WARM: u32 = 0xFFC861;
pub const HOT: u32 = 0xFF7A7A;
pub const OK: u32 = 0x6EE7A8;

/// Kounter's one rule for warnings, the panel widgets' too (see the README): how full
/// something is (memory, a filesystem, 0 to 1) turns [`HOT`] from 90% and [`WARM`] from 80%.
pub fn share_alert(frac: f64) -> Option<u32> {
    if frac >= 0.9 {
        Some(HOT)
    } else if frac >= 0.8 {
        Some(WARM)
    } else {
        None
    }
}

/// A temperature turns [`HOT`] at the point its chip calls critical, or 85 °C when the chip
/// names none (`high` negative), and [`WARM`] from 10 °C below that.
pub fn temperature_alert(celsius: f64, high: f64) -> Option<u32> {
    let limit = if high > 0.0 { high } else { 85.0 };
    if celsius >= limit {
        Some(HOT)
    } else if celsius >= limit - 10.0 {
        Some(WARM)
    } else {
        None
    }
}
pub const DANGER_BG: u32 = 0x3A1E22;
pub const DANGER_LINE: u32 = 0x5A2A30;
pub const DANGER_TEXT: u32 = 0xFFC2C8;
/// The selected row in a table.
pub const SELECTED: u32 = 0x20374B;

pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

pub const CARD_RADIUS: Pixels = px(6.);
pub const CONTROL_RADIUS: Pixels = px(6.);
pub const GAP: Pixels = px(14.);
pub const PAGE_PADDING: Pixels = px(24.);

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
    c.muted = hsla(SURFACE_2);
    c.muted_foreground = hsla(MUTED);
    c.title_bar = hsla(SURFACE);
    c.danger = hsla(0xC33C46);
    c.danger_foreground = hsla(0xFFFFFF);
    c.danger_active = hsla(0x9C2836);
    c.title_bar_border = hsla(LINE_SOFT);
    c.window_border = hsla(LINE);
    c.popover = hsla(SURFACE);
    c.popover_foreground = hsla(TEXT);
    c.secondary = hsla(SURFACE_2);
    c.secondary_hover = hsla(TRACK);
    c.secondary_foreground = hsla(TEXT);
    c.table = hsla(BG);
    c.table_head = hsla(SURFACE);
    c.table_head_foreground = hsla(MUTED);
    c.table_row_border = gpui::transparent_black();
    c.table_hover = hsla(SURFACE);
    c.table_active = hsla(SELECTED);
    c.table_active_border = hsla(SELECTED);
    c.table_even = hsla(mix(BG, SURFACE, 0.38));
    c.scrollbar = gpui::transparent_black();
    c.scrollbar_thumb = hsla(KBD_LINE);
    c.scrollbar_thumb_hover = hsla(MUTED);
    // Components read the tokens, not `colors`; this brings them in line too.
    apply_accent(theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_rule_for_warnings() {
        assert_eq!(share_alert(0.79), None);
        assert_eq!(share_alert(0.8), Some(WARM));
        assert_eq!(share_alert(0.9), Some(HOT));
        assert_eq!(temperature_alert(74.0, -1.0), None);
        assert_eq!(temperature_alert(75.0, -1.0), Some(WARM));
        assert_eq!(temperature_alert(85.0, -1.0), Some(HOT));
        assert_eq!(temperature_alert(85.0, 100.0), None);
        assert_eq!(temperature_alert(90.0, 100.0), Some(WARM));
    }

    #[test]
    fn link_is_a_lighter_accent() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.5), 0x808080);
        assert_eq!(mix(0x3DAEE9, 0x3DAEE9, 0.4), 0x3DAEE9);
        // Kounter's own pair, near enough.
        assert_eq!(mix(ACCENT_CPU, 0xFFFFFF, 0.4), 0xA1DEFF);
    }
}
