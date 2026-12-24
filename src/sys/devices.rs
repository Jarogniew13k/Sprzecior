//! Lista urządzeń w stylu menedżera urządzeń: PCI, USB, dyski, wejście, zasilanie…

use super::{cpu::CpuInfo, edid::Edid, gpu::GpuInfo, storage::DiskInfo, *};
use std::collections::{BTreeSet, HashMap};

/// Odpowiednik kategorii z menedżera urządzeń Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Accelerator,
    Battery,
    Bluetooth,
    Audio,
    Display,
    Network,
    UsbController,
    StorageController,
    Monitor,
    Mouse,
    Camera,
    Keyboard,
    Cpu,
    Disk,
    Ports,
    Printer,
    Security,
    Hid,
    System,
    Usb,
    Other,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Accelerator => "Akceleratory AI",
            Self::Battery => "Baterie i zasilanie",
            Self::Bluetooth => "Bluetooth",
            Self::Audio => "Dźwięk",
            Self::Display => "Karty graficzne",
            Self::Network => "Karty sieciowe",
            Self::UsbController => "Kontrolery i koncentratory USB",
            Self::StorageController => "Kontrolery pamięci masowej",
            Self::Monitor => "Monitory",
            Self::Mouse => "Myszy i touchpady",
            Self::Camera => "Kamery",
            Self::Keyboard => "Klawiatury",
            Self::Cpu => "Procesory",
            Self::Disk => "Stacje dysków",
            Self::Ports => "Porty i komunikacja",
            Self::Printer => "Drukarki",
            Self::Security => "Urządzenia zabezpieczające",
            Self::Hid => "Inne urządzenia wejściowe",
            Self::System => "Urządzenia systemowe",
            Self::Usb => "Pozostałe urządzenia USB",
            Self::Other => "Inne urządzenia",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Accelerator | Self::Cpu => "sprzecior-cpu-symbolic",
            Self::Battery => "battery-symbolic",
            Self::Bluetooth => "bluetooth-symbolic",
            Self::Audio => "audio-card-symbolic",
            Self::Display => "sprzecior-gpu-symbolic",
            Self::Network => "network-wired-symbolic",
            Self::UsbController | Self::Usb => "media-removable-symbolic",
            Self::StorageController => "drive-multidisk-symbolic",
            Self::Monitor => "video-display-symbolic",
            Self::Mouse => "input-mouse-symbolic",
            Self::Camera => "camera-web-symbolic",
            Self::Keyboard => "input-keyboard-symbolic",
            Self::Disk => "drive-harddisk-symbolic",
            Self::Ports => "modem-symbolic",
            Self::Printer => "printer-symbolic",
            Self::Security => "auth-smartcard-symbolic",
            Self::Hid => "input-gaming-symbolic",
            Self::System => "computer-symbolic",
            Self::Other => "dialog-question-symbolic",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Ok,
    /// Brak sterownika, a urządzenie go potrzebuje.
    NoDriver,
    /// Brak sterownika, ale w tej klasie to normalne.
    Passive,
    Disabled,
}

impl Status {
    pub fn is_problem(self) -> bool {
        matches!(self, Self::NoDriver | Self::Disabled)
    }
}

