//! Cykliczny odczyt wszystkich wartości zmiennych w czasie. Działa w osobnym wątku.

use super::{devices, gpu, gpu::GpuInfo, memory, nvidia, storage::DiskInfo, *};
use crate::{
    fmt::Kind,
    helper::{Client, Request},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Reading {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub value: f64,
    /// Próg, od którego wartość jest niepokojąca.
    pub limit: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub icon: &'static str,
    pub readings: Vec<Reading>,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub groups: Vec<Group>,
    pub values: HashMap<String, f64>,
}

impl Sample {
    pub fn get(&self, id: &str) -> Option<f64> {
        self.values.get(id).copied()
    }
}

/// Sterowanie wątkiem pomiarowym z interfejsu.
pub struct Control {
    pub interval_ms: AtomicU64,
    /// Uśpionej karty NVIDIA nie odpytujemy bez potrzeby, bo to ją wybudza.
    pub wake_nvidia: AtomicBool,
    pub stop: AtomicBool,
}

impl Control {
    pub fn new(interval_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            interval_ms: interval_ms.into(),
            wake_nvidia: false.into(),
            stop: false.into(),
        })
    }
}

struct Channel {
    key: String,
    label: String,
    kind: Kind,
    path: PathBuf,
    fault: Option<PathBuf>,
    scale: f64,
    limit: Option<f64>,
}

enum Owner {
    Cpu,
    Gpu(usize),
    Disk(usize),
    Other,
}

struct Chip {
    id: String,
    name: String,
    icon: &'static str,
    owner: Owner,
    channels: Vec<Channel>,
}

pub struct Sampler {
    root: Root,
    gpus: Vec<GpuInfo>,
    disks: Vec<DiskInfo>,
    helper: Arc<Client>,
    control: Arc<Control>,
    chips: Vec<Chip>,
    chips_at: Option<Instant>,
    last: Option<Instant>,
    counters: HashMap<String, f64>,
    cpu_times: Vec<(f64, f64)>,
}

fn translate(label: &str) -> String {
    if let Some(n) = label.strip_prefix("Core ") {
        return format!("Rdzeń {n}");
    }
    if let Some(n) = label.strip_prefix("Sensor ") {
        return format!("Czujnik {n}");
    }
    if let Some(n) = label.strip_prefix("Tccd") {
        return format!("Chiplet CCD {n}");
    }
    match label {
        "Package id 0" => "Cały procesor",
        "Package id 1" => "Cały procesor 2",
        "Tctl" => "Procesor (Tctl)",
        "Tdie" => "Struktura (Tdie)",
        "Composite" => "Temperatura",
        "edge" => "Temperatura układu",
        "junction" => "Najgorętszy punkt",
        "mem" => "Temperatura pamięci",
        "sclk" => "Zegar rdzenia",
        "mclk" => "Zegar pamięci",
        "PPT" => "Pobór mocy",
        "vddgfx" => "Napięcie rdzenia",
        "vddnb" => "Napięcie SoC",
        "pkg" => "Cały układ",
        "SYSTIN" => "Płyta główna",
        "CPUTIN" => "Gniazdo procesora",
        "3VSB" => "Czuwanie 3,3 V",
        l => return l.to_string(),
    }
    .into()
}

fn channels(dir: &Path) -> Vec<Channel> {
    list(dir)
        .into_iter()
        .filter_map(|p| {
            let f = file_name(&p);
            let (stem, suffix) = f.split_once('_')?;
            let split = stem.find(|c: char| c.is_ascii_digit())?;
            let (what, nr) = stem.split_at(split);
            let (kind, scale, noun) = match (what, suffix) {
                ("temp", "input") => (Kind::Temp, 1e-3, "Temperatura"),
                ("fan", "input") => (Kind::Fan, 1.0, "Wentylator"),
                ("in", "input") => (Kind::Volt, 1e-3, "Napięcie"),
                ("power", "average") => (Kind::Power, 1e-6, "Moc"),
                ("power", "input") if !dir.join(format!("{stem}_average")).exists() => {
                    (Kind::Power, 1e-6, "Moc")
                }
                ("curr", "input") => (Kind::Current, 1e-3, "Prąd"),
                ("freq", "input") => (Kind::Freq, 1e-6, "Częstotliwość"),
                ("humidity", "input") => (Kind::Humidity, 1e-3, "Wilgotność"),
                _ => return None,
            };
            let limit = ["crit", "max", "cap"]
                .iter()
                .find_map(|s| num::<f64>(dir.join(format!("{stem}_{s}"))))
                .map(|v| v * scale)
                .filter(|v| match kind {
                    Kind::Temp => *v > 20.0 && *v < 150.0,
                    Kind::Power => *v > 0.0,
                    _ => false,
                });
            Some(Channel {
                key: stem.to_string(),
                label: read(dir.join(format!("{stem}_label")))
                    .map(|l| translate(&l))
                    .unwrap_or_else(|| format!("{noun} {nr}")),
                kind,
                path: p,
                fault: Some(dir.join(format!("{stem}_fault"))).filter(|p| p.exists()),
                scale,
                limit,
            })
        })
        .collect()
}

