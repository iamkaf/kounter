//! Every sensor the kernel's hwmon drivers expose under `/sys/class/hwmon`, read when a client
//! asks for them.

use crate::files::SysFile;
use crate::parse;
use kounter_proto::SensorInfo;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const HWMON: &str = "/sys/class/hwmon";

/// How often the chips are looked for again, so ones that appear later (a USB device, a driver
/// loaded by hand) show up. Walking the tree costs far more than reading the inputs.
const REWALK: Duration = Duration::from_secs(60);
/// The soonest to look for chips again after an input failed to read.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Temperature,
    Fan,
    Power,
    Voltage,
    Current,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Temperature => "temperature",
            Kind::Fan => "fan",
            Kind::Power => "power",
            Kind::Voltage => "voltage",
            Kind::Current => "current",
        }
    }

    /// hwmon's units are m°C, RPM, µW, mV and mA.
    fn per_unit(self) -> f64 {
        match self {
            Kind::Temperature | Kind::Voltage | Kind::Current => 1e3,
            Kind::Fan => 1.0,
            Kind::Power => 1e6,
        }
    }
}

/// Splits an hwmon file name into its kind, its stem and whether it is a power average:
/// `temp1_input` is `(Temperature, "temp1", false)`, `power1_average` `(Power, "power1", true)`.
/// `None` for every other file.
pub fn input_file(file: &str) -> Option<(Kind, &str, bool)> {
    let (stem, suffix) = file.split_once('_')?;
    let digits = stem.trim_start_matches(|c: char| c.is_ascii_lowercase());
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let kind = match &stem[..stem.len() - digits.len()] {
        "temp" => Kind::Temperature,
        "fan" => Kind::Fan,
        "power" => Kind::Power,
        "in" => Kind::Voltage,
        "curr" => Kind::Current,
        _ => return None,
    };
    match suffix {
        "input" => Some((kind, stem, false)),
        "average" if kind == Kind::Power => Some((kind, stem, true)),
        _ => None,
    }
}

/// A reading in its proper unit, or `None` if it can't be right. Unconnected thermistors read
/// -128 or 127 °C (the ends of a signed byte), and nothing in a running computer reads below
/// -100 or above 200.
pub fn value(raw: i64, kind: Kind) -> Option<f64> {
    let v = raw as f64 / kind.per_unit();
    if kind == Kind::Temperature && (v <= -100.0 || v >= 200.0 || v == 127.0) {
        return None;
    }
    Some(v)
}

/// A readable name for a chip, from its driver's name and its device:
/// `CPU (k10temp)`, `nvme0 (Samsung SSD 990 PRO 2TB)`, `Memory module`, `eno1 (r8169)`;
/// other drivers keep their name.
pub fn chip_title(name: &str, device: Option<&Path>) -> String {
    match name {
        "k10temp" | "zenpower" | "coretemp" => format!("CPU ({name})"),
        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => format!("GPU ({name})"),
        "spd5118" | "jc42" | "ee1004" => "Memory module".to_owned(),
        "nvme" => device
            .and_then(nvme_title)
            .unwrap_or_else(|| name.to_owned()),
        _ => device
            .and_then(|d| interface_title(name, d))
            .unwrap_or_else(|| name.to_owned()),
    }
}

/// A network card's sensor, named after its interface. The chip's device is often its PHY,
/// a few levels below the card (`…/0000:08:00.0/mdio_bus/r8169-0-800/r8169-0-800:00`), and
/// its name carries the PHY's address (`r8169_0_800:00`).
fn interface_title(name: &str, device: &Path) -> Option<String> {
    let interface = device.ancestors().take(4).find_map(|d| {
        std::fs::read_dir(d.join("net"))
            .ok()?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .min()
    })?;
    let driver = name.split('_').next().unwrap_or(name);
    Some(format!("{interface} ({driver})"))
}