/// Czy i jak urządzenie da się wyłączyć.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Toggle {
    Pci(String),
    Usb(String),
    Blocked(&'static str),
    None,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub vendor: String,
    pub category: Category,
    pub status: Status,
    pub bus: &'static str,
    pub address: String,
    pub sysfs: PathBuf,
    pub drivers: Vec<String>,
    pub modules: Vec<String>,
    pub hw_id: Option<String>,
    pub modalias: Option<String>,
    pub props: Vec<(&'static str, String)>,
    pub resources: Vec<(&'static str, String)>,
    pub parent: Option<usize>,
    pub hidden: bool,
    pub toggle: Toggle,
}

impl Device {
    fn new(name: impl Into<String>, category: Category, bus: &'static str, sysfs: PathBuf) -> Self {
        Self {
            name: name.into(),
            vendor: String::new(),
            category,
            status: Status::Ok,
            bus,
            address: String::new(),
            sysfs,
            drivers: vec![],
            modules: vec![],
            hw_id: None,
            modalias: None,
            props: vec![],
            resources: vec![],
            parent: None,
            hidden: false,
            toggle: Toggle::None,
        }
    }

    pub fn matches(&self, q: &str) -> bool {
        let q = q.to_lowercase();
        let hay = [
            &self.name,
            &self.vendor,
            &self.address,
            self.hw_id.as_ref().unwrap_or(&String::new()),
            &self.drivers.join(" "),
            self.category.label(),
        ]
        .join(" ")
        .to_lowercase();
        q.split_whitespace().all(|w| hay.contains(w))
    }

    /// Nazwa, pod którą jądro wymienia urządzenie w dzienniku.
    pub fn log_id(&self) -> String {
        file_name(&self.sysfs)
    }
}

fn pci_category(class: u32) -> Category {
    match class >> 8 {
        0x0C03 | 0x0C0A => Category::UsbController,
        0x0D11 => Category::Bluetooth,
        c => match c >> 8 {
            0x01 => Category::StorageController,
            0x02 | 0x0D => Category::Network,
            0x03 => Category::Display,
            0x04 if c == 0x0400 || c == 0x0480 => Category::Camera,
            0x04 => Category::Audio,
            0x05 | 0x06 | 0x08 | 0x0B | 0x0C | 0x11 | 0x13 => Category::System,
            0x07 => Category::Ports,
            0x09 => Category::Hid,
            0x10 => Category::Security,
            0x12 => Category::Accelerator,
            _ => Category::Other,
        },
    }
}

/// Nazwa ogólna dla układów, których nie ma jeszcze w `pci.ids`.
fn class_name(class: u32) -> Option<&'static str> {
    Some(match class >> 8 {
        0x0600 => "Mostek hosta",
        0x0601 => "Mostek ISA",
        0x0604 => "Mostek PCI Express",
        0x0106 => "Kontroler SATA",
        0x0108 => "Kontroler NVMe",
        0x0200 => "Karta sieciowa",
        0x0280 => "Karta sieci bezprzewodowej",
        0x0403 => "Kontroler dźwięku HD Audio",
        0x0500 | 0x0580 => "Kontroler pamięci",
        0x0780 => "Kontroler komunikacji",
        0x0806 => "IOMMU",
        0x0C03 => "Kontroler USB",
        0x0C05 => "Kontroler SMBus",
        0x1200 => "Akcelerator obliczeń",
        _ => return None,
    })
}

/// Klasy, w których brak sterownika to realny problem dla użytkownika.
fn needs_driver(class: u32) -> bool {
    matches!(class >> 16, 0x01..=0x04 | 0x0D | 0x12) || class >> 8 == 0x0C03
}

fn resources(p: &Path) -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    for l in read(p.join("resource")).unwrap_or_default().lines() {
        let n: Vec<u64> = l
            .split_whitespace()
            .filter_map(|x| u64::from_str_radix(x.trim_start_matches("0x"), 16).ok())
            .collect();
        let [a, b, flags] = n[..] else { continue };
        if b <= a {
            continue;
        }
        if flags & 0x100 != 0 {
            v.push(("Zakres we/wy", format!("0x{a:04X}–0x{b:04X}")));
        } else {
            let size = crate::fmt::bytes_bin(b - a + 1);
            v.push(("Zakres pamięci", format!("0x{a:X}–0x{b:X} ({size})")));
        }
    }
    let msi = list(p.join("msi_irqs"));
    if !msi.is_empty() {
        let first = file_name(&msi[0]);
        let last = file_name(&msi[msi.len() - 1]);
        v.push((
            "Przerwania MSI",
            if first == last {
                first
            } else {
                format!("{first}–{last} ({})", msi.len())
            },
        ));
    } else if let Some(i) = num::<u32>(p.join("irq")).filter(|i| *i > 0) {
        v.push(("Przerwanie (IRQ)", i.to_string()));
    }
    v
}

fn module_of(driver_link: &Path) -> Option<String> {
    link_name(driver_link.join("module"))
}