fn chip_name(raw: &str) -> (String, &'static str) {
    let t = "sprzecior-sensors-symbolic";
    let board = || {
        (
            format!("Płyta główna ({})", raw.to_uppercase()),
            "sprzecior-board-symbolic",
        )
    };
    match raw {
        "coretemp" => ("Czujniki procesora Intel".into(), "sprzecior-cpu-symbolic"),
        "k10temp" | "zenpower" | "k8temp" => {
            ("Czujniki procesora AMD".into(), "sprzecior-cpu-symbolic")
        }
        "acpitz" => ("Strefa termiczna ACPI".into(), t),
        "spd5118" | "jc42" => ("Moduł pamięci RAM".into(), "sprzecior-board-symbolic"),
        "thinkpad" => ("ThinkPad".into(), t),
        "dell_smm" | "dell_ddv" => ("Dell".into(), t),
        n if n.starts_with("asus") => ("Płyta główna ASUS".into(), "sprzecior-board-symbolic"),
        n if ["nct", "it8", "w83", "f71", "sch5"]
            .iter()
            .any(|p| n.starts_with(p)) =>
        {
            board()
        }
        n if n.starts_with("iwlwifi") => ("Karta Wi-Fi Intel".into(), "network-wireless-symbolic"),
        n if n.starts_with("mt7") => ("Karta Wi-Fi MediaTek".into(), "network-wireless-symbolic"),
        n if n.starts_with("ath1") => ("Karta Wi-Fi Qualcomm".into(), "network-wireless-symbolic"),
        n if n.starts_with("rtw") => ("Karta Wi-Fi Realtek".into(), "network-wireless-symbolic"),
        n if n.starts_with("r8169") => ("Karta sieciowa Realtek".into(), "network-wired-symbolic"),
        n => (n.to_string(), t),
    }
}

impl Sampler {
    pub fn new(
        root: Root,
        gpus: Vec<GpuInfo>,
        disks: Vec<DiskInfo>,
        helper: Arc<Client>,
        control: Arc<Control>,
    ) -> Self {
        Self {
            root,
            gpus,
            disks,
            helper,
            control,
            chips: vec![],
            chips_at: None,
            last: None,
            counters: HashMap::new(),
            cpu_times: vec![],
        }
    }

    pub fn run(mut self, tx: async_channel::Sender<Sample>) {
        // Pierwszy odczyt tylko zeruje liczniki przyrostowe.
        self.sample();
        std::thread::sleep(Duration::from_millis(300));
        while !self.control.stop.load(Relaxed) {
            let start = Instant::now();
            if tx.send_blocking(self.sample()).is_err() {
                return;
            }
            let period = Duration::from_millis(self.control.interval_ms.load(Relaxed));
            std::thread::sleep(period.saturating_sub(start.elapsed()));
        }
    }

    /// Przyrost licznika na sekundę; `None` przy pierwszym odczycie lub przepełnieniu.
    fn rate(&mut self, key: &str, now: f64, dt: f64) -> Option<f64> {
        let prev = self.counters.insert(key.to_string(), now)?;
        (now >= prev && dt > 0.0).then(|| (now - prev) / dt)
    }

