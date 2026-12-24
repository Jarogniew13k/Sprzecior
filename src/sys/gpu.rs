//! Karty graficzne: identyfikacja, magistrala, pamięć, wyjścia obrazu.

use super::{edid::Edid, *};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vendor {
    Amd,
    Nvidia,
    Intel,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub gen: Option<u8>,
    pub width: Option<u32>,
}

impl Link {
    pub fn text(&self) -> Option<String> {
        match (self.gen, self.width) {
            (Some(g), Some(w)) => Some(format!("PCIe {g}.0 ×{w}")),
            (Some(g), None) => Some(format!("PCIe {g}.0")),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub name: String,
    pub connected: bool,
    pub monitor: Option<Edid>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuInfo {
    pub name: String,
    pub chip: Option<String>,
    pub vendor: Vendor,
    pub vendor_name: String,
    pub board_vendor: Option<String>,
    pub ids: (u16, u16, u16, u16),
    pub revision: u8,
    pub pci: String,
    pub sysfs: PathBuf,
    pub card: Option<String>,
    pub render_node: Option<String>,
    pub driver: Option<String>,
    pub driver_version: Option<String>,
    pub vbios: Option<String>,
    pub arch: Option<String>,
    pub shaders: Option<(&'static str, u32)>,
    pub compute_units: Option<u32>,
    pub vram: Option<u64>,
    pub vram_vendor: Option<String>,
    pub bus_width: Option<u32>,
    pub max_core: Option<f64>,
    pub max_mem: Option<f64>,
    pub link: Link,
    pub link_max: Link,
    pub rebar: Option<bool>,
    pub primary: bool,
    pub outputs: Vec<Output>,
}

/// „16.0 GT/s PCIe” → generacja 4.
pub fn pcie_gen(s: &str) -> Option<u8> {
    let gts: f64 = s.split_whitespace().next()?.parse().ok()?;
    Some(match gts {
        x if x < 4.0 => 1,
        x if x < 7.0 => 2,
        x if x < 12.0 => 3,
        x if x < 24.0 => 4,
        x if x < 48.0 => 5,
        _ => 6,
    })
}

pub fn link(dev: &Path, which: &str) -> Link {
    Link {
        gen: read(dev.join(format!("{which}_link_speed"))).and_then(|s| pcie_gen(&s)),
        width: num(dev.join(format!("{which}_link_width"))).filter(|w| *w > 0 && *w < 64),
    }
}

/// Nowsze karty AMD siedzą za własnym przełącznikiem PCIe. Prawdziwe łącze
/// z płytą główną ma dopiero jego górny port, więc wspinamy się do niego.
fn link_device(dev: &Path) -> PathBuf {
    let mut cur = fs::canonicalize(dev).unwrap_or_else(|_| dev.to_path_buf());
    while let Some(up) = cur.parent().map(Path::to_path_buf) {
        let amd_bridge = hex(up.join("vendor")) == Some(0x1002)
            && hex(up.join("class")).is_some_and(|c| c >> 8 == 0x0604);
        if !amd_bridge {
            break;
        }
        cur = up;
    }
    cur
}

/// Największy obszar pamięci (BAR) z pliku `resource`.
fn largest_bar(dev: &Path) -> u64 {
    read(dev.join("resource"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut it = l
                .split_whitespace()
                .map(|x| u64::from_str_radix(x.trim_start_matches("0x"), 16));
            let (a, b) = (it.next()?.ok()?, it.next()?.ok()?);
            (b > a).then(|| b - a + 1)
        })
        .max()
        .unwrap_or(0)
}

/// Rozdziela „Navi 21 [Radeon RX 6800]” na układ i nazwę handlową.
pub fn split_name(s: &str) -> (Option<String>, String) {
    match (s.find('['), s.rfind(']')) {
        (Some(a), Some(b)) if a > 0 && b > a => {
            (Some(s[..a].trim().to_string()), s[a + 1..b].to_string())
        }
        _ => (None, s.to_string()),
    }
}

/// Liczba jednostek obliczeniowych i szerokość szyny z topologii KFD (AMD).
fn kfd(root: &Root, pci: &str) -> Option<(u32, Option<u32>)> {
    let p: Vec<u32> = pci
        .split([':', '.'])
        .filter_map(|x| u32::from_str_radix(x, 16).ok())
        .collect();
    let [dom, bus, dev, func] = p[..] else {
        return None;
    };
    let location = bus << 8 | dev << 3 | func;
    for node in root.list("/sys/class/kfd/kfd/topology/nodes") {
        let props: std::collections::HashMap<String, u64> = read(node.join("properties"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(' ')?;
                Some((k.to_string(), v.trim().parse().ok()?))
            })
            .collect();
        let g = |k: &str| props.get(k).copied().unwrap_or(0) as u32;
        if g("simd_count") == 0 || g("location_id") != location || g("domain") != dom {
            continue;
        }
        let cu = g("simd_count") / g("simd_per_cu").max(1);
        let width = read(node.join("mem_banks/0/properties")).and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("width "))
                .and_then(|w| w.trim().parse().ok())
        });
        return Some((cu, width.filter(|w| *w > 0)));
    }
    None
}

/// Najwyższa częstotliwość z tabeli `pp_dpm_sclk` („1: 2575Mhz *”).
fn dpm_max(p: PathBuf) -> Option<f64> {
    read(p)?
        .lines()
        .filter_map(|l| {
            let v = l.split(':').nth(1)?.trim();
            v.to_ascii_lowercase()
                .split("mhz")
                .next()?
                .trim()
                .parse::<f64>()
                .ok()
        })
        .reduce(f64::max)
}

fn outputs(root: &Root, card: &str) -> Vec<Output> {
    root.list("/sys/class/drm")
        .into_iter()
        .filter_map(|p| {
            let name = file_name(&p).strip_prefix(&format!("{card}-"))?.to_string();
            if name.starts_with("Writeback") {
                return None;
            }
            Some(Output {
                connected: read(p.join("status")).as_deref() == Some("connected"),
                monitor: fs::read(p.join("edid")).ok().and_then(|b| edid::parse(&b)),
                name: name
                    .replace("HDMI-A", "HDMI")
                    .replace("eDP", "Wbudowany eDP"),
            })
        })
        .collect()
}

pub fn collect(root: &Root) -> Vec<GpuInfo> {
    let drm = root.list("/sys/class/drm");
    let node = |dev: &Path, prefix: &str| {
        let want = fs::canonicalize(dev).ok()?;
        drm.iter()
            .filter(|p| {
                let n = file_name(p);
                n.strip_prefix(prefix)
                    .is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()))
            })
            .find(|p| fs::canonicalize(p.join("device")).ok().as_ref() == Some(&want))
            .map(file_name)
    };
    let mut out: Vec<GpuInfo> = root
        .list("/sys/bus/pci/devices")
        .into_iter()
        .filter(|p| hex(p.join("class")).is_some_and(|c| c >> 16 == 0x03))
        .map(|dev| one(root, &dev, node(&dev, "card"), node(&dev, "renderD")))
        .collect();
    // Główna karta (ta, na której startuje komputer) na początku.
    out.sort_by_key(|g| !g.primary);
    out
}

