//! What the collector keeps on disk, as `key = value` lines:
//!
//! - its one setting, the sampling interval, in `$XDG_CONFIG_HOME/kounter/collector.conf`
//!   (`~/.config/…` by default) as `tick_ms = 1000`. The app changes it through `SetTick()`;
//!   `--tick` on the command line wins over it.
//! - what it has learned, the fastest network rates seen, in
//!   `$XDG_STATE_HOME/kounter/collector.state` (`~/.local/state/…` by default).

use std::io;
use std::path::PathBuf;
use std::str::FromStr;

fn path(var: &str, fallback: &str, file: &str) -> Option<PathBuf> {
    let base = std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))?;
    Some(base.join("kounter").join(file))
}

fn conf() -> Option<PathBuf> {
    path("XDG_CONFIG_HOME", ".config", "collector.conf")
}

fn state() -> Option<PathBuf> {
    path("XDG_STATE_HOME", ".local/state", "collector.state")
}

fn get<T: FromStr>(text: &str, name: &str) -> Option<T> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().parse().ok())?
    })
}

/// Write a new file and rename it over the old one, so a crash never leaves half a file.
fn write(path: Option<PathBuf>, text: &str) -> io::Result<()> {
    let path = path.ok_or_else(|| io::Error::other("no home directory"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

/// The saved interval, if there is one.
pub fn load_tick() -> Option<u32> {
    get(&std::fs::read_to_string(conf()?).ok()?, "tick_ms")
}

pub fn save_tick(ms: u32) -> io::Result<()> {
    write(
        conf(),
        &format!("# Written by Kounter. Sampling interval, 250 to 5000.\ntick_ms = {ms}\n"),
    )
}

/// The fastest download and upload seen by earlier runs, bytes per second; 0 for one never
/// saved.
pub fn load_net_peak() -> (f64, f64) {
    let text = state()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    parse_net_peak(&text)
}

fn parse_net_peak(text: &str) -> (f64, f64) {
    let rate = |key| get(text, key).filter(|v: &f64| v.is_finite() && *v > 0.0);
    (
        rate("net_peak_down").unwrap_or(0.0),
        rate("net_peak_up").unwrap_or(0.0),
    )
}

pub fn save_net_peak((down, up): (f64, f64)) -> io::Result<()> {
    write(
        state(),
        &format!(
            "# Written by Kounter: the fastest network rates seen, bytes per second.\n\
             net_peak_down = {down:.0}\nnet_peak_up = {up:.0}\n"
        ),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses() {
        let tick = |text| super::get::<u32>(text, "tick_ms");
        assert_eq!(tick("# hi\ntick_ms = 500\n"), Some(500));
        assert_eq!(tick("tick_ms=2000"), Some(2000));
        assert_eq!(tick("other = 1"), None);
        assert_eq!(tick("tick_ms = soon"), None);
    }

    #[test]
    fn parses_net_peak() {
        let peak = super::parse_net_peak;
        assert_eq!(
            peak("# hi\nnet_peak_down = 52000000\nnet_peak_up = 4100000\n"),
            (52e6, 4.1e6)
        );
        assert_eq!(peak("net_peak_up = 7"), (0.0, 7.0));
        assert_eq!(peak("net_peak_down = -1\nnet_peak_up = NaN"), (0.0, 0.0));
        assert_eq!(peak(""), (0.0, 0.0));
    }
}
