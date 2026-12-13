//! The app's own settings (`~/.config/kounter/app.conf`) and Plasma's accent color
//! (`~/.config/kdeglobals`). The update rate belongs to the collector, which keeps it.
//!
//! Besides the accent, app.conf remembers where the window was left: its size, page, and the
//! process list's view and sort. Those are kept by name, as the UI spells them.

use std::path::PathBuf;
use std::time::SystemTime;

/// Where the accent color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Kounter,
    /// Plasma's accent, followed as it changes.
    System,
}

impl Accent {
    fn key(self) -> &'static str {
        match self {
            Accent::Kounter => "kounter",
            Accent::System => "system",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub accent: Accent,
    /// The page last shown.
    pub page: Option<String>,
    /// The process list's view, and its sort column followed by `asc` or `desc`.
    pub view: Option<String>,
    pub sort: Option<String>,
    /// The window's last size in logical pixels, as it opens (frame shadow included).
    pub window: Option<(f32, f32)>,
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

fn settings_path() -> Option<PathBuf> {
    Some(config_dir()?.join("kounter").join("app.conf"))
}

impl Settings {
    /// The saved settings, or the defaults when there are none.
    pub fn load() -> Self {
        settings_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map_or_else(Self::default, |text| Self::parse(&text))
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in pairs(text) {
            let text = Some(value.to_owned()).filter(|v| !v.is_empty());
            match key {
                "accent" => {
                    s.accent = match value {
                        "system" => Accent::System,
                        _ => Accent::Kounter,
                    };
                }
                "page" => s.page = text,
                "view" => s.view = text,
                "sort" => s.sort = text,
                "window" => {
                    s.window = value.split_once('x').and_then(|(w, h)| {
                        let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
                        (w.is_finite() && h.is_finite() && w > 0. && h > 0.).then_some((w, h))
                    });
                }
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        let mut text = format!("accent = {}\n", self.accent.key());
        for (key, value) in [
            ("page", &self.page),
            ("view", &self.view),
            ("sort", &self.sort),
        ] {
            if let Some(value) = value {
                text += &format!("{key} = {value}\n");
            }
        }
        if let Some((w, h)) = self.window {
            text += &format!("window = {w:.0}x{h:.0}\n");
        }
        text
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = settings_path().ok_or_else(|| std::io::Error::other("no home directory"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("conf.tmp");
        std::fs::write(&tmp, self.text())?;
        std::fs::rename(tmp, path)
    }
}

/// `key = value` lines, skipping comments and anything else.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
}

fn kdeglobals_path() -> Option<PathBuf> {
    Some(config_dir()?.join("kdeglobals"))
}

/// When kdeglobals last changed, to notice a new accent without reading the file each time.
pub fn kdeglobals_changed() -> Option<SystemTime> {
    std::fs::metadata(kdeglobals_path()?).ok()?.modified().ok()
}

/// Plasma's accent as `0xRRGGBB`: the custom accent if one is set, otherwise the color
/// scheme's selection color.
pub fn system_accent() -> Option<u32> {
    parse_accent(&std::fs::read_to_string(kdeglobals_path()?).ok()?)
}

pub fn parse_accent(text: &str) -> Option<u32> {
    let mut section = "";
    let mut custom = None;
    let mut selection = None;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match (section, key.trim()) {
            ("General", "AccentColor") => custom = parse_rgb(value),
            ("Colors:Selection", "BackgroundNormal") => selection = parse_rgb(value),
            _ => {}
        }
    }
    custom.or(selection)
}

/// `r,g,b` (KDE's format) or `#rrggbb`.
fn parse_rgb(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return u32::from_str_radix(hex.get(hex.len().checked_sub(6)?..)?, 16).ok();
    }
    let mut parts = value.split(',').map(|p| p.trim().parse::<u8>());
    let (r, g, b) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_accent() {
        let scheme = "[Colors:Selection]\nBackgroundAlternate=30,87,116\nBackgroundNormal=61,174,233\n\n[General]\nColorScheme=BreezeDark\n";
        assert_eq!(parse_accent(scheme), Some(0x3DAEE9));
        let custom = format!("{scheme}AccentColor=233,100,30\n");
        assert_eq!(parse_accent(&custom), Some(0xE9641E));
        // A key of the same name in another section doesn't count.
        assert_eq!(
            parse_accent("[Colors:View]\nBackgroundNormal=1,2,3\n"),
            None
        );
        assert_eq!(
            parse_accent("[General]\nAccentColor=#ff8800\n"),
            Some(0xFF8800)
        );
        assert_eq!(parse_accent("[General]\nAccentColor=300,0,0\n"), None);
    }

    #[test]
    fn reads_settings() {
        assert_eq!(Settings::parse("").accent, Accent::Kounter);
        assert_eq!(
            Settings::parse("# hi\naccent = system\n").accent,
            Accent::System
        );
        assert_eq!(Settings::parse("accent=nonsense").accent, Accent::Kounter);
    }

    #[test]
    fn remembers_where_the_window_was_left() {
        let s = Settings {
            accent: Accent::System,
            page: Some("disks".into()),
            view: Some("flat".into()),
            sort: Some("memory desc".into()),
            window: Some((1080.4, 780.)),
        };
        let back = Settings::parse(&s.text());
        assert_eq!(back.window, Some((1080., 780.)));
        assert_eq!(
            Settings {
                window: s.window,
                ..back
            },
            s
        );
        assert_eq!(Settings::parse("window = 0x700").window, None);
        assert_eq!(Settings::parse("window = wide").window, None);
        assert_eq!(Settings::parse("page =").page, None);
    }
}
