use crate::hwmon::{self, Sensors};
use crate::sampler::Collector;
use kounter_proto::{
    APP_BUS_NAME, APP_INTERFACE, APP_OBJECT_PATH, DiskInfo, FilesystemInfo, InterfaceInfo,
    ProcessInfo, SensorInfo,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, fdo, interface};

/// The D-Bus face of the collector. Each call locks the collector briefly; the sampler holds
/// the same lock only while it takes a sample.
pub struct Service {
    collector: Arc<Mutex<Collector>>,
    /// Apart from the collector: some sensors take a millisecond or two each to read (NVMe
    /// drives, memory modules on I²C), and the sampler shouldn't wait for them.
    hwmon: Mutex<Sensors>,
}

impl Service {
    pub fn new(collector: Arc<Mutex<Collector>>) -> Self {
        Self {
            collector,
            hwmon: Mutex::new(Sensors::new(hwmon::HWMON)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Collector> {
        // A panic mid-sample leaves data that is at worst one tick stale; keep serving it.
        self.collector.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn unknown_metric(metric: &str) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("unknown metric {metric:?}"))
}

#[interface(name = "io.github.iamkaf.Kounter")]
impl Service {
    fn summary(&self) -> HashMap<String, OwnedVariant> {
        self.lock().summary()
    }

    fn history(&self, metric: &str, seconds: u32) -> fdo::Result<Vec<f64>> {
        self.lock()
            .history(metric, seconds)
            .ok_or_else(|| unknown_metric(metric))
    }

    fn sparkline(&self, metric: &str, points: u32) -> fdo::Result<Vec<f64>> {
        self.lock()
            .sparkline(metric, points)
            .ok_or_else(|| unknown_metric(metric))
    }

    fn per_thread_load(&self) -> Vec<f64> {
        self.lock().thread_load().to_vec()
    }

    fn per_core_load(&self) -> Vec<f64> {
        self.lock().core_load()
    }

    fn processes(&self, sort: &str, filter: &str, limit: u32) -> fdo::Result<Vec<ProcessInfo>> {
        self.lock()
            .processes(sort, filter, limit)
            .map_err(|_| fdo::Error::InvalidArgs(format!("unknown sort key {sort:?}")))
    }

    fn process_detail(&self, pid: u32) -> fdo::Result<HashMap<String, OwnedVariant>> {
        self.lock()
            .process_detail(pid)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no process {pid}")))
    }

    fn disks(&self) -> Vec<DiskInfo> {
        self.lock().disks()
    }

    /// Needs nothing from the sampler, so it doesn't hold up a tick.
    fn filesystems(&self) -> Vec<FilesystemInfo> {
        crate::sampler::filesystems()
    }

    fn interfaces(&self) -> Vec<InterfaceInfo> {
        self.lock().interfaces()
    }

    fn sensors(&self) -> Vec<SensorInfo> {
        let mut out = self
            .hwmon
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .read(std::time::Instant::now());
        out.extend(self.lock().gpu_sensors());
        hwmon::sort(&mut out);
        out
    }

    /// Sample every `ms` milliseconds (250 to 5000) from now on, and remember it. Returns the
    /// interval in effect.
    fn set_tick(&self, ms: u32) -> u32 {
        let tick = self
            .lock()
            .set_tick(std::time::Duration::from_millis(u64::from(ms)));
        let ms = tick.as_millis() as u32;
        if let Err(e) = crate::config::save_tick(ms) {
            eprintln!("kounter-collector: could not save the tick: {e}");
        }
        ms
    }

    /// Raise the app's window if it runs; start it otherwise.
    async fn show_app(&self, #[zbus(connection)] conn: &zbus::Connection) -> fdo::Result<()> {
        let dbus = fdo::DBusProxy::new(conn).await?;
        let name = zbus::names::BusName::try_from(APP_BUS_NAME)
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        if dbus.name_has_owner(name).await? {
            conn.call_method(
                Some(APP_BUS_NAME),
                APP_OBJECT_PATH,
                Some(APP_INTERFACE),
                "Activate",
                &(),
            )
            .await?;
            return Ok(());
        }
        launch_app().map_err(|e| fdo::Error::Failed(format!("could not start the app: {e}")))
    }

    #[zbus(signal)]
    pub async fn tick(emitter: &SignalEmitter<'_>, seq: u64) -> zbus::Result<()>;
}

/// Start the desktop app in a systemd unit of its own, named as desktop launchers name app
/// units (`app-<app ID>@<random>.service`): a child of the collector would live in the
/// collector's cgroup and be stopped with it.
fn launch_app() -> std::io::Result<()> {
    // Next to the collector when installed together; otherwise wherever PATH finds it.
    let app = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("kounter"))
        .filter(|p| p.is_file())
        .map_or_else(|| "kounter".into(), |p| p.into_os_string());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let unit = format!("app-io.github.iamkaf.Kounter@{nanos:x}.service");
    let mut child = std::process::Command::new("systemd-run")
        .args(["--user", "--collect", "--quiet", "--unit", &unit, "--"])
        .arg(&app)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()?;
    // systemd-run returns once the unit has started; reap it so it doesn't linger.
    std::thread::spawn(move || child.wait());
    Ok(())
}