fn one(root: &Root, dev: &Path, card: Option<String>, render: Option<String>) -> GpuInfo {
    let id = |f: &str| hex(dev.join(f)).unwrap_or(0) as u16;
    let (v, d) = (id("vendor"), id("device"));
    let (sv, sd) = (id("subsystem_vendor"), id("subsystem_device"));
    let revision = hex(dev.join("revision")).unwrap_or(0) as u8;
    let pci = file_name(dev);
    let db = ids::pci();
    let (chip, name) = split_name(
        db.device(v, d)
            .map(str::to_string)
            .unwrap_or_else(|| format!("Karta graficzna {v:04X}:{d:04X}"))
            .as_str(),
    );
    let vendor = match v {
        0x1002 => Vendor::Amd,
        0x10DE => Vendor::Nvidia,
        0x8086 => Vendor::Intel,
        _ => Vendor::Other,
    };
    let driver = link_name(dev.join("driver"));
    let mut g = GpuInfo {
        name,
        chip,
        vendor,
        vendor_name: db
            .vendor(v)
            .map(ids::short_vendor)
            .unwrap_or_else(|| format!("{v:04X}")),
        board_vendor: (sv != v && sv != 0)
            .then(|| db.vendor(sv).map(ids::short_vendor))
            .flatten(),
        ids: (v, d, sv, sd),
        revision,
        driver_version: driver
            .as_ref()
            .and_then(|d| root.read(&format!("/sys/module/{d}/version"))),
        driver,
        vbios: read(dev.join("vbios_version")),
        vram: num(dev.join("mem_info_vram_total")).filter(|v| *v > 0),
        vram_vendor: read(dev.join("mem_info_vram_vendor")).map(|s| {
            let mut c = s.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }),
        primary: read(dev.join("boot_vga")).as_deref() == Some("1"),
        outputs: card
            .as_deref()
            .map(|c| outputs(root, c))
            .unwrap_or_default(),
        render_node: render.map(|r| format!("/dev/dri/{r}")),
        pci,
        sysfs: dev.to_path_buf(),
        card,
        ..Default::default()
    };
    let ld = link_device(dev);
    g.link = link(&ld, "current");
    g.link_max = link(&ld, "max");
    match vendor {
        Vendor::Amd => {
            if let Some(n) = ids::amdgpu(d, revision) {
                g.name = n.trim_start_matches("AMD ").to_string();
            }
            if let Some((cu, width)) = kfd(root, &g.pci) {
                g.compute_units = Some(cu);
                g.shaders = Some(("Procesory strumieniowe", cu * 64));
                g.bus_width = width;
            }
            g.max_core = dpm_max(dev.join("pp_dpm_sclk"));
            g.max_mem = dpm_max(dev.join("pp_dpm_mclk"));
        }
        Vendor::Nvidia if !root.is_test() || std::env::var_os("SPRZECIOR_NVML").is_some() => {
            if let Some(s) = nvidia::info(&g.pci) {
                if let Some(n) = s.name {
                    g.name = n.trim_start_matches("NVIDIA ").to_string();
                }
                g.driver_version = s.driver.or(g.driver_version);
                g.vbios = s.vbios;
                g.vram = s.vram;
                g.shaders = s.cores.map(|c| ("Rdzenie CUDA", c));
                g.bus_width = s.bus_width;
                g.arch = s.arch;
                g.max_core = s.max_core;
                g.max_mem = s.max_mem;
            }
        }
        Vendor::Intel => {
            g.max_core = g.card.as_ref().and_then(|c| {
                let base = root.path(&format!("/sys/class/drm/{c}"));
                num(base.join("gt_RP0_freq_mhz"))
                    .or_else(|| num(base.join("gt/gt0/rps_RP0_freq_mhz")))
                    .or_else(|| num(dev.join("tile0/gt0/freq0/rp0_freq")))
            });
        }
        _ => {}
    }
    if let Some(vram) = g.vram {
        // Bez Resizable BAR procesor widzi tylko okno 256 MiB.
        let bar = largest_bar(dev);
        if bar > 0 && vram > 512 << 20 {
            g.rebar = Some(bar >= vram / 10 * 9);
        }
    }
    g
}