    fn scan_chips(&mut self) {
        let canon = |p: &Path| fs::canonicalize(p).ok();
        let gpus: Vec<_> = self.gpus.iter().map(|g| canon(&g.sysfs)).collect();
        let disks: Vec<_> = self
            .disks
            .iter()
            .map(|d| {
                let ctrl = d.dev.find('n').filter(|_| d.dev.starts_with("nvme"));
                match ctrl.and_then(|_| d.dev[4..].find('n')) {
                    Some(i) => canon(
                        &self
                            .root
                            .path(&format!("/sys/class/nvme/{}", &d.dev[..4 + i])),
                    ),
                    None => canon(&d.sysfs.join("device")),
                }
            })
            .collect();
        self.chips = self
            .root
            .list("/sys/class/hwmon")
            .into_iter()
            .filter_map(|p| {
                let raw = read(p.join("name"))?;
                // Bateria i zasilacz mają osobną, dokładniejszą grupę.
                if raw.starts_with("BAT") || raw.starts_with("AC") || raw.starts_with("ADP") {
                    return None;
                }
                let dev = canon(&p.join("device"));
                let at = |v: &[Option<PathBuf>]| {
                    dev.as_ref()
                        .and_then(|d| v.iter().position(|x| x.as_ref() == Some(d)))
                };
                let owner = if let Some(i) = at(&gpus) {
                    Owner::Gpu(i)
                } else if let Some(i) = at(&disks) {
                    Owner::Disk(i)
                } else if matches!(
                    &raw[..],
                    "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
                ) {
                    Owner::Cpu
                } else {
                    Owner::Other
                };
                let (name, icon) = chip_name(&raw);
                Some(Chip {
                    id: format!("hwmon.{}", file_name(&p)),
                    name,
                    icon,
                    owner,
                    channels: channels(&p),
                })
            })
            .filter(|c| !c.channels.is_empty())
            .collect();
        // Dwa jednakowe moduły RAM potrzebują rozróżnialnych nazw.
        let mut seen: HashMap<String, u32> = HashMap::new();
        for c in &mut self.chips {
            let n = seen.entry(c.name.clone()).or_default();
            *n += 1;
            if *n > 1 {
                c.name = format!("{} ({n})", c.name);
            }
        }
    }

    fn read_chip(chip: &Chip, prefix: &str) -> Vec<Reading> {
        chip.channels
            .iter()
            .filter_map(|c| {
                if c.fault.as_ref().is_some_and(|f| num::<u8>(f) == Some(1)) {
                    return None;
                }
                let v = num::<f64>(&c.path)? * c.scale;
                // Niepodłączone czujniki zwracają wartości skrajne.
                if c.kind == Kind::Temp && !(-30.0..125.5).contains(&v) {
                    return None;
                }
                Some(Reading {
                    id: format!("{prefix}.{}", c.key),
                    label: c.label.clone(),
                    kind: c.kind,
                    value: v,
                    limit: c.limit,
                })
            })
            .collect()
    }