fn pci(root: &Root, gpus: &[GpuInfo], out: &mut Vec<Device>) {
    let db = ids::pci();
    for p in root.list("/sys/bus/pci/devices") {
        let id = |f: &str| hex(p.join(f)).unwrap_or(0) as u16;
        let (v, d, sv, sd) = (
            id("vendor"),
            id("device"),
            id("subsystem_vendor"),
            id("subsystem_device"),
        );
        let class = hex(p.join("class")).unwrap_or(0);
        let addr = file_name(&p);
        let category = pci_category(class);
        let gpu = gpus.iter().find(|g| g.pci == addr);
        let name = match (gpu, db.device(v, d)) {
            (Some(g), _) => format!("{} {}", g.vendor_name, g.name),
            // Poza kartami graficznymi w nawiasie stoi nazwa kodowa układu.
            (_, Some(n)) => gpu::split_name(n).0.unwrap_or_else(|| n.to_string()),
            _ => class_name(class)
                .map(str::to_string)
                .unwrap_or_else(|| format!("Urządzenie PCI {v:04X}:{d:04X}")),
        };
        let mut x = Device::new(name, category, "PCI", p.clone());
        x.vendor = db
            .vendor(v)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{v:04X}"));
        x.hw_id = Some(format!(
            "PCI\\VEN_{v:04X}&DEV_{d:04X}&SUBSYS_{sd:04X}{sv:04X}&REV_{:02X}",
            hex(p.join("revision")).unwrap_or(0)
        ));
        x.modalias = read(p.join("modalias"));
        x.drivers.extend(link_name(p.join("driver")));
        x.modules.extend(module_of(&p.join("driver")));
        x.status = match (x.drivers.is_empty(), needs_driver(class)) {
            (false, _) => Status::Ok,
            (_, true) => Status::NoDriver,
            _ => Status::Passive,
        };
        x.props.push(("Klasa PCI", format!("{class:06X}")));
        if sv != 0 && sv != 0xFFFF {
            let s = db
                .subsystem(v, d, sv, sd)
                .or_else(|| db.vendor(sv))
                .unwrap_or("nieznany");
            x.props.push(("Podsystem", s.to_string()));
        }
        if let Some(l) = gpu::link(&p, "current").text() {
            let max = gpu::link(&p, "max").text().unwrap_or_else(|| l.clone());
            x.props.push((
                "Łącze",
                if max == l {
                    l
                } else {
                    format!("{l} (maks. {max})")
                },
            ));
        }
        let nets: Vec<String> = list(p.join("net")).iter().map(file_name).collect();
        if !nets.is_empty() {
            x.props.push(("Interfejs", nets.join(", ")));
        }
        if let Some(s) = read(p.join("power/runtime_status")) {
            let s = match s.as_str() {
                "active" => "Aktywne".into(),
                "suspended" => "Uśpione".into(),
                _ => s,
            };
            x.props.push(("Stan zasilania", s));
        }
        if let Some(g) = link_name(p.join("iommu_group")) {
            x.resources.push(("Grupa IOMMU", g));
        }
        x.resources.extend(resources(&p));
        x.toggle = pci_toggle(class, &addr);
        x.address = addr;
        out.push(x);
    }
}

/// Wyłączanie dopuszczamy tylko tam, gdzie nie odetnie to dysku, ekranu
/// ani całej magistrali. Tę samą regułę egzekwuje pomocnik z uprawnieniami.
pub fn pci_toggle(class: u32, addr: &str) -> Toggle {
    match class >> 16 {
        0x02 | 0x04 | 0x07 | 0x0D | 0x10 | 0x11 | 0x12 => Toggle::Pci(addr.to_string()),
        0x01 => Toggle::Blocked("Kontrolera dysków nie można wyłączyć z działającego systemu."),
        0x03 => Toggle::Blocked("Wyłączenie karty graficznej przerwałoby sesję graficzną."),
        0x0C => Toggle::Blocked("Wyłączenie kontrolera odcięłoby klawiaturę i mysz."),
        _ => Toggle::Blocked("To urządzenie jest niezbędne do działania systemu."),
    }
}

pub fn usb_toggle(dev: &Path, name: &str) -> Toggle {
    let class = hex(dev.join("bDeviceClass")).unwrap_or(0);
    let ifaces = usb_interfaces(dev);
    let has = |c: u32| {
        ifaces
            .iter()
            .any(|i| hex(i.join("bInterfaceClass")) == Some(c))
    };
    if class == 9 || has(9) {
        Toggle::Blocked("Wyłączenie koncentratora odcięłoby wszystko, co jest do niego podłączone.")
    } else if has(8) {
        Toggle::Blocked("Nośnik danych odłącz przez „Wysuń” w menedżerze plików.")
    } else if has(3) {
        Toggle::Blocked("Wyłączenie klawiatury lub myszy mogłoby odciąć sterowanie komputerem.")
    } else {
        Toggle::Usb(name.to_string())
    }
}

fn usb_interfaces(p: &Path) -> Vec<PathBuf> {
    let n = file_name(p);
    list(p)
        .into_iter()
        .filter(|c| {
            file_name(c)
                .strip_prefix(&n)
                .is_some_and(|r| r.starts_with(':'))
        })
        .collect()
}

