//! Płyta główna, BIOS, system i moduły pamięci.

use super::{smbios::Smbios, spd::Spd, *};

#[derive(Clone, Debug, Default)]
pub struct BoardInfo {
    pub hostname: String,
    pub system: Option<String>,
    pub board_vendor: Option<String>,
    pub board_name: Option<String>,
    pub board_version: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
    pub chassis: Option<&'static str>,
    pub uefi: bool,
    pub secure_boot: Option<bool>,
    pub tpm: Option<String>,
    pub os: String,
    pub kernel: String,
    pub mem_total: u64,
    pub swap_total: u64,
    /// `None`, gdy tablica DMI wymaga uprawnień administratora.
    pub smbios: Option<Smbios>,
    pub spd: Vec<Spd>,
}

pub fn meminfo(root: &Root) -> std::collections::HashMap<String, u64> {
    root.read("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            let kb: u64 = v.split_whitespace().next()?.parse().ok()?;
            Some((k.to_string(), kb << 10))
        })
        .collect()
}

fn dmi(root: &Root, f: &str) -> Option<String> {
    root.read(&format!("/sys/class/dmi/id/{f}")).filter(|s| {
        !matches!(
            s.to_ascii_lowercase().as_str(),
            "to be filled by o.e.m."
                | "default string"
                | "system product name"
                | "system manufacturer"
                | "not specified"
                | "none"
                | "x.x"
                | "o.e.m."
        )
    })
}

/// „2024-03-15” zamiast amerykańskiego „03/15/2024”.
fn iso_date(s: String) -> String {
    let p: Vec<&str> = s.split('/').collect();
    match p[..] {
        [m, d, y] if y.len() == 4 => format!("{y}-{m:0>2}-{d:0>2}"),
        _ => s,
    }
}

pub fn collect(root: &Root) -> BoardInfo {
    let mem = meminfo(root);
    let os = ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|p| root.read(p))
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".into());
    let vendor = dmi(root, "sys_vendor");
    let product = dmi(root, "product_name");
    // Lenovo trzyma czytelną nazwę modelu w polu „version”.
    let product = match (vendor.as_deref(), dmi(root, "product_version")) {
        (Some("LENOVO"), Some(v)) => Some(v),
        _ => product,
    };
    // W składakach pole „product” zawiera sam symbol płyty, np. „MS-7D75”.
    let product = match (product, dmi(root, "board_name")) {
        (Some(p), Some(b)) if b != p && b.contains(&p) => Some(b),
        (p, _) => p,
    };
    let system = match (vendor, product) {
        (Some(v), Some(p)) if p.to_lowercase().starts_with(&v.to_lowercase()) => Some(p),
        (Some(v), Some(p)) => Some(format!("{} {p}", ids::short_vendor(&v))),
        (None, Some(p)) => Some(p),
        _ => root.read("/sys/firmware/devicetree/base/model"),
    };
    // Zmienna EFI: 4 bajty atrybutów, potem wartość.
    let secure_boot = fs::read(
        root.path("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"),
    )
    .ok()
    .and_then(|b| b.get(4).map(|v| *v == 1));

    BoardInfo {
        hostname: root.read("/proc/sys/kernel/hostname").unwrap_or_default(),
        system,
        board_vendor: dmi(root, "board_vendor"),
        board_name: dmi(root, "board_name"),
        board_version: dmi(root, "board_version"),
        bios_vendor: dmi(root, "bios_vendor"),
        bios_version: dmi(root, "bios_version"),
        bios_date: dmi(root, "bios_date").map(iso_date),
        chassis: root
            .num::<u8>("/sys/class/dmi/id/chassis_type")
            .and_then(|c| match c {
                3..=7 | 15 | 16 | 24 => Some("Komputer stacjonarny"),
                8 | 9 | 10 | 14 => Some("Laptop"),
                11 => Some("Urządzenie kieszonkowe"),
                13 => Some("Komputer all-in-one"),
                17 | 23 => Some("Serwer"),
                30 => Some("Tablet"),
                31 | 32 => Some("Laptop konwertowalny"),
                35 | 36 => Some("Mini PC"),
                _ => None,
            }),
        uefi: root.path("/sys/firmware/efi").exists(),
        secure_boot,
        tpm: root.read("/sys/class/tpm/tpm0/tpm_version_major").map(|v| {
            if v == "2" {
                "2.0".into()
            } else {
                v
            }
        }),
        os,
        kernel: root.read("/proc/sys/kernel/osrelease").unwrap_or_default(),
        mem_total: mem.get("MemTotal").copied().unwrap_or(0),
        swap_total: mem.get("SwapTotal").copied().unwrap_or(0),
        smbios: fs::read(root.path("/sys/firmware/dmi/tables/DMI"))
            .ok()
            .map(|b| smbios::parse(&b)),
        spd: spd::collect(root),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        assert_eq!(super::iso_date("3/5/2024".into()), "2024-03-05");
        assert_eq!(super::iso_date("2024-01-01".into()), "2024-01-01");
    }
}
