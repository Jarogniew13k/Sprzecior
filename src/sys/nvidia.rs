//! Karty NVIDIA przez NVML (biblioteka sterownika ładowana w locie).

use nvml_wrapper::{
    enum_wrappers::device::{Clock, TemperatureSensor},
    Nvml,
};
use std::sync::OnceLock;

fn nvml() -> Option<&'static Nvml> {
    static N: OnceLock<Option<Nvml>> = OnceLock::new();
    N.get_or_init(|| {
        Nvml::builder()
            .lib_path("libnvidia-ml.so.1".as_ref())
            .init()
            .ok()
    })
    .as_ref()
}

#[derive(Default, Debug)]
pub struct Static {
    pub name: Option<String>,
    pub driver: Option<String>,
    pub vbios: Option<String>,
    pub vram: Option<u64>,
    pub cores: Option<u32>,
    pub bus_width: Option<u32>,
    pub arch: Option<String>,
    pub max_core: Option<f64>,
    pub max_mem: Option<f64>,
}

pub fn info(pci: &str) -> Option<Static> {
    let n = nvml()?;
    let d = n.device_by_pci_bus_id(pci).ok()?;
    let max = |c| d.max_clock_info(c).ok().map(f64::from);
    Some(Static {
        name: d.name().ok(),
        driver: n.sys_driver_version().ok(),
        vbios: d.vbios_version().ok(),
        vram: d.memory_info().ok().map(|m| m.total),
        cores: d.num_cores().ok(),
        bus_width: d.memory_bus_width().ok(),
        arch: d.architecture().ok().map(|a| a.to_string()),
        max_core: max(Clock::Graphics),
        max_mem: max(Clock::Memory),
    })
}

#[derive(Default, Debug)]
pub struct Live {
    pub load: Option<f64>,
    pub mem_load: Option<f64>,
    pub vram_used: Option<f64>,
    pub temp: Option<f64>,
    pub fan: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub core: Option<f64>,
    pub mem: Option<f64>,
}

pub fn live(pci: &str) -> Option<Live> {
    let d = nvml()?.device_by_pci_bus_id(pci).ok()?;
    let u = d.utilization_rates().ok();
    let clock = |c| d.clock_info(c).ok().map(f64::from);
    Some(Live {
        load: u.as_ref().map(|u| u.gpu as f64),
        mem_load: u.as_ref().map(|u| u.memory as f64),
        vram_used: d.memory_info().ok().map(|m| m.used as f64),
        temp: d.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
        fan: d.fan_speed(0).ok().map(f64::from),
        power: d.power_usage().ok().map(|m| m as f64 / 1000.0),
        power_limit: d.enforced_power_limit().ok().map(|m| m as f64 / 1000.0),
        core: clock(Clock::Graphics),
        mem: clock(Clock::Memory),
    })
}
