//! Turning readings into the short strings the UI shows.

/// Sizes in binary units, as system monitors usually count them: `412 MiB`, `3.1 GiB`. Every
/// unit steps up at 1000 (dividing by 1024), so a number never takes four digits.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{n} B"),
        // Below 10, one decimal says something; above, it is noise.
        _ if v < 10.0 => format!("{v:.1} {}", UNITS[unit]),
        _ => format!("{v:.0} {}", UNITS[unit]),
    }
}

/// A transfer rate in the same binary units as sizes, so a rate and a size compare: `0.8 MiB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let (value, unit) = rate_parts(bytes_per_sec);
    format!("{value} {unit}")
}

/// [`rate`] split into the number and its unit, for a large number with a small unit beside it.
pub fn rate_parts(bytes_per_sec: f64) -> (String, &'static str) {
    const UNITS: [&str; 4] = ["B/s", "KiB/s", "MiB/s", "GiB/s"];
    let mut v = bytes_per_sec.max(0.0);
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let value = if unit == 0 || v >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    (value, UNITS[unit])
}

/// How long ago, for a time axis: `Now`, `−30s`, `−1:30`, `−5m`.
pub fn ago(secs: u64) -> String {
    if secs == 0 {
        "Now".to_owned()
    } else if secs.is_multiple_of(60) {
        format!("−{}m", secs / 60)
    } else if secs >= 60 {
        format!("−{}:{:02}", secs / 60, secs % 60)
    } else {
        format!("−{secs}s")
    }
}

/// A percentage for a table cell: one decimal.
pub fn percent(p: f64) -> String {
    format!("{p:.1}%")
}

/// A frequency in MHz as GHz: `4.87 GHz`.
pub fn ghz(mhz: f64) -> String {
    format!("{:.2} GHz", mhz / 1000.0)
}

/// The sampling interval: `1 s`, `500 ms`.
pub fn tick(ms: u32) -> String {
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

/// A count with its thousands set apart: `3 948`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// When something started, in local time: `09:14` today, `3 Dec 09:14` earlier this year,
/// `3 Dec 2025` before that.
pub fn clock(epoch: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    match (local(epoch), local(now)) {
        (Some(t), Some(n)) => clock_between(&t, &n),
        _ => String::new(),
    }
}

/// The parts of a local time that [`clock`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Local {
    year: i32,
    day_of_year: i32,
    month: usize,
    day: i32,
    hour: i32,
    minute: i32,
}

fn local(epoch: u64) -> Option<Local> {
    let t = libc::time_t::try_from(epoch).ok()?;
    // SAFETY: an all-zero tm is valid for localtime_r to overwrite.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some(Local {
        year: tm.tm_year + 1900,
        day_of_year: tm.tm_yday,
        month: usize::try_from(tm.tm_mon).ok()?.min(11),
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
    })
}

fn clock_between(t: &Local, now: &Local) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let time = format!("{:02}:{:02}", t.hour, t.minute);
    if t.year == now.year && t.day_of_year == now.day_of_year {
        time
    } else if t.year == now.year {
        format!("{} {} {time}", t.day, MONTHS[t.month])
    } else {
        format!("{} {} {}", t.day, MONTHS[t.month], t.year)
    }
}

/// A CPU model name without the vendor's boilerplate: `AMD Ryzen 9 7900X 12-Core Processor`
/// becomes `Ryzen 9 7900X`, `Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz` becomes `Core i7-8700K`.
pub fn cpu_model(name: &str) -> String {
    // AMD APUs append "with Radeon Graphics".
    let name = name.split(" with ").next().unwrap_or(name);
    let words: Vec<&str> = name
        .split_whitespace()
        // Everything from the clock speed on is noise.
        .take_while(|w| *w != "@")
        .map(|w| w.trim_end_matches("(R)").trim_end_matches("(TM)"))
        .filter(|w| {
            !matches!(*w, "AMD" | "Intel" | "CPU" | "Processor")
                // "12-Core", "Six-Core", "8-core"
                && !w.to_ascii_lowercase().ends_with("-core")
        })
        .collect();
    if words.is_empty() {
        name.trim().to_owned()
    } else {
        words.join(" ")
    }
}