    pub fn sample(&mut self) -> Sample {
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map(|l| (now - l).as_secs_f64())
            .unwrap_or(0.0);
        if self
            .chips_at
            .is_none_or(|t| now - t > Duration::from_secs(30))
        {
            self.scan_chips();
            self.chips_at = Some(now);
        }

        let mut groups = Vec::new();
        let mut hw_other = Vec::new();
        let mut hw_gpu: HashMap<usize, Vec<Reading>> = HashMap::new();
        let mut hw_disk: HashMap<usize, Vec<Reading>> = HashMap::new();
        let mut cpu_temp: Option<(f64, Option<f64>)> = None;
        for c in &self.chips {
            match c.owner {
                Owner::Gpu(i) => hw_gpu
                    .entry(i)
                    .or_default()
                    .extend(Self::read_chip(c, &format!("gpu{i}"))),
                Owner::Disk(i) => hw_disk
                    .entry(i)
                    .or_default()
                    .extend(Self::read_chip(c, &format!("disk.{}", self.disks[i].dev))),
                Owner::Cpu | Owner::Other => {
                    let r = Self::read_chip(c, &c.id);
                    if matches!(c.owner, Owner::Cpu) && cpu_temp.is_none() {
                        cpu_temp = r
                            .iter()
                            .find(|x| x.kind == Kind::Temp)
                            .map(|x| (x.value, x.limit));
                    }
                    let idle_usbc = c.name.starts_with("ucsi") && r.iter().all(|x| x.value == 0.0);
                    if !r.is_empty() && !idle_usbc {
                        hw_other.push(Group {
                            id: c.id.clone(),
                            name: c.name.clone(),
                            icon: c.icon,
                            readings: r,
                        });
                    }
                }
            }
        }
        // Bez sterownika procesora zostaje strefa ACPI.
        let cpu_temp = cpu_temp.or_else(|| {
            let g = hw_other.iter().find(|g| g.name.contains("ACPI"))?;
            g.readings.first().map(|r| (r.value, r.limit))
        });

        groups.extend(self.cpu(dt, cpu_temp));
        groups.push(self.memory());
        for i in 0..self.gpus.len() {
            let hw = hw_gpu.remove(&i).unwrap_or_default();
            groups.extend(self.gpu(i, hw, dt));
        }
        groups.extend(hw_other);
        for i in 0..self.disks.len() {
            let hw = hw_disk.remove(&i).unwrap_or_default();
            groups.push(self.disk(i, hw, dt));
        }
        groups.extend(self.network(dt));
        groups.extend(self.batteries());

        let mut values: HashMap<String, f64> = groups
            .iter()
            .flat_map(|g| &g.readings)
            .map(|r| (r.id.clone(), r.value))
            .collect();
        for (total, prefix, suffix) in [
            ("disk.read", "disk.", ".read"),
            ("disk.write", "disk.", ".write"),
            ("net.rx", "net.", ".rx"),
            ("net.tx", "net.", ".tx"),
        ] {
            let sum: f64 = values
                .iter()
                .filter(|(k, _)| k.starts_with(prefix) && k.ends_with(suffix))
                .map(|(_, v)| *v)
                .sum();
            values.insert(total.into(), sum);
        }
        values.insert(
            "disk.total".into(),
            values["disk.read"] + values["disk.write"],
        );
        values.insert("net.total".into(), values["net.rx"] + values["net.tx"]);
        Sample { groups, values }
    }

    fn cpu(&mut self, dt: f64, temp: Option<(f64, Option<f64>)>) -> Vec<Group> {
        let r = |id: String, label: String, kind, value| Reading {
            id,
            label,
            kind,
            value,
            limit: None,
        };
        let stat = self.root.read("/proc/stat").unwrap_or_default();
        let mut times = Vec::new();
        let mut names = Vec::new();
        for l in stat.lines().take_while(|l| l.starts_with("cpu")) {
            let mut it = l.split_whitespace();
            names.push(
                it.next()
                    .unwrap_or("")
                    .trim_start_matches("cpu")
                    .to_string(),
            );
            // Czas gości jest już wliczony w „user”, stąd tylko 8 pól.
            let v: Vec<f64> = it.take(8).filter_map(|x| x.parse().ok()).collect();
            let idle = v.get(3).unwrap_or(&0.0) + v.get(4).unwrap_or(&0.0);
            times.push((v.iter().sum::<f64>(), idle));
        }
        let load = |i: usize| -> f64 {
            match self.cpu_times.get(i) {
                Some(p) if self.cpu_times.len() == times.len() && times[i].0 > p.0 => {
                    let total = times[i].0 - p.0;
                    ((1.0 - (times[i].1 - p.1) / total) * 100.0).clamp(0.0, 100.0)
                }
                _ => 0.0,
            }
        };
        let loads: Vec<f64> = (0..times.len()).map(load).collect();
        self.cpu_times = times;

        let mut freqs: Vec<(usize, f64)> = Vec::new();
        for n in names.iter().skip(1).filter_map(|n| n.parse::<usize>().ok()) {
            let p = format!("/sys/devices/system/cpu/cpu{n}/cpufreq/scaling_cur_freq");
            if let Some(k) = self.root.num::<f64>(&p) {
                freqs.push((n, k / 1000.0));
            }
        }
        if freqs.is_empty() {
            let text = self.root.read("/proc/cpuinfo").unwrap_or_default();
            freqs = text
                .lines()
                .filter(|l| l.starts_with("cpu MHz"))
                .filter_map(|l| l.split(':').nth(1)?.trim().parse().ok())
                .enumerate()
                .collect();
        }

        let mut main = vec![r(
            "cpu.load".into(),
            "Obciążenie".into(),
            Kind::Percent,
            loads.first().copied().unwrap_or(0.0),
        )];
        if let Some((t, limit)) = temp {
            main.push(Reading {
                limit,
                ..r("cpu.temp".into(), "Temperatura".into(), Kind::Temp, t)
            });
        }
        if let Some(m) = freqs.iter().map(|f| f.1).reduce(f64::max) {
            main.push(r(
                "cpu.freq".into(),
                "Najszybszy rdzeń".into(),
                Kind::Freq,
                m,
            ));
            let avg = freqs.iter().map(|f| f.1).sum::<f64>() / freqs.len() as f64;
            main.push(r(
                "cpu.freq.avg".into(),
                "Średnie taktowanie".into(),
                Kind::Freq,
                avg,
            ));
        }
        for (id, label, w) in self.rapl(dt) {
            main.push(r(id, label, Kind::Power, w));
        }
        let mut threads = Vec::new();
        for (n, l) in names.iter().zip(&loads).skip(1) {
            threads.push(r(
                format!("cpu.load.{n}"),
                format!("Wątek {n}: obciążenie"),
                Kind::Percent,
                *l,
            ));
        }
        for (n, f) in freqs {
            threads.push(r(
                format!("cpu.freq.{n}"),
                format!("Wątek {n}: taktowanie"),
                Kind::Freq,
                f,
            ));
        }
        let icon = "sprzecior-cpu-symbolic";
        vec![
            Group {
                id: "cpu".into(),
                name: "Procesor".into(),
                icon,
                readings: main,
            },
            Group {
                id: "cpu.threads".into(),
                name: "Wątki procesora".into(),
                icon,
                readings: threads,
            },
        ]
    }

