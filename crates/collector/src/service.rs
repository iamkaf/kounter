use crate::sampler::Collector;
use kounter_proto::ProcessInfo;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, fdo, interface};

/// The D-Bus face of the collector. Each call locks the collector briefly; the sampler holds
/// the same lock only while it takes a sample.
pub struct Service {
    collector: Arc<Mutex<Collector>>,
}

impl Service {
    pub fn new(collector: Arc<Mutex<Collector>>) -> Self {
        Self { collector }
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

    #[zbus(signal)]
    pub async fn tick(emitter: &SignalEmitter<'_>, seq: u64) -> zbus::Result<()>;
}