fn usb(root: &Root, out: &mut Vec<Device>) {
    let db = ids::usb();
    for p in root.list("/sys/bus/usb/devices") {
        let addr = file_name(&p);
        if addr.contains(':') || !p.join("idVendor").exists() {
            continue;
        }
        let (v, d) = (
            hex(p.join("idVendor")).unwrap_or(0) as u16,
            hex(p.join("idProduct")).unwrap_or(0) as u16,
        );
        let class = hex(p.join("bDeviceClass")).unwrap_or(0);
        let ifaces = usb_interfaces(&p);
        let ic: Vec<(u32, u32, u32)> = ifaces
            .iter()
            .map(|i| {
                let g = |f: &str| hex(i.join(f)).unwrap_or(0);
                (
                    g("bInterfaceClass"),
                    g("bInterfaceSubClass"),
                    g("bInterfaceProtocol"),
                )
            })
            .collect();
        let has = |c: u32| ic.iter().any(|i| i.0 == c);
        let nets: Vec<String> = ifaces
            .iter()
            .flat_map(|i| list(i.join("net")))
            .map(file_name)
            .collect();
        let category = if class == 9 || has(9) {
            Category::UsbController
        } else if ic.contains(&(0xE0, 1, 1)) {
            Category::Bluetooth
        } else if !nets.is_empty() || ic.iter().any(|i| i.0 == 2 && i.1 != 2) {
            Category::Network
        } else if has(0x0E) {
            Category::Camera
        } else if has(1) {
            Category::Audio
        } else if has(7) {
            Category::Printer
        } else if has(8) {
            Category::StorageController
        } else if ic.iter().any(|i| i.0 == 3 && i.2 == 1) {
            Category::Keyboard
        } else if ic.iter().any(|i| i.0 == 3 && i.2 == 2) {
            Category::Mouse
        } else if has(3) {
            Category::Hid
        } else if has(0x0B) {
            Category::Security
        } else if has(2) {
            Category::Ports
        } else {
            Category::Usb
        };
        let bus_hub = addr.starts_with("usb");
        let name = if bus_hub {
            let ver = read(p.join("version")).unwrap_or_default();
            format!("Główny koncentrator USB {}", ver.trim())
        } else {
            read(p.join("product"))
                .or_else(|| db.device(v, d).map(str::to_string))
                .unwrap_or_else(|| {
                    if category == Category::UsbController {
                        "Koncentrator USB".into()
                    } else {
                        format!("Urządzenie USB {v:04X}:{d:04X}")
                    }
                })
        };
        let mut x = Device::new(name, category, "USB", p.clone());
        x.vendor = db
            .vendor(v)
            .map(str::to_string)
            .or_else(|| read(p.join("manufacturer")))
            .unwrap_or_else(|| format!("{v:04X}"));
        x.hw_id = Some(format!(
            "USB\\VID_{v:04X}&PID_{d:04X}&REV_{}",
            read(p.join("bcdDevice")).unwrap_or_default()
        ));
        x.modalias = ifaces.first().and_then(|i| read(i.join("modalias")));
        let mut seen = BTreeSet::new();
        for i in &ifaces {
            if let Some(d) = link_name(i.join("driver")) {
                if seen.insert(d.clone()) {
                    x.modules.extend(module_of(&i.join("driver")));
                    x.drivers.push(d);
                }
            }
        }
        x.status = if read(p.join("authorized")).as_deref() == Some("0") {
            Status::Disabled
        } else if !x.drivers.is_empty() || ifaces.is_empty() {
            Status::Ok
        } else if [1, 2, 3, 7, 8, 0x0E, 0xE0].iter().any(|c| has(*c)) {
            Status::NoDriver
        } else {
            Status::Passive
        };
        if let Some(s) = num::<f64>(p.join("speed")) {
            let ver = read(p.join("version")).unwrap_or_default();
            let speed = if s >= 1000.0 {
                format!("{} Gb/s", crate::fmt::num(s / 1000.0, 0))
            } else {
                format!("{} Mb/s", crate::fmt::num(s, if s < 10.0 { 1 } else { 0 }))
            };
            x.props
                .push(("Prędkość", format!("{speed} (USB {})", ver.trim())));
        }
        if let Some(s) = read(p.join("bMaxPower")).filter(|s| s != "0mA") {
            x.props.push(("Maks. pobór prądu", s.replace("mA", " mA")));
        }
        if !nets.is_empty() {
            x.props.push(("Interfejs", nets.join(", ")));
        }
        if let Some(s) = read(p.join("serial")).filter(|_| !bus_hub) {
            x.props.push(("Numer seryjny", s));
        }
        x.toggle = usb_toggle(&p, &addr);
        x.address = addr;
        out.push(x);
    }
}

