use crate::hwmon::{self, Sensors};
use crate::sampler::{Collector, PssCache};
use kounter_proto::{
    APP_BUS_NAME, APP_INTERFACE, APP_OBJECT_PATH, DiskInfo, FilesystemInfo, InterfaceInfo,
    ProcessInfo, SensorInfo,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, fdo, interface};

/// The D-Bus face of the collector. Each call locks the collector briefly; the sampler holds
/// the same lock only while it takes a sample.
///
/// zbus answers every call on one thread, so a call that reads hardware itself (sensors,
/// filesystems, a process's memory map) runs on a thread of its own: a slow one holds up
/// only its caller.
pub struct Service {
    collector: Arc<Mutex<Collector>>,
    tick_changed: Arc<Condvar>,
    /// Apart from the collector: some sensors take a millisecond or two each to read (NVMe
    /// drives, memory modules on I²C), and the sampler shouldn't wait for them.
    hwmon: Arc<Mutex<Sensors>>,
    pss: Arc<Mutex<PssCache>>,
    sensors_stuck: Arc<AtomicBool>,
    filesystems_stuck: Arc<AtomicBool>,
}

/// How long a call that reads hardware may take before its caller gets an error instead.
#[cfg(not(test))]
const SLOW_LIMIT: Duration = Duration::from_secs(3);
#[cfg(test)]
const SLOW_LIMIT: Duration = Duration::from_millis(200);

impl Service {
    pub fn new(collector: Arc<Mutex<Collector>>, tick_changed: Arc<Condvar>) -> Self {
        Self {
            collector,
            tick_changed,
            hwmon: Arc::new(Mutex::new(Sensors::new(hwmon::HWMON))),
            pss: Arc::default(),
            sensors_stuck: Arc::default(),
            filesystems_stuck: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Collector> {
        lock(&self.collector)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic mid-sample leaves data that is at worst one tick stale; keep serving it.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run `work` on a thread of its own and wait for it without holding up other calls. With
/// `stuck`, give up after [`SLOW_LIMIT`] and fail every call at once until the stuck one
/// returns (a hung mount may never), rather than start a thread per call behind it.
async fn off_thread<T: Send + 'static>(
    what: &str,
    stuck: Option<&Arc<AtomicBool>>,
    work: impl FnOnce() -> T + Send + 'static,
) -> fdo::Result<T> {
    let failed = || fdo::Error::Failed(format!("reading {what} is taking too long"));
    if stuck.is_some_and(|s| s.load(Ordering::Relaxed)) {
        return Err(failed());
    }
    let (tx, rx) = futures_channel::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    let done = tx.clone();
    let flag = stuck.cloned();
    std::thread::Builder::new()
        .name("kounter-call".into())
        .spawn(move || {
            let out = work();
            if let Some(tx) = lock(&done).take() {
                let _ = tx.send(Ok(out));
            }
            if let Some(flag) = flag {
                flag.store(false, Ordering::Relaxed);
            }
        })
        .map_err(|e| fdo::Error::Failed(e.to_string()))?;
    if let Some(flag) = stuck.cloned() {
        std::thread::Builder::new()
            .name("kounter-limit".into())
            .spawn(move || {
                std::thread::sleep(SLOW_LIMIT);
                if let Some(tx) = lock(&tx).take() {
                    flag.store(true, Ordering::Relaxed);
                    let _ = tx.send(Err(()));
                }
            })
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
    }
    match rx.await {
        Ok(Ok(out)) => Ok(out),
        _ => Err(failed()),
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

    async fn process_detail(&self, pid: u32) -> fdo::Result<HashMap<String, OwnedVariant>> {
        let (collector, pss) = (self.collector.clone(), self.pss.clone());
        off_thread("process details", None, move || {
            let (mut m, extras) = lock(&collector).process_detail(pid)?;
            extras.read(&mut lock(&pss), Instant::now(), &mut m);
            Some(m)
        })
        .await?
        .ok_or_else(|| fdo::Error::InvalidArgs(format!("no process {pid}")))
    }

    fn disks(&self) -> Vec<DiskInfo> {
        self.lock().disks()
    }

    /// Needs nothing from the sampler, so it doesn't hold up a tick.
    async fn filesystems(&self) -> fdo::Result<Vec<FilesystemInfo>> {
        off_thread(
            "filesystems",
            Some(&self.filesystems_stuck),
            crate::sampler::filesystems,
        )
        .await
    }

    fn interfaces(&self) -> Vec<InterfaceInfo> {
        self.lock().interfaces()
    }

    async fn sensors(&self) -> fdo::Result<Vec<SensorInfo>> {
        let (collector, hwmon) = (self.collector.clone(), self.hwmon.clone());
        off_thread("sensors", Some(&self.sensors_stuck), move || {
            let mut out = lock(&hwmon).read(Instant::now());
            out.extend(lock(&collector).gpu_sensors());
            hwmon::sort(&mut out);
            out
        })
        .await
    }

    /// Sample every `ms` milliseconds (250 to 5000) from now on, and remember it. Returns the
    /// interval in effect.
    fn set_tick(&self, ms: u32) -> u32 {
        let tick = self
            .lock()
            .set_tick(std::time::Duration::from_millis(u64::from(ms)));
        self.tick_changed.notify_one();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_read_fails_its_caller_and_later_ones_until_it_returns() {
        let stuck = Arc::new(AtomicBool::new(false));
        let quick = zbus::block_on(off_thread("x", Some(&stuck), || 7));
        assert_eq!(quick.ok(), Some(7));
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let started = Instant::now();
        let hung = zbus::block_on(off_thread("x", Some(&stuck), move || wait.recv()));
        assert!(hung.is_err());
        assert!(started.elapsed() < SLOW_LIMIT * 3);
        // While it hangs, later calls fail at once instead of starting threads behind it.
        let started = Instant::now();
        assert!(zbus::block_on(off_thread("x", Some(&stuck), || 1)).is_err());
        assert!(started.elapsed() < SLOW_LIMIT);
        release.send(()).unwrap();
        while stuck.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            zbus::block_on(off_thread("x", Some(&stuck), || 2)).ok(),
            Some(2)
        );
    }
}