/// A GPU model name without the vendor's boilerplate: `NVIDIA GeForce RTX 4070 Ti SUPER`
/// becomes `RTX 4070 Ti Super`.
pub fn gpu_model(name: &str) -> String {
    let words: Vec<String> = name
        .split_whitespace()
        .filter(|w| !matches!(*w, "NVIDIA" | "GeForce" | "AMD" | "Intel(R)" | "Intel"))
        .map(|w| match w {
            "SUPER" => "Super".to_owned(),
            _ => w.to_owned(),
        })
        .collect();
    if words.is_empty() {
        name.trim().to_owned()
    } else {
        words.join(" ")
    }
}

/// Gibibytes with one decimal, without the unit: `6.2`.
pub fn gib(n: u64) -> String {
    format!("{:.1}", n as f64 / (1u64 << 30) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_names() {
        assert_eq!(
            gpu_model("NVIDIA GeForce RTX 4070 Ti SUPER"),
            "RTX 4070 Ti Super"
        );
        assert_eq!(gpu_model("NVIDIA RTX A4000"), "RTX A4000");
        assert_eq!(gib(6_657_199_308), "6.2");
    }

    #[test]
    fn memory() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1023), "1.0 KiB");
        assert_eq!(bytes(1010 * 1024 * 1024), "1.0 GiB");
        assert_eq!(bytes(1536), "1.5 KiB");
        assert_eq!(bytes(412 * 1024 * 1024), "412 MiB");
        assert_eq!(bytes(3_328_599_654), "3.1 GiB");
        assert_eq!(bytes(64 * 1024 * 1024 * 1024), "64 GiB");
    }

    #[test]
    fn rates() {
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(-3.0), "0 B/s");
        assert_eq!(rate(999.0), "999 B/s");
        assert_eq!(rate(13_002_342.0), "12.4 MiB/s");
        assert_eq!(rate(812.0 * 1024.0), "812 KiB/s");
        // Up a unit at 1000, so never four digits.
        assert_eq!(rate(1000.0), "1.0 KiB/s");
        assert_eq!(
            rate_parts(1.5 * 1024f64.powi(3)),
            ("1.5".to_owned(), "GiB/s")
        );
    }

    #[test]
    fn small_things() {
        assert_eq!(percent(18.44), "18.4%");
        assert_eq!(ghz(4870.0), "4.87 GHz");
        assert_eq!(tick(1000), "1 s");
        assert_eq!(tick(250), "250 ms");
    }

    #[test]
    fn grouping() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(412), "412");
        assert_eq!(grouped(3948), "3 948");
        assert_eq!(grouped(1_234_567), "1 234 567");
    }

    #[test]
    fn start_times() {
        let at = |year, day_of_year, month, day, hour, minute| Local {
            year,
            day_of_year,
            month,
            day,
            hour,
            minute,
        };
        let now = at(2026, 339, 11, 6, 21, 0);
        assert_eq!(clock_between(&at(2026, 339, 11, 6, 9, 14), &now), "09:14");
        assert_eq!(
            clock_between(&at(2026, 336, 11, 3, 14, 2), &now),
            "3 Dec 14:02"
        );
        assert_eq!(
            clock_between(&at(2025, 300, 9, 28, 1, 0), &now),
            "28 Oct 2025"
        );
        assert!(!clock(0).is_empty());
    }

    #[test]
    fn cpu_models() {
        assert_eq!(
            cpu_model("AMD Ryzen 9 7900X 12-Core Processor"),
            "Ryzen 9 7900X"
        );
        assert_eq!(
            cpu_model("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"),
            "Core i7-8700K"
        );
        assert_eq!(
            cpu_model("AMD Ryzen 7 7840U w/ Radeon 780M Graphics"),
            "Ryzen 7 7840U w/ Radeon 780M Graphics"
        );
        assert_eq!(
            cpu_model("AMD Ryzen 5 5600G with Radeon Graphics"),
            "Ryzen 5 5600G"
        );
        assert_eq!(cpu_model("Processor"), "Processor");
    }
}