/// The NVMe controller behind an `nvme` chip and its model. Newer kernels point the chip's
/// device at the controller (`…/nvme/nvme0`), older ones at the PCI function above it.
fn nvme_title(device: &Path) -> Option<String> {
    let controller = match device.file_name()?.to_str()? {
        n if n.starts_with("nvme") => device.to_path_buf(),
        _ => std::fs::read_dir(device.join("nvme"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .min()?,
    };
    let name = controller.file_name()?.to_str()?.to_owned();
    Some(match std::fs::read_to_string(controller.join("model")) {
        Ok(model) if !model.trim().is_empty() => format!("{name} ({})", model.trim()),
        _ => name,
    })
}

/// Natural order: runs of digits compare as numbers, so `fan2` comes before `fan10`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, nb) = (digits(a), digits(b));
                let (da, db) = (&a[..na], &b[..nb]);
                // Without leading zeros, the longer number is the larger.
                let zeros = |d: &[u8]| d.iter().take_while(|&&c| c == b'0').count();
                let (za, zb) = (&da[zeros(da)..], &db[zeros(db)..]);
                let ord = za.len().cmp(&zb.len()).then_with(|| za.cmp(zb));
                if ord != Ordering::Equal {
                    return ord;
                }
                (a, b) = (&a[na..], &b[nb..]);
            }
            (Some(x), Some(y)) => {
                let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                (a, b) = (&a[1..], &b[1..]);
            }
        }
    }
}