    /// Pobór mocy z liczników energii RAPL (Intel i AMD Zen).
    fn rapl(&mut self, dt: f64) -> Vec<(String, String, f64)> {
        let zones: Vec<PathBuf> = self
            .root
            .list("/sys/class/powercap")
            .into_iter()
            .filter(|p| file_name(p).starts_with("intel-rapl:"))
            .collect();
        if zones.is_empty() {
            return vec![];
        }
        let direct: Vec<(String, f64)> = zones
            .iter()
            .filter_map(|z| Some((file_name(z), num::<f64>(z.join("energy_uj"))?)))
            .collect();
        let energy = if direct.is_empty() {
            self.helper
                .try_request(&Request::Rapl)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        } else {
            direct
        };
        let mut out = Vec::new();
        for (zone, uj) in energy {
            let Some(w) = self.rate(&zone, uj, dt).map(|x| x / 1e6) else {
                continue;
            };
            let name = self
                .root
                .read(&format!("/sys/class/powercap/{zone}/name"))
                .unwrap_or_default();
            let (id, label) = match name.as_str() {
                "package-0" => ("cpu.power".to_string(), "Pobór mocy procesora".to_string()),
                "core" => ("cpu.power.core".into(), "Pobór mocy rdzeni".into()),
                "uncore" => ("cpu.power.uncore".into(), "Pobór mocy grafiki".into()),
                "dram" => ("cpu.power.dram".into(), "Pobór mocy pamięci RAM".into()),
                "psys" => ("cpu.power.psys".into(), "Pobór mocy platformy".into()),
                n => (format!("cpu.power.{zone}"), format!("Pobór mocy ({n})")),
            };
            out.push((id, label, w));
        }
        out
    }

    fn memory(&self) -> Group {
        let m = memory::meminfo(&self.root);
        let g = |k: &str| m.get(k).copied().unwrap_or(0) as f64;
        let total = g("MemTotal").max(1.0);
        let used = total - g("MemAvailable");
        let mut readings = vec![
            Reading {
                id: "mem.used".into(),
                label: "Zajęta pamięć RAM".into(),
                kind: Kind::Bytes,
                value: used,
                limit: None,
            },
            Reading {
                id: "mem.percent".into(),
                label: "Użycie pamięci RAM".into(),
                kind: Kind::Percent,
                value: used / total * 100.0,
                limit: Some(95.0),
            },
        ];
        if g("SwapTotal") > 0.0 {
            readings.push(Reading {
                id: "mem.swap".into(),
                label: "Zajęta pamięć wymiany".into(),
                kind: Kind::Bytes,
                value: g("SwapTotal") - g("SwapFree"),
                limit: None,
            });
        }
        Group {
            id: "mem".into(),
            name: "Pamięć operacyjna".into(),
            icon: "sprzecior-board-symbolic",
            readings,
        }
    }

