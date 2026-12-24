//! Nazwy producentów i urządzeń z baz `pci.ids`, `usb.ids`, `pnp.ids` i `amdgpu.ids`.

use std::{collections::HashMap, fs, path::PathBuf, sync::OnceLock};

#[derive(Default)]
struct Dev {
    name: String,
    subs: HashMap<(u16, u16), String>,
}

#[derive(Default)]
struct Vendor {
    name: String,
    devices: HashMap<u16, Dev>,
}

#[derive(Default)]
pub struct Ids {
    vendors: HashMap<u16, Vendor>,
}

/// Katalogi danych według specyfikacji XDG. Na początku stoi `../share` względem
/// programu, dzięki czemu działa on także przeniesiony w inne miejsce.
fn data_dirs() -> Vec<PathBuf> {
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.parent()?.join("share")));
    let xdg = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    own.into_iter()
        .chain(xdg.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .collect()
}

/// Pierwszy istniejący plik z listy ścieżek względem katalogów danych.
fn load(names: &[&str]) -> Option<String> {
    let dirs = data_dirs();
    names
        .iter()
        .flat_map(|n| dirs.iter().map(move |d| d.join(n)))
        .find_map(|p| fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn pci() -> &'static Ids {
    static C: OnceLock<Ids> = OnceLock::new();
    C.get_or_init(|| {
        load(&["hwdata/pci.ids", "misc/pci.ids", "pci.ids"])
            .map(|s| Ids::parse(&s))
            .unwrap_or_default()
    })
}

pub fn usb() -> &'static Ids {
    static C: OnceLock<Ids> = OnceLock::new();
    C.get_or_init(|| {
        load(&["hwdata/usb.ids", "misc/usb.ids", "usb.ids"])
            .map(|s| Ids::parse(&s))
            .unwrap_or_default()
    })
}

/// Trzyliterowy kod producenta monitora → nazwa.
pub fn pnp(code: &str) -> Option<String> {
    static C: OnceLock<HashMap<String, String>> = OnceLock::new();
    C.get_or_init(|| {
        load(&["hwdata/pnp.ids", "misc/pnp.ids"])
            .map(|s| {
                s.lines()
                    .filter_map(|l| l.split_once('\t'))
                    .map(|(a, b)| (a.to_string(), b.trim().to_string()))
                    .collect()
            })
            .unwrap_or_default()
    })
    .get(code)
    .cloned()
}

/// Dokładna nazwa handlowa karty AMD (zależy od rewizji układu).
pub fn amdgpu(device: u16, revision: u8) -> Option<String> {
    static C: OnceLock<HashMap<(u16, u8), String>> = OnceLock::new();
    C.get_or_init(|| {
        load(&["libdrm/amdgpu.ids"])
            .map(|s| parse_amdgpu(&s))
            .unwrap_or_default()
    })
    .get(&(device, revision))
    .cloned()
}

fn parse_amdgpu(s: &str) -> HashMap<(u16, u8), String> {
    s.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.splitn(3, ',').map(str::trim);
            let dev = u16::from_str_radix(it.next()?, 16).ok()?;
            let rev = u8::from_str_radix(it.next()?, 16).ok()?;
            Some(((dev, rev), it.next()?.to_string()))
        })
        .collect()
}