/// Sensors in the order `Sensors()` promises: by chip, then label.
pub fn sort(sensors: &mut [SensorInfo]) {
    sensors.sort_by(|a, b| {
        natural_cmp(&a.chip, &b.chip)
            .then_with(|| natural_cmp(&a.label, &b.label))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// One input file, held open between calls.
struct Input {
    chip: String,
    label: String,
    kind: Kind,
    id: String,
    high: f64,
    file: SysFile,
}

/// The hwmon inputs, found once and re-read on each call.
pub struct Sensors {
    root: PathBuf,
    inputs: Vec<Input>,
    walked: Option<Instant>,
}

impl Sensors {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            inputs: Vec::new(),
            walked: None,
        }
    }

    /// Every input that reads a believable value right now. Looks for chips on the first call,
    /// every minute after that, and when an input fails to read (its chip went away, or its
    /// driver was reloaded under another hwmon number), though not more often than every
    /// [`RETRY`]: some inputs always fail, and they shouldn't cost the others.
    pub fn read(&mut self, now: Instant) -> Vec<SensorInfo> {
        if self.walked.is_none_or(|t| now.duration_since(t) >= REWALK) {
            self.walk(now);
        }
        let (out, failed) = self.read_inputs();
        if failed && self.walked.is_some_and(|t| now.duration_since(t) >= RETRY) {
            self.walk(now);
            return self.read_inputs().0;
        }
        out
    }

    /// The inputs that read, and whether any failed to.
    fn read_inputs(&mut self) -> (Vec<SensorInfo>, bool) {
        let mut out = Vec::with_capacity(self.inputs.len());
        let mut failed = false;
        for input in &mut self.inputs {
            let Ok(buf) = input.file.read() else {
                failed = true;
                continue;
            };
            let Some(v) = parse::single_i64(buf).and_then(|raw| value(raw, input.kind)) else {
                continue;
            };
            out.push(SensorInfo {
                chip: input.chip.clone(),
                label: input.label.clone(),
                kind: input.kind.as_str().to_owned(),
                id: input.id.clone(),
                value: v,
                high: input.high,
            });
        }
        (out, failed)
    }

    fn walk(&mut self, now: Instant) {
        self.walked = Some(now);
        let mut chips: Vec<(String, String, Vec<Input>)> = std::fs::read_dir(&self.root)
            .map(|dir| dir.flatten().filter_map(|e| chip(&e.path())).collect())
            .unwrap_or_default();
        // Number chips that share a title in an order that survives reboots, unlike hwmonN.
        chips.sort_by(|a, b| a.1.cmp(&b.1));
        let mut titles: Vec<String> = Vec::with_capacity(chips.len());
        self.inputs.clear();
        let alike = |title: &str| chips.iter().filter(|c| c.0 == title).count();
        let counts: Vec<usize> = chips.iter().map(|c| alike(&c.0)).collect();
        for ((title, _, inputs), count) in chips.into_iter().zip(counts) {
            let n = titles.iter().filter(|t| **t == title).count();
            titles.push(title.clone());
            let title = if count == 1 {
                title
            } else {
                format!("{title} {}", n + 1)
            };
            for mut input in inputs {
                input.chip.clone_from(&title);
                self.inputs.push(input);
            }
        }
    }
}

/// One hwmon directory: its title, the key it sorts by, and its readable inputs. Inputs that
/// fail to read or read nonsense now are left out, so they don't cause a walk on every call.
fn chip(dir: &Path) -> Option<(String, String, Vec<Input>)> {
    let name = std::fs::read_to_string(dir.join("name")).ok()?;
    let name = name.trim();
    let device = std::fs::canonicalize(dir.join("device")).ok();
    let title = chip_title(name, device.as_deref());
    // Inputs are named by the device they measure, which keeps its path across boots.
    let key = match &device {
        Some(d) => d.display().to_string(),
        None => format!("{}/{name}", dir.display()),
    };
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    files.sort_by(|a, b| natural_cmp(a, b));
    let read = |file: &str| std::fs::read(dir.join(file)).ok();
    let mut inputs = Vec::new();
    for file in &files {
        let Some((kind, stem, average)) = input_file(file) else {
            continue;
        };
        // Some power meters offer both; the instant reading is the one to show.
        if average && files.iter().any(|f| *f == format!("{stem}_input")) {
            continue;
        }
        let Ok(mut f) = SysFile::open(dir.join(file)) else {
            continue;
        };
        let readable = f
            .read()
            .ok()
            .and_then(parse::single_i64)
            .and_then(|raw| value(raw, kind));
        if readable.is_none() {
            continue;
        }
        let label = read(&format!("{stem}_label"))
            .and_then(|l| String::from_utf8(l).ok())
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| stem.to_owned());
        let high = ["crit", "max"]
            .iter()
            .find_map(|limit| {
                let raw = parse::single_i64(&read(&format!("{stem}_{limit}"))?)?;
                Some(raw as f64 / kind.per_unit()).filter(|v| *v > 0.0)
            })
            .unwrap_or(-1.0);
        inputs.push(Input {
            chip: title.clone(),
            label,
            kind,
            id: format!("{key}/{file}"),
            high,
            file: f,
        });
    }
    (!inputs.is_empty()).then_some((title, key, inputs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_files() {
        assert_eq!(
            input_file("temp1_input"),
            Some((Kind::Temperature, "temp1", false))
        );
        assert_eq!(input_file("fan10_input"), Some((Kind::Fan, "fan10", false)));
        assert_eq!(input_file("in0_input"), Some((Kind::Voltage, "in0", false)));
        assert_eq!(
            input_file("curr2_input"),
            Some((Kind::Current, "curr2", false))
        );
        assert_eq!(
            input_file("power1_average"),
            Some((Kind::Power, "power1", true))
        );
        for other in [
            "temp1_label",
            "temp1_crit",
            "freq1_input",
            "intrusion0_alarm",
            "power1_average_interval",
            "temp_input",
            "name",
            "in_input",
            "temp1a_input",
        ] {
            assert_eq!(input_file(other), None, "{other}");
        }
    }

    #[test]
    fn values() {
        assert_eq!(value(50_125, Kind::Temperature), Some(50.125));
        assert_eq!(value(-128_000, Kind::Temperature), None);
        assert_eq!(value(127_000, Kind::Temperature), None);
        assert_eq!(value(126_000, Kind::Temperature), Some(126.0));
        assert_eq!(value(250_000, Kind::Temperature), None);
        assert_eq!(value(-5_000, Kind::Temperature), Some(-5.0));
        assert_eq!(value(52_830_000, Kind::Power), Some(52.83));
        assert_eq!(value(1_199, Kind::Voltage), Some(1.199));
        assert_eq!(value(0, Kind::Fan), Some(0.0));
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["fan10", "fan2", "Fan1", "temp1", "fan02x", "fan"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["fan", "Fan1", "fan2", "fan02x", "fan10", "temp1"]);
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
    }

    /// A fake `/sys/class/hwmon` with the chips this machine has, plus two of one kind.
    #[test]
    fn walks_a_hwmon_tree() {
        let root = std::env::temp_dir().join(format!("kounter-hwmon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |path: &str, s: &str| {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        let link = |dir: &str, target: &str| {
            std::os::unix::fs::symlink(root.join(target), root.join(dir).join("device")).unwrap()
        };
        write("devices/nvme/nvme0/model", "KINGSTON SKC3000S1024G     \n");
        write("devices/k10/x", "");
        write("devices/spd-51/x", "");
        write("devices/spd-53/x", "");

        write("class/hwmon0/name", "nvme\n");
        write("class/hwmon0/temp1_input", "37850\n");
        write("class/hwmon0/temp1_label", "Composite\n");
        write("class/hwmon0/temp1_max", "83850\n");
        write("class/hwmon0/temp1_crit", "88850\n");
        write("class/hwmon0/temp3_input", "67850\n");
        link("class/hwmon0", "devices/nvme/nvme0");

        write("class/hwmon2/name", "k10temp\n");
        write("class/hwmon2/temp1_input", "50125\n");
        write("class/hwmon2/temp1_label", "Tctl\n");
        // An unconnected input: left out.
        write("class/hwmon2/temp2_input", "-128000\n");
        link("class/hwmon2", "devices/k10");

        // Two of a kind, numbered in device order whatever their hwmon numbers.
        write("class/hwmon6/name", "spd5118\n");
        write("class/hwmon6/temp1_input", "39750\n");
        link("class/hwmon6", "devices/spd-51");
        write("class/hwmon5/name", "spd5118\n");
        write("class/hwmon5/temp1_input", "39250\n");
        link("class/hwmon5", "devices/spd-53");

        write("class/hwmon1/name", "amdgpu\n");
        write("class/hwmon1/power1_average", "40000000\n");
        write("class/hwmon1/power1_input", "52830000\n");
        write("class/hwmon1/power1_label", "PPT\n");
        write("class/hwmon1/fan10_input", "900\n");
        write("class/hwmon1/fan2_input", "1200\n");
        write("class/hwmon1/in0_input", "1199\n");

        // A network card's PHY, named after the card's interface.
        write("devices/nic/net/eno1/x", "");
        write("devices/nic/mdio_bus/r8169-0-800/r8169-0-800:00/x", "");
        write("class/hwmon4/name", "r8169_0_800:00\n");
        write("class/hwmon4/temp1_input", "46000\n");
        link(
            "class/hwmon4",
            "devices/nic/mdio_bus/r8169-0-800/r8169-0-800:00",
        );

        // No inputs at all: not listed.
        write("class/hwmon3/name", "asus\n");

        let mut sensors = Sensors::new(root.join("class"));
        let mut got = sensors.read(Instant::now());
        sort(&mut got);
        let rows: Vec<(&str, &str, &str, f64, f64)> = got
            .iter()
            .map(|s| (&*s.chip, &*s.label, &*s.kind, s.value, s.high))
            .collect();
        assert_eq!(
            rows,
            [
                ("CPU (k10temp)", "Tctl", "temperature", 50.125, -1.0),
                ("eno1 (r8169)", "temp1", "temperature", 46.0, -1.0),
                ("GPU (amdgpu)", "fan2", "fan", 1200.0, -1.0),
                ("GPU (amdgpu)", "fan10", "fan", 900.0, -1.0),
                ("GPU (amdgpu)", "in0", "voltage", 1.199, -1.0),
                ("GPU (amdgpu)", "PPT", "power", 52.83, -1.0),
                ("Memory module 1", "temp1", "temperature", 39.75, -1.0),
                ("Memory module 2", "temp1", "temperature", 39.25, -1.0),
                (
                    "nvme0 (KINGSTON SKC3000S1024G)",
                    "Composite",
                    "temperature",
                    37.85,
                    88.85
                ),
                (
                    "nvme0 (KINGSTON SKC3000S1024G)",
                    "temp3",
                    "temperature",
                    67.85,
                    -1.0
                ),
            ]
        );
        let devices = std::fs::canonicalize(root.join("devices")).unwrap();
        assert_eq!(got[0].id, format!("{}/k10/temp1_input", devices.display()));

        // Chips that come and go are noticed within a minute.
        std::fs::remove_dir_all(root.join("class/hwmon1")).unwrap();
        write("class/hwmon7/name", "nct6798\n");
        write("class/hwmon7/fan1_input", "650\n");
        let later = sensors.read(Instant::now() + REWALK);
        assert_eq!(later.len(), 7);
        assert!(later.iter().all(|s| s.chip != "GPU (amdgpu)"));
        assert!(later.iter().any(|s| s.chip == "nct6798"));

        // An input that fails to read (here a directory: EISDIR) costs only itself, before
        // and after looking for chips again.
        std::fs::create_dir_all(root.join("class/hwmon7/fan2_input")).unwrap();
        let start = Instant::now() + REWALK * 2;
        assert_eq!(sensors.read(start).len(), 7);
        assert_eq!(sensors.read(start + Duration::from_secs(1)).len(), 7);
        assert_eq!(sensors.read(start + RETRY).len(), 7);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