    fn gpu(&mut self, i: usize, hw: Vec<Reading>, dt: f64) -> Option<Group> {
        let g = self.gpus[i].clone();
        let mut out: Vec<Reading> = Vec::new();
        let mut push = |id: &str, label: &str, kind, v: Option<f64>, limit| {
            if let Some(value) = v {
                out.push(Reading {
                    id: format!("gpu{i}.{id}"),
                    label: label.into(),
                    kind,
                    value,
                    limit,
                });
            }
        };
        match g.vendor {
            gpu::Vendor::Amd => {
                let f = |n: &str| num::<f64>(g.sysfs.join(n));
                push(
                    "load",
                    "Obciążenie",
                    Kind::Percent,
                    f("gpu_busy_percent"),
                    None,
                );
                push(
                    "mem_load",
                    "Obciążenie kontrolera pamięci",
                    Kind::Percent,
                    f("mem_busy_percent"),
                    None,
                );
                push(
                    "vram",
                    "Zajęta pamięć VRAM",
                    Kind::Bytes,
                    f("mem_info_vram_used"),
                    None,
                );
            }
            gpu::Vendor::Nvidia if g.driver.as_deref() == Some("nvidia") => {
                let state = |n: &str| read(g.sysfs.join("power").join(n));
                let may_sleep = state("control").as_deref() == Some("auto");
                let asleep = state("runtime_status").as_deref() == Some("suspended");
                let wanted = self.control.wake_nvidia.load(Relaxed);
                if !asleep && (!may_sleep || wanted) {
                    if let Some(l) = nvidia::live(&g.pci) {
                        push("load", "Obciążenie", Kind::Percent, l.load, None);
                        push(
                            "temp1",
                            "Temperatura układu",
                            Kind::Temp,
                            l.temp,
                            Some(90.0),
                        );
                        push("freq1", "Zegar rdzenia", Kind::Freq, l.core, None);
                        push("freq2", "Zegar pamięci", Kind::Freq, l.mem, None);
                        push("power1", "Pobór mocy", Kind::Power, l.power, l.power_limit);
                        push("fan_pct", "Wentylatory", Kind::Percent, l.fan, None);
                        push(
                            "mem_load",
                            "Obciążenie kontrolera pamięci",
                            Kind::Percent,
                            l.mem_load,
                            None,
                        );
                        push("vram", "Zajęta pamięć VRAM", Kind::Bytes, l.vram_used, None);
                    }
                }
            }
            gpu::Vendor::Intel => {
                let base = g
                    .card
                    .as_ref()
                    .map(|c| self.root.path(&format!("/sys/class/drm/{c}")));
                if let Some(b) = base {
                    let first = |l: &[PathBuf]| l.iter().find_map(num::<f64>);
                    // Czas spoza uśpienia RC6 przybliża obciążenie układu.
                    let idle = first(&[
                        b.join("gt/gt0/rc6_residency_ms"),
                        b.join("power/rc6_residency_ms"),
                        g.sysfs.join("tile0/gt0/gtidle/idle_residency_ms"),
                    ]);
                    let load = idle
                        .and_then(|ms| {
                            let key = format!("gpu{i}.rc6");
                            let prev = self.counters.insert(key, ms)?;
                            (dt > 0.0 && ms >= prev).then(|| (ms - prev) / 1000.0 / dt)
                        })
                        .map(|x| ((1.0 - x) * 100.0).clamp(0.0, 100.0));
                    push(
                        "load",
                        "Aktywność (czas poza RC6)",
                        Kind::Percent,
                        load,
                        None,
                    );
                    let freq = first(&[
                        b.join("gt_act_freq_mhz"),
                        b.join("gt/gt0/rps_act_freq_mhz"),
                        g.sysfs.join("tile0/gt0/freq0/act_freq"),
                    ]);
                    push("freq1", "Zegar rdzenia", Kind::Freq, freq, None);
                }
            }
            _ => {}
        }
        out.extend(hw);
        (!out.is_empty()).then(|| Group {
            id: format!("gpu{i}"),
            name: format!("{} {}", g.vendor_name, g.name),
            icon: "sprzecior-gpu-symbolic",
            readings: out,
        })
    }

