//! The collector's one setting, the sampling interval, kept in
//! `$XDG_CONFIG_HOME/kounter/collector.conf` (`~/.config/…` by default) as `tick_ms = 1000`.
//! The app changes it through `SetTick()`; `--tick` on the command line wins over it.

use std::io;
use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("kounter").join("collector.conf"))
}

/// The saved interval, if there is one.
pub fn load_tick() -> Option<u32> {
    parse_tick(&std::fs::read_to_string(path()?).ok()?)
}

fn parse_tick(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "tick_ms").then(|| value.trim().parse().ok())?
    })
}

pub fn save_tick(ms: u32) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("no home directory"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write a new file and rename it over the old one, so a crash never leaves half a file.
    let tmp = path.with_extension("conf.tmp");
    std::fs::write(
        &tmp,
        format!("# Written by Kounter. Sampling interval, 250 to 5000.\ntick_ms = {ms}\n"),
    )?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses() {
        assert_eq!(super::parse_tick("# hi\ntick_ms = 500\n"), Some(500));
        assert_eq!(super::parse_tick("tick_ms=2000"), Some(2000));
        assert_eq!(super::parse_tick("other = 1"), None);
        assert_eq!(super::parse_tick("tick_ms = soon"), None);
    }
}
