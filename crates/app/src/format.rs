//! Turning readings into the short strings the UI shows.

/// Memory in binary units, as system monitors usually count it: `412 MiB`, `3.1 GiB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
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

/// A transfer rate in decimal units, as network rates are usually given: `0.8 MB/s`.
pub fn rate(bytes_per_sec: f64) -> String {
    let (value, unit) = rate_parts(bytes_per_sec);
    format!("{value} {unit}")
}

/// [`rate`] split into the number and its unit, for a large number with a small unit beside it.
pub fn rate_parts(bytes_per_sec: f64) -> (String, &'static str) {
    const UNITS: [&str; 4] = ["B/s", "kB/s", "MB/s", "GB/s"];
    let mut v = bytes_per_sec.max(0.0);
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    let value = if unit == 0 || v >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    (value, UNITS[unit])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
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
        assert_eq!(rate(12_400_000.0), "12.4 MB/s");
        assert_eq!(rate(812_000.0), "812 kB/s");
        assert_eq!(rate_parts(1_500_000_000.0), ("1.5".to_owned(), "GB/s"));
    }

    #[test]
    fn small_things() {
        assert_eq!(percent(18.44), "18.4%");
        assert_eq!(ghz(4870.0), "4.87 GHz");
        assert_eq!(tick(1000), "1 s");
        assert_eq!(tick(250), "250 ms");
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