/// Bit w masce możliwości wejścia (słowa 64-bitowe, najstarsze pierwsze).
fn has_bit(mask: &str, bit: usize) -> bool {
    mask.split_whitespace()
        .rev()
        .nth(bit / 64)
        .and_then(|w| u64::from_str_radix(w, 16).ok())
        .is_some_and(|w| w >> (bit % 64) & 1 == 1)
}

fn input(root: &Root, out: &mut Vec<Device>) {
    for p in root.list("/sys/class/input") {
        if !file_name(&p).starts_with("input") {
            continue;
        }
        let Some(name) = read(p.join("name")) else {
            continue;
        };
        let cap = |c: &str| read(p.join("capabilities").join(c)).unwrap_or_default();
        let (key, rel, abs) = (cap("key"), cap("rel"), cap("abs"));
        // Czujniki gniazd audio to nie są urządzenia wejściowe.
        if read(p.join("phys")).is_some_and(|s| s.starts_with("ALSA")) {
            continue;
        }
        let keyboard = (2..=13).chain(16..=25).all(|b| has_bit(&key, b));
        let touchpad = has_bit(&key, 0x145) && has_bit(&abs, 0);
        let mouse = has_bit(&key, 0x110) && has_bit(&rel, 0);
        let category = if keyboard {
            Category::Keyboard
        } else if touchpad || mouse {
            Category::Mouse
        } else {
            Category::Hid
        };
        let id = |f: &str| read(p.join("id").join(f)).unwrap_or_default();
        let bus = match id("bustype").as_str() {
            "0003" => "USB",
            "0005" => "Bluetooth",
            "0011" => "PS/2",
            "0018" => "I²C",
            "0019" => "ACPI",
            _ => "Wejście",
        };
        let name = match name.as_str() {
            "Power Button" => "Przycisk zasilania".into(),
            "Sleep Button" => "Przycisk uśpienia".into(),
            "Lid Switch" => "Czujnik zamknięcia pokrywy".into(),
            "Video Bus" => "Klawisze jasności ekranu".into(),
            "PC Speaker" => "Głośniczek systemowy".into(),
            "AT Translated Set 2 keyboard" => "Klawiatura wbudowana (PS/2)".into(),
            _ => name,
        };
        let mut x = Device::new(name, category, bus, p.clone());
        let (v, d) = (id("vendor"), id("product"));
        if v != "0000" && !v.is_empty() {
            x.hw_id = Some(format!(
                "HID\\VID_{}&PID_{}",
                v.to_uppercase(),
                d.to_uppercase()
            ));
            if bus == "USB" || bus == "Bluetooth" {
                if let Some(n) = u16::from_str_radix(&v, 16)
                    .ok()
                    .and_then(|v| ids::usb().vendor(v))
                {
                    x.vendor = n.to_string();
                }
            }
        }
        x.address = list(&p)
            .iter()
            .map(file_name)
            .find(|n| n.starts_with("event"))
            .map(|n| format!("/dev/input/{n}"))
            .unwrap_or_default();
        x.modalias = read(p.join("modalias"));
        let drv = p.join("device/driver");
        x.drivers.extend(link_name(&drv));
        x.modules.extend(module_of(&drv));
        out.push(x);
    }
}