impl Ids {
    fn parse(text: &str) -> Self {
        let mut vendors: HashMap<u16, Vendor> = HashMap::new();
        let (mut ven, mut dev) = (None::<u16>, None::<u16>);
        let id = |s: &str| u16::from_str_radix(s.get(..4)?, 16).ok();
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("\t\t") {
                let (Some(v), Some(d)) = (ven, dev) else {
                    continue;
                };
                let (Some(sv), Some(sd)) = (id(rest), rest.get(5..).and_then(id)) else {
                    continue;
                };
                let name = rest.get(9..).unwrap_or("").trim().to_string();
                if let Some(d) = vendors.get_mut(&v).and_then(|v| v.devices.get_mut(&d)) {
                    d.subs.insert((sv, sd), name);
                }
            } else if let Some(rest) = line.strip_prefix('\t') {
                let (Some(v), Some(d)) = (ven, id(rest)) else {
                    continue;
                };
                dev = Some(d);
                vendors.entry(v).or_default().devices.insert(
                    d,
                    Dev {
                        name: rest.get(4..).unwrap_or("").trim().to_string(),
                        ..Default::default()
                    },
                );
            } else if let (Some(v), Some("  ")) = (id(line), line.get(4..6)) {
                (ven, dev) = (Some(v), None);
                vendors.entry(v).or_default().name = line[6..].trim().to_string();
            } else {
                // Dalej są klasy urządzeń, które nazywamy sami.
                break;
            }
        }
        Self { vendors }
    }

    pub fn vendor(&self, v: u16) -> Option<&str> {
        self.vendors.get(&v).map(|x| x.name.as_str())
    }

    pub fn device(&self, v: u16, d: u16) -> Option<&str> {
        let d = self.vendors.get(&v)?.devices.get(&d)?;
        Some(&d.name)
    }

    pub fn subsystem(&self, v: u16, d: u16, sv: u16, sd: u16) -> Option<&str> {
        let d = self.vendors.get(&v)?.devices.get(&d)?;
        d.subs.get(&(sv, sd)).map(String::as_str)
    }
}

/// „Micro-Star International Co., Ltd. [MSI]” → „MSI”.
pub fn short_vendor(name: &str) -> String {
    if let (Some(a), Some(b)) = (name.rfind('['), name.rfind(']')) {
        if a + 1 < b {
            let s = &name[a + 1..b];
            return s.split('/').next().unwrap_or(s).to_string();
        }
    }
    let mut s = name.trim();
    // Nazwy z BIOS-ów, których nie da się skrócić regułą.
    for (long, short) in [
        ("micro-star", "MSI"),
        ("asustek", "ASUS"),
        ("gigabyte", "Gigabyte"),
        ("hewlett-packard", "HP"),
        ("lenovo", "Lenovo"),
    ] {
        if s.to_lowercase().starts_with(long) {
            return short.into();
        }
    }
    loop {
        let t = s.trim_end_matches([',', '.', ' ']);
        let cut = [
            " Co",
            " Ltd",
            " Inc",
            " Corp",
            " Corporation",
            " Limited",
            " LLC",
            " GmbH",
            " AG",
            " International",
            " Semiconductor",
            " Electronics",
            " Technology",
            " Computer",
        ]
        .iter()
        .find_map(|x| t.strip_suffix(x));
        match cut {
            Some(x) if !x.is_empty() => s = x,
            _ => return t.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids() {
        let ids = Ids::parse(
            "# x\n10de  NVIDIA Corporation\n\t2786  AD104 [GeForce RTX 4070]\n\t\t1043 88f5  TUF Gaming\n8086  Intel Corporation\nC 00  Unclassified\n\t00  Non-VGA\n",
        );
        assert_eq!(ids.vendor(0x10de), Some("NVIDIA Corporation"));
        assert_eq!(ids.device(0x10de, 0x2786), Some("AD104 [GeForce RTX 4070]"));
        assert_eq!(
            ids.subsystem(0x10de, 0x2786, 0x1043, 0x88f5),
            Some("TUF Gaming")
        );
        assert_eq!(ids.vendors.len(), 2);
    }

    #[test]
    fn shortens() {
        assert_eq!(
            short_vendor("Micro-Star International Co., Ltd. [MSI]"),
            "MSI"
        );
        assert_eq!(
            short_vendor("Advanced Micro Devices, Inc. [AMD/ATI]"),
            "AMD"
        );
        assert_eq!(short_vendor("Intel Corporation"), "Intel");
        assert_eq!(short_vendor("Realtek Semiconductor Co., Ltd."), "Realtek");
        assert_eq!(short_vendor("ASUSTeK Computer Inc."), "ASUS");
        assert_eq!(short_vendor("Dell Inc."), "Dell");
    }

    #[test]
    fn amdgpu_names() {
        let m = parse_amdgpu("# c\n1.0.0\n73BF,\tC1,\tAMD Radeon RX 6800 XT\n");
        assert_eq!(m[&(0x73bf, 0xc1)], "AMD Radeon RX 6800 XT");
    }
}