    fn disk(&mut self, i: usize, hw: Vec<Reading>, dt: f64) -> Group {
        let (dev, model, icon, sysfs) = {
            let d = &self.disks[i];
            (
                d.dev.clone(),
                d.model.clone(),
                d.kind.icon(),
                d.sysfs.clone(),
            )
        };
        let mut readings: Vec<Reading> = hw;
        // Pierwszy czujnik to temperatura całego dysku.
        if let Some(t) = readings.iter_mut().find(|r| r.kind == Kind::Temp) {
            t.id = format!("disk.{dev}.temp");
            t.label = "Temperatura".into();
        }
        let s: Vec<f64> = read(sysfs.join("stat"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if s.len() >= 10 {
            for (key, label, kind, v) in [
                ("read", "Odczyt", Kind::Rate, s[2] * 512.0),
                ("write", "Zapis", Kind::Rate, s[6] * 512.0),
                ("busy", "Aktywność", Kind::Percent, s[9] / 10.0),
            ] {
                let id = format!("disk.{dev}.{key}");
                let v = self.rate(&id, v, dt).unwrap_or(0.0);
                readings.push(Reading {
                    id,
                    label: label.into(),
                    kind,
                    value: if kind == Kind::Percent {
                        v.min(100.0)
                    } else {
                        v
                    },
                    limit: None,
                });
            }
        }
        Group {
            id: format!("disk.{dev}"),
            name: format!("{model} ({dev})"),
            icon,
            readings,
        }
    }

    fn network(&mut self, dt: f64) -> Vec<Group> {
        let mut out = Vec::new();
        for p in self.root.list("/sys/class/net") {
            if !p.join("device").exists() {
                continue;
            }
            let n = file_name(&p);
            let mut readings = Vec::new();
            for (key, file, label) in [
                ("rx", "rx_bytes", "Pobieranie"),
                ("tx", "tx_bytes", "Wysyłanie"),
            ] {
                let Some(v) = num::<f64>(p.join("statistics").join(file)) else {
                    continue;
                };
                let id = format!("net.{n}.{key}");
                let value = self.rate(&id, v, dt).unwrap_or(0.0);
                readings.push(Reading {
                    id,
                    label: label.into(),
                    kind: Kind::Rate,
                    value,
                    limit: None,
                });
            }
            let up = read(p.join("operstate")).as_deref() == Some("up");
            if up && !readings.is_empty() {
                let wifi = p.join("wireless").exists() || p.join("phy80211").exists();
                out.push(Group {
                    id: format!("net.{n}"),
                    name: format!("{} ({n})", if wifi { "Wi-Fi" } else { "Sieć przewodowa" }),
                    icon: if wifi {
                        "network-wireless-symbolic"
                    } else {
                        "network-wired-symbolic"
                    },
                    readings,
                });
            }
        }
        out
    }

    fn batteries(&self) -> Vec<Group> {
        self.root
            .list("/sys/class/power_supply")
            .into_iter()
            .filter(|p| read(p.join("type")).as_deref() == Some("Battery"))
            // Baterie myszy i padów mają zakres „Device”.
            .filter_map(|p| {
                let n = file_name(&p);
                let f = |k: &str| num::<f64>(p.join(k)).map(|v| v / 1e6);
                let volt = f("voltage_now");
                let watt = f("power_now").or_else(|| Some(f("current_now")? * volt?));
                let mut readings = Vec::new();
                for (key, label, kind, v) in [
                    (
                        "charge",
                        "Poziom naładowania",
                        Kind::Percent,
                        num(p.join("capacity")),
                    ),
                    ("power", "Moc", Kind::Power, watt.map(f64::abs)),
                    ("volt", "Napięcie", Kind::Volt, volt),
                    (
                        "health",
                        "Kondycja",
                        Kind::Percent,
                        devices::battery(&p).health(),
                    ),
                ] {
                    if let Some(value) = v {
                        readings.push(Reading {
                            id: format!("bat.{n}.{key}"),
                            label: label.into(),
                            kind,
                            value,
                            limit: None,
                        });
                    }
                }
                (!readings.is_empty()).then(|| Group {
                    id: format!("bat.{n}"),
                    name: format!(
                        "Bateria {}",
                        read(p.join("model_name")).unwrap_or_else(|| n.clone())
                    ),
                    icon: "battery-symbolic",
                    readings,
                })
            })
            .collect()
    }
}
