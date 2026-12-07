//! GPU readings. NVIDIA cards are read through NVML; AMD and Intel cards (DRM sysfs and
//! `/proc/[pid]/fdinfo`) can implement [`Gpu`] later.

use std::collections::HashMap;

/// One reading of the whole card. A field is `None` when the card or driver doesn't report it.
#[derive(Debug, Clone, Default)]
pub struct Reading {
    /// Share of time the card was busy (3D or compute), percent.
    pub load: f64,
    /// Video encoder load, percent.
    pub encoder: Option<f64>,
    /// Bytes of video memory in use, and installed.
    pub memory: Option<(u64, u64)>,
    /// °C.
    pub temp: Option<f64>,
    /// Watts drawn, and the limit.
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    /// Graphics clock, MHz.
    pub clock: Option<f64>,
    /// Fan speed, percent of its maximum.
    pub fan: Option<f64>,
}

/// One process's use of the card.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProcUse {
    /// Percent of the card's time (3D or compute) since the last call.
    pub load: f64,
    /// Bytes of video memory, when the driver says.
    pub memory: Option<u64>,
}

pub trait Gpu: Send {
    /// The card's model name.
    fn name(&self) -> &str;
    /// How it is read (`NVML`).
    fn source(&self) -> &'static str;
    /// The temperature the card shuts down at, °C.
    fn temp_limit(&self) -> Option<f64>;
    fn read(&mut self) -> Reading;
    /// Fill `out` with every process that has the card open, by PID.
    fn processes(&mut self, out: &mut HashMap<u32, ProcUse>);
}

/// The first GPU found, or `None` when there is none we can read.
pub fn open() -> Option<Box<dyn Gpu>> {
    nvidia::Nvidia::open().map(|g| Box::new(g) as Box<dyn Gpu>)
}

mod nvidia {
    use super::{Gpu, ProcUse, Reading};
    use nvml_wrapper::Nvml;
    use nvml_wrapper::device::Device;
    use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor, TemperatureThreshold};
    use nvml_wrapper::enums::device::UsedGpuMemory;
    use std::collections::HashMap;

    const FAN_EVERY: u32 = 5;

    pub struct Nvidia {
        device: Device<'static>,
        name: String,
        temp_limit: Option<f64>,
        fans: u32,
        /// Reading the fan takes the driver half a millisecond, far more than anything else
        /// here, and fans change slowly: read it every few calls.
        fan: Option<f64>,
        reads: u32,
        /// The newest per-process sample seen so far, so each call reads only newer ones.
        last_sample: u64,
    }

    impl Nvidia {
        pub fn open() -> Option<Self> {
            // NVML is loaded with dlopen; without the NVIDIA driver this just fails.
            let nvml = Nvml::init().ok()?;
            // The collector reads the card until it exits, so keeping NVML for good is what we
            // want, and lets the device handle borrow it.
            let nvml: &'static Nvml = Box::leak(Box::new(nvml));
            let device = nvml.device_by_index(0).ok()?;
            let name = device.name().unwrap_or_else(|_| "NVIDIA GPU".to_owned());
            let fans = device.num_fans().unwrap_or(0);
            let temp_limit = device
                .temperature_threshold(TemperatureThreshold::Shutdown)
                .ok()
                .map(f64::from);
            let mut gpu = Self {
                device,
                name,
                temp_limit,
                fans,
                fan: None,
                reads: 0,
                last_sample: 0,
            };
            // Skip the samples buffered before we started.
            gpu.processes(&mut HashMap::new());
            Some(gpu)
        }
    }

    impl Gpu for Nvidia {
        fn name(&self) -> &str {
            &self.name
        }

        fn source(&self) -> &'static str {
            "NVML"
        }

        fn temp_limit(&self) -> Option<f64> {
            self.temp_limit
        }

        fn read(&mut self) -> Reading {
            let d = &self.device;
            if self.reads.is_multiple_of(FAN_EVERY) {
                self.fan = (0..self.fans)
                    .filter_map(|i| d.fan_speed(i).ok())
                    .max()
                    .map(f64::from);
            }
            self.reads = self.reads.wrapping_add(1);
            Reading {
                load: d.utilization_rates().map_or(0.0, |u| f64::from(u.gpu)),
                encoder: d
                    .encoder_utilization()
                    .ok()
                    .map(|u| f64::from(u.utilization)),
                memory: d.memory_info().ok().map(|m| (m.used, m.total)),
                temp: d.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
                power: d.power_usage().ok().map(|mw| f64::from(mw) / 1000.0),
                power_limit: d
                    .enforced_power_limit()
                    .ok()
                    .map(|mw| f64::from(mw) / 1000.0),
                clock: d.clock_info(Clock::Graphics).ok().map(f64::from),
                fan: self.fan,
            }
        }

        fn processes(&mut self, out: &mut HashMap<u32, ProcUse>) {
            out.clear();
            let d = &self.device;
            let running = d
                .running_graphics_processes()
                .unwrap_or_default()
                .into_iter()
                .chain(d.running_compute_processes().unwrap_or_default());
            for p in running {
                let memory = match p.used_gpu_memory {
                    UsedGpuMemory::Used(b) => Some(b),
                    UsedGpuMemory::Unavailable => None,
                };
                let e = out.entry(p.pid).or_default();
                // A process in both lists reports its memory in each.
                e.memory = e.memory.max(memory);
            }
            // Samples come a few times a second, only for processes that were busy; average
            // each process's samples since the last call.
            let samples = d
                .process_utilization_stats(self.last_sample)
                .unwrap_or_default();
            let mut sums: HashMap<u32, (u32, u32)> = HashMap::new();
            for s in &samples {
                self.last_sample = self.last_sample.max(s.timestamp);
                let e = sums.entry(s.pid).or_default();
                e.0 += s.sm_util;
                e.1 += 1;
            }
            for (pid, (sum, n)) in sums {
                out.entry(pid).or_default().load = f64::from(sum) / f64::from(n.max(1));
            }
        }
    }
}