/// Wersje Vulkana i OpenGL, o ile zainstalowano `vulkaninfo` i `glxinfo`.
/// Uruchamia programy zewnętrzne, więc wywoływać poza wątkiem interfejsu.
pub fn api_info(g: &GpuInfo) -> Vec<(&'static str, String)> {
    let run = |cmd: &str, args: &[&str]| {
        let o = std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let mut out = Vec::new();
    if let Some(t) = run("vulkaninfo", &["--summary"]) {
        out.extend(parse_vulkan(&t, g.ids.0, g.ids.1));
    }
    if g.primary {
        let gl = run("glxinfo", &["-B"]).unwrap_or_default();
        out.extend(
            gl.lines()
                .find_map(|l| {
                    l.trim()
                        .strip_prefix("OpenGL core profile version string: ")
                })
                .map(|v| ("OpenGL", v.to_string())),
        );
    }
    out
}

fn parse_vulkan(text: &str, vendor: u16, device: u16) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    for block in text.split("\nGPU").skip(1) {
        let get = |k: &str| {
            block.lines().find_map(|l| {
                let (a, b) = l.split_once('=')?;
                (a.trim() == k).then(|| b.trim().to_string())
            })
        };
        let id = |k| get(k).and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
        if id("vendorID") != Some(vendor as u32) || id("deviceID") != Some(device as u32) {
            continue;
        }
        if let Some(v) = get("apiVersion") {
            found.push(("Vulkan", v));
        }
        if let Some(n) = get("driverName") {
            let i = get("driverInfo").unwrap_or_default();
            found.push(("Sterownik Vulkana", format!("{n} {i}").trim().to_string()));
        }
        break;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_links() {
        assert_eq!(
            split_name("Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]"),
            (
                Some("Navi 21".into()),
                "Radeon RX 6800/6800 XT / 6900 XT".into()
            )
        );
        assert_eq!(
            split_name("UHD Graphics 630"),
            (None, "UHD Graphics 630".into())
        );
        assert_eq!(pcie_gen("16.0 GT/s PCIe"), Some(4));
        assert_eq!(pcie_gen("2.5 GT/s PCIe"), Some(1));
        assert_eq!(pcie_gen("Unknown"), None);
    }

    #[test]
    fn vulkan_summary() {
        let t = "Devices:\n========\nGPU0:\n\tapiVersion         = 1.4.318\n\tvendorID           = 0x1002\n\tdeviceID           = 0x744c\n\tdeviceName         = AMD\n\tdriverName         = radv\n\tdriverInfo         = Mesa 25.2.3\nGPU1:\n\tapiVersion = 1.3\n\tvendorID = 0x10005\n\tdeviceID = 0x0\n";
        assert_eq!(
            parse_vulkan(t, 0x1002, 0x744c),
            [
                ("Vulkan", "1.4.318".to_string()),
                ("Sterownik Vulkana", "radv Mesa 25.2.3".to_string())
            ]
        );
        assert!(parse_vulkan(t, 0x8086, 1).is_empty());
    }
}