fn audio_codecs(root: &Root, out: &mut Vec<Device>) {
    for p in root.list("/sys/class/sound") {
        if !file_name(&p).starts_with("hw") {
            continue;
        }
        let d = p.join("device");
        let get = |f: &str| read(d.join(f)).or_else(|| read(p.join(f)));
        let Some(chip) = get("chip_name") else {
            continue;
        };
        let vendor = get("vendor_name").unwrap_or_default();
        let mut x = Device::new(
            format!("Kodek {vendor} {chip}"),
            Category::Audio,
            "HD Audio",
            fs::canonicalize(&d).unwrap_or(p.clone()),
        );
        x.vendor = vendor;
        x.address = file_name(&p);
        let drv = d.join("driver");
        x.drivers.extend(link_name(&drv));
        x.modules.extend(module_of(&drv));
        out.push(x);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub design: Option<f64>,
    pub full: Option<f64>,
    pub cycles: Option<u32>,
}

impl Battery {
    /// Kondycja w procentach pojemności fabrycznej.
    pub fn health(&self) -> Option<f64> {
        let (d, f) = (self.design?, self.full?);
        (d > 0.0).then(|| (f / d * 100.0).min(100.0))
    }
}

pub fn battery(p: &Path) -> Battery {
    let volts = num::<f64>(p.join("voltage_min_design")).map(|v| v / 1e6);
    // Część laptopów podaje ładunek (µAh) zamiast energii (µWh).
    let wh = |k: &str| {
        num::<f64>(p.join(format!("energy_{k}")))
            .map(|e| e / 1e6)
            .or_else(|| Some(num::<f64>(p.join(format!("charge_{k}")))? / 1e6 * volts?))
    };
    Battery {
        design: wh("full_design"),
        full: wh("full"),
        cycles: num(p.join("cycle_count")).filter(|c| *c > 0),
    }
}

fn power(root: &Root, out: &mut Vec<Device>) {
    for p in root.list("/sys/class/power_supply") {
        let kind = read(p.join("type")).unwrap_or_default();
        let id = file_name(&p);
        let model = read(p.join("model_name"));
        let name = match kind.as_str() {
            "Battery" => format!("Bateria {}", model.unwrap_or_else(|| id.clone())),
            "Mains" => "Zasilacz sieciowy".into(),
            "USB" => format!("Zasilanie USB-C ({id})"),
            "UPS" => format!("Zasilacz awaryjny {}", model.unwrap_or_default()),
            _ => id.clone(),
        };
        let mut x = Device::new(name, Category::Battery, "ACPI", p.clone());
        x.vendor = read(p.join("manufacturer")).unwrap_or_default();
        if kind == "Battery" {
            let b = battery(&p);
            let f = |v: f64| format!("{} Wh", crate::fmt::num(v, 1));
            if let Some(h) = b.health() {
                x.props
                    .push(("Kondycja", format!("{} %", crate::fmt::num(h, 0))));
            }
            x.props.extend(b.full.map(|v| ("Pojemność", f(v))));
            x.props
                .extend(b.design.map(|v| ("Pojemność fabryczna", f(v))));
            x.props
                .extend(b.cycles.map(|v| ("Cykle ładowania", v.to_string())));
            x.props
                .extend(read(p.join("technology")).map(|v| ("Technologia", v)));
        } else if kind == "USB" {
            x.hidden = read(p.join("online")).as_deref() != Some("1");
        }
        x.address = id;
        let drv = p.join("device/driver");
        x.drivers.extend(link_name(&drv));
        x.modules.extend(module_of(&drv));
        out.push(x);
    }
}

fn acpi(root: &Root, out: &mut Vec<Device>) {
    let known: HashMap<&str, (&str, Category)> = HashMap::from([
        ("PNP0C09", ("Kontroler wbudowany (EC)", Category::System)),
        ("PNP0103", ("Zegar HPET", Category::System)),
        ("PNP0B00", ("Zegar czasu rzeczywistego", Category::System)),
        (
            "PNP0A08",
            ("Główna magistrala PCI Express", Category::System),
        ),
        ("PNP0A03", ("Główna magistrala PCI", Category::System)),
        ("PNP0C14", ("Interfejs WMI", Category::System)),
        ("PNP0501", ("Port szeregowy (COM)", Category::Ports)),
        ("PNP0400", ("Port drukarki (LPT)", Category::Ports)),
        ("MSFT0101", ("Moduł TPM 2.0", Category::Security)),
        ("AMDI0030", ("Kontroler GPIO AMD", Category::System)),
        ("AMDI0010", ("Kontroler I²C AMD", Category::System)),
        ("ACPI000E", ("Zegar i alarm ACPI", Category::System)),
        ("PNP0C0F", ("Łącze przerwań PCI", Category::System)),
    ]);
    for p in root.list("/sys/bus/acpi/devices") {
        let Some(hid) = read(p.join("hid")) else {
            continue;
        };
        // Procesory, przyciski i baterie mamy już z innych źródeł.
        if hid.starts_with("LNX")
            || matches!(
                &hid[..],
                "ACPI0007" | "PNP0C0A" | "PNP0C0C" | "PNP0C0D" | "PNP0C0E" | "ACPI0003"
            )
        {
            continue;
        }
        if num::<u32>(p.join("status")).is_some_and(|s| s & 1 == 0) {
            continue;
        }
        let k = known.get(hid.as_str());
        let mut x = Device::new(
            k.map(|k| k.0.to_string())
                .unwrap_or_else(|| format!("Urządzenie ACPI {hid}")),
            k.map(|k| k.1).unwrap_or(Category::System),
            "ACPI",
            p.clone(),
        );
        x.hidden = k.is_none() || matches!(&hid[..], "PNP0C0F" | "PNP0C14");
        x.address = read(p.join("path")).unwrap_or_else(|| file_name(&p));
        x.hw_id = Some(format!("ACPI\\{hid}"));
        x.modalias = read(p.join("modalias"));
        for drv in [p.join("driver"), p.join("physical_node/driver")] {
            if let Some(d) = link_name(&drv) {
                x.drivers.push(d);
                x.modules.extend(module_of(&drv));
                break;
            }
        }
        if x.drivers.is_empty() {
            x.status = Status::Passive;
        }
        out.push(x);
    }
}

fn virtual_net(root: &Root, out: &mut Vec<Device>) {
    for p in root.list("/sys/class/net") {
        if p.join("device").exists() || p.is_file() {
            continue;
        }
        let n = file_name(&p);
        let what = match n.as_str() {
            "lo" => "Interfejs pętli zwrotnej",
            _ if p.join("bridge").exists() => "Mostek sieciowy",
            _ if p.join("wireless").exists() => "Interfejs Wi-Fi",
            _ if p.join("tun_flags").exists() => "Tunel VPN",
            _ => "Interfejs wirtualny",
        };
        let mut x = Device::new(format!("{what} {n}"), Category::Network, "Wirtualne", p);
        x.address = n;
        x.hidden = true;
        out.push(x);
    }
}

pub fn collect(root: &Root, cpu: &CpuInfo, gpus: &[GpuInfo], disks: &[DiskInfo]) -> Vec<Device> {
    let mut out = Vec::new();
    pci(root, gpus, &mut out);
    usb(root, &mut out);
    audio_codecs(root, &mut out);
    input(root, &mut out);
    power(root, &mut out);
    acpi(root, &mut out);
    virtual_net(root, &mut out);
    for t in &cpu.threads {
        let p = root.path(&format!("/sys/devices/system/cpu/cpu{}", t.index));
        let mut x = Device::new(&cpu.name, Category::Cpu, "CPU", p.clone());
        x.vendor = cpu.vendor.clone();
        x.address = format!("CPU {}", t.index);
        x.drivers.extend(cpu.freq_driver.clone());
        x.props.push(("Rdzeń", t.core.to_string()));
        x.modalias = root.read("/sys/devices/system/cpu/modalias");
        out.push(x);
    }
    for d in disks {
        let mut x = Device::new(&d.model, Category::Disk, "Dysk", d.sysfs.clone());
        x.address = format!("/dev/{}", d.dev);
        x.props.push(("Pojemność", crate::fmt::bytes_dec(d.size)));
        x.props.push(("Rodzaj", d.kind.label().into()));
        x.props
            .extend(d.interface.clone().map(|i| ("Interfejs", i)));
        x.props
            .extend(d.firmware.clone().map(|i| ("Oprogramowanie", i)));
        x.props
            .extend(d.serial.clone().map(|i| ("Numer seryjny", i)));
        let drv = d.sysfs.join("device/driver");
        x.drivers.extend(link_name(&drv));
        x.modules.extend(module_of(&drv));
        out.push(x);
    }
    for g in gpus {
        for o in g.outputs.iter().filter(|o| o.connected) {
            let e = o.monitor.clone().unwrap_or_default();
            let name = o
                .monitor
                .as_ref()
                .map(Edid::title)
                .unwrap_or_else(|| "Monitor".into());
            let p = root.path(&format!(
                "/sys/class/drm/{}-{}",
                g.card.as_deref().unwrap_or("card0"),
                o.name.replace("HDMI", "HDMI-A").replace("Wbudowany ", "")
            ));
            let mut x = Device::new(name, Category::Monitor, "Monitor", p);
            x.address = o.name.clone();
            x.vendor = ids::pnp(&e.code).unwrap_or(e.code.clone());
            if let Some((w, h, r)) = e.preferred {
                x.props.push((
                    "Tryb natywny",
                    format!("{w} × {h}, {} Hz", crate::fmt::num(r, 0)),
                ));
            }
            x.props.extend(
                e.diagonal()
                    .map(|d| ("Przekątna", format!("{}″", crate::fmt::num(d, 1)))),
            );
            if e.year > 1990 {
                x.props.push(("Rok produkcji", e.year.to_string()));
            }
            x.props.extend(e.serial.map(|s| ("Numer seryjny", s)));
            out.push(x);
        }
    }
    link_parents(&mut out);
    out
}

/// Dla każdego urządzenia szuka najbliższego przodka w drzewie sysfs.
fn link_parents(v: &mut [Device]) {
    let paths: Vec<PathBuf> = v
        .iter()
        .map(|d| fs::canonicalize(&d.sysfs).unwrap_or_else(|_| d.sysfs.clone()))
        .collect();
    let index: HashMap<&Path, usize> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| (p.as_path(), i))
        .collect();
    for i in 0..v.len() {
        v[i].parent = paths[i]
            .ancestors()
            .skip(1)
            .find_map(|a| index.get(a).copied())
            .filter(|p| *p != i);
    }
}

