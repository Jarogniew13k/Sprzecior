//! Dyski: identyfikacja, partycje, liczniki wejścia/wyjścia.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskKind {
    Nvme,
    Ssd,
    #[default]
    Hdd,
    Removable,
    Virtual,
}

impl DiskKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nvme => "SSD NVMe",
            Self::Ssd => "SSD",
            Self::Hdd => "Dysk twardy",
            Self::Removable => "Nośnik wymienny",
            Self::Virtual => "Dysk wirtualny",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Nvme | Self::Ssd => "drive-harddisk-solidstate-symbolic",
            Self::Removable => "drive-removable-media-symbolic",
            _ => "drive-harddisk-symbolic",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Partition {
    pub name: String,
    pub size: u64,
    pub mount: Option<String>,
    pub fs: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct DiskInfo {
    pub dev: String,
    pub model: String,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub size: u64,
    pub kind: DiskKind,
    pub interface: Option<String>,
    pub logical_block: u64,
    pub physical_block: u64,
    pub scheduler: Option<String>,
    pub partitions: Vec<Partition>,
    pub sysfs: PathBuf,
}

/// Urządzenie blokowe → (punkt montowania, system plików).
fn mounts(root: &Root) -> std::collections::HashMap<String, (String, String)> {
    let mut m = std::collections::HashMap::new();
    for l in root.read("/proc/self/mounts").unwrap_or_default().lines() {
        let f: Vec<&str> = l.split(' ').collect();
        if let [dev, mnt, fs, ..] = f[..] {
            if let Some(d) = dev.strip_prefix("/dev/") {
                // Pierwszy wpis wygrywa: kolejne to zwykle podwoluminy btrfs.
                m.entry(d.to_string())
                    .or_insert((mnt.replace("\\040", " "), fs.to_string()));
            }
        }
    }
    m
}

/// Szuka punktu montowania także pod LUKS-em i LVM-em.
fn find_mount(
    root: &Root,
    dir: &Path,
    m: &std::collections::HashMap<String, (String, String)>,
    depth: u8,
) -> Option<(String, String)> {
    let name = file_name(dir);
    if let Some(x) = m.get(&name) {
        return Some(x.clone());
    }
    if let Some(x) = read(dir.join("dm/name")).and_then(|n| m.get(&format!("mapper/{n}"))) {
        return Some(x.clone());
    }
    if depth == 0 {
        return None;
    }
    list(dir.join("holders")).iter().find_map(|h| {
        find_mount(
            root,
            &root.path(&format!("/sys/block/{}", file_name(h))),
            m,
            depth - 1,
        )
    })
}

/// Dane z bazy udev, dostępne bez uprawnień administratora.
fn udev(root: &Root, dir: &Path, key: &str) -> Option<String> {
    let dev = read(dir.join("dev"))?;
    let db = root.read(&format!("/run/udev/data/b{dev}"))?;
    let v = db
        .lines()
        .find_map(|l| l.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('='))?;
    Some(v.to_string()).filter(|s| !s.is_empty())
}

pub fn collect(root: &Root) -> Vec<DiskInfo> {
    let mounts = mounts(root);
    root.list("/sys/block")
        .into_iter()
        .filter(|p| {
            let n = file_name(p);
            !["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"]
                .iter()
                .any(|x| n.starts_with(x))
        })
        .filter_map(|p| one(root, p, &mounts))
        .collect()
}

fn one(
    root: &Root,
    p: PathBuf,
    mounts: &std::collections::HashMap<String, (String, String)>,
) -> Option<DiskInfo> {
    let size = num::<u64>(p.join("size"))? * 512;
    if size == 0 {
        return None;
    }
    let dev = file_name(&p);
    let real = fs::canonicalize(&p).unwrap_or_default();
    let real = real.to_string_lossy();
    let usb = real.contains("/usb");
    let nvme = dev.starts_with("nvme");
    let rotational = read(p.join("queue/rotational")).as_deref() == Some("1");
    let kind = if nvme {
        DiskKind::Nvme
    } else if dev.starts_with("vd") || dev.starts_with("xvd") {
        DiskKind::Virtual
    } else if usb && !rotational && read(p.join("removable")).as_deref() == Some("1")
        || dev.starts_with("mmcblk")
    {
        DiskKind::Removable
    } else if rotational {
        DiskKind::Hdd
    } else {
        DiskKind::Ssd
    };
    let interface = if nvme {
        // /sys/block/nvme0n1/device → kontroler, jego /device → urządzenie PCI
        gpu::link(&p.join("device/device"), "current").text()
    } else if usb {
        Some("USB".into())
    } else if real.contains("/ata") {
        let port = real
            .split('/')
            .find(|s| s.starts_with("ata") && s[3..].parse::<u32>().is_ok())
            .map(|s| s[3..].to_string());
        port.and_then(|n| root.read(&format!("/sys/class/ata_link/link{n}/sata_spd")))
            .filter(|s| !s.contains("unknown"))
            .map(|s| format!("SATA {}", s.replace("Gbps", "Gb/s").replace('.', ",")))
            .or(Some("SATA".into()))
    } else if dev.starts_with("mmcblk") {
        Some("SD/MMC".into())
    } else if dev.starts_with("vd") {
        Some("VirtIO".into())
    } else {
        None
    };
    let model = udev(root, &p, "ID_MODEL")
        .map(|s| s.replace('_', " "))
        .or_else(|| {
            let m = read(p.join("device/model"))?;
            Some(match read(p.join("device/vendor")) {
                Some(v) if v != "ATA" && !v.starts_with("0x") => format!("{v} {m}"),
                _ => m,
            })
        })
        .or_else(|| read(p.join("device/name")))
        .unwrap_or_else(|| kind.label().to_string());
    let partitions = list(&p)
        .into_iter()
        .filter(|c| c.join("partition").exists())
        .collect::<Vec<_>>();
    let parts = if partitions.is_empty() {
        // System plików założony wprost na dysku, bez tablicy partycji.
        vec![p.clone()]
    } else {
        partitions
    };
    Some(DiskInfo {
        serial: read(p.join("device/serial"))
            .or_else(|| udev(root, &p, "ID_SERIAL_SHORT"))
            .or_else(|| read(p.join("serial"))),
        firmware: read(p.join("device/firmware_rev"))
            .or_else(|| udev(root, &p, "ID_REVISION"))
            .or_else(|| read(p.join("device/rev"))),
        logical_block: num(p.join("queue/logical_block_size")).unwrap_or(512),
        physical_block: num(p.join("queue/physical_block_size")).unwrap_or(512),
        scheduler: read(p.join("queue/scheduler")).map(|s| match (s.find('['), s.find(']')) {
            (Some(a), Some(b)) if a < b => s[a + 1..b].to_string(),
            _ => s,
        }),
        partitions: parts
            .into_iter()
            .map(|c| {
                let m = find_mount(root, &c, mounts, 3);
                Partition {
                    name: file_name(&c),
                    size: num::<u64>(c.join("size")).unwrap_or(0) * 512,
                    fs: m
                        .as_ref()
                        .map(|m| m.1.clone())
                        .or_else(|| udev(root, &c, "ID_FS_TYPE")),
                    mount: m.map(|m| m.0),
                }
            })
            .filter(|x| x.name != dev || x.mount.is_some() || x.fs.is_some())
            .collect(),
        dev,
        model,
        size,
        kind,
        interface,
        sysfs: p,
    })
}