/// Moduły jądra pasujące do urządzenia bez sterownika.
pub fn candidate_modules(root: &Root, modalias: &str) -> Vec<String> {
    let Some(rel) = root.read("/proc/sys/kernel/osrelease") else {
        return vec![];
    };
    let text = [
        format!("/lib/modules/{rel}/modules.alias"),
        format!("/usr/lib/modules/{rel}/modules.alias"),
        format!("/run/current-system/kernel-modules/lib/modules/{rel}/modules.alias"),
    ]
    .iter()
    .find_map(|p| root.read(p))
    .unwrap_or_default();
    let found: BTreeSet<String> = text
        .lines()
        .filter_map(|l| {
            let (pat, module) = l.strip_prefix("alias ")?.rsplit_once(' ')?;
            glob(pat.as_bytes(), modalias.as_bytes()).then(|| module.to_string())
        })
        .collect();
    found.into_iter().collect()
}

/// Dopasowanie wzorca z `*`, `?` i `[a-z]`.
fn glob(p: &[u8], s: &[u8]) -> bool {
    let (mut i, mut j) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    while j < s.len() {
        let step = match p.get(i) {
            Some(b'*') => {
                back = Some((i + 1, j));
                i += 1;
                continue;
            }
            Some(b'?') => Some(i + 1),
            Some(b'[') => p[i..].iter().position(|c| *c == b']').and_then(|e| {
                let set = &p[i + 1..i + e];
                let mut k = 0;
                let mut hit = false;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == b'-' {
                        hit |= (set[k]..=set[k + 2]).contains(&s[j]);
                        k += 3;
                    } else {
                        hit |= set[k] == s[j];
                        k += 1;
                    }
                }
                hit.then_some(i + e + 1)
            }),
            Some(c) if *c == s[j] => Some(i + 1),
            _ => None,
        };
        match (step, back) {
            (Some(n), _) => (i, j) = (n, j + 1),
            (None, Some((bi, bj))) => {
                back = Some((bi, bj + 1));
                (i, j) = (bi, bj + 1);
            }
            _ => return false,
        }
    }
    p[i..].iter().all(|c| *c == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globbing() {
        let m = b"pci:v000010DEd00002786sv00001043sd000088F5bc03sc00i00";
        assert!(glob(b"pci:v000010DEd*sv*sd*bc03sc00i00*", m));
        assert!(!glob(b"pci:v000010DEd*sv*sd*bc03sc02i00*", m));
        assert!(glob(b"usb:v1[0-9]?c", b"usb:v17xc"));
        assert!(!glob(b"usb:v1[a-c]", b"usb:v17"));
        assert!(glob(b"*", b""));
        assert!(!glob(b"a", b""));
    }

    #[test]
    fn capability_bits() {
        assert!(has_bit("10000 0 0 0 0", 0x110));
        assert!(!has_bit("10000 0 0 0 0", 0x111));
        assert!(has_bit("3", 1));
        assert!(!has_bit("", 5));
    }

    #[test]
    fn critical_devices_cannot_be_disabled() {
        for c in [0x010802, 0x030000, 0x060400, 0x0C0330, 0x080600] {
            assert!(matches!(pci_toggle(c, "0000:00:00.0"), Toggle::Blocked(_)));
        }
        assert!(matches!(
            pci_toggle(0x028000, "0000:01:00.0"),
            Toggle::Pci(_)
        ));
    }

    #[test]
    fn battery_health() {
        let b = Battery {
            design: Some(50.0),
            full: Some(41.0),
            cycles: None,
        };
        assert_eq!(b.health(), Some(82.0));
    }
}
