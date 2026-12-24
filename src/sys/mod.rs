//! Warstwa odczytu sprzętu. Nic tutaj nie zależy od GTK.

pub mod cpu;
pub mod devices;
pub mod edid;
pub mod gpu;
pub mod ids;
pub mod memory;
pub mod nvidia;
pub mod sampler;
pub mod smart;
pub mod smbios;
pub mod spd;
pub mod storage;

use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
    str::FromStr,
};

/// Korzeń systemu plików, z którego czytamy `/sys` i `/proc`.
///
/// Normalnie to `/`. Zmienna `SPRZECIOR_SYSROOT` pozwala wskazać katalog
/// z danymi testowymi (patrz `tools/demo-sysroot.py`).
#[derive(Clone, Debug)]
pub struct Root {
    base: PathBuf,
    test: bool,
}

impl Root {
    pub fn detect() -> Self {
        match std::env::var_os("SPRZECIOR_SYSROOT") {
            Some(p) if !p.is_empty() => Self {
                base: p.into(),
                test: true,
            },
            _ => Self::real(),
        }
    }

    pub fn real() -> Self {
        Self {
            base: "/".into(),
            test: false,
        }
    }

    pub fn is_test(&self) -> bool {
        self.test
    }

    pub fn path(&self, p: &str) -> PathBuf {
        self.base.join(p.trim_start_matches('/'))
    }

    pub fn read(&self, p: &str) -> Option<String> {
        read(self.path(p))
    }

    pub fn num<T: FromStr>(&self, p: &str) -> Option<T> {
        num(self.path(p))
    }

    pub fn list(&self, p: &str) -> Vec<PathBuf> {
        list(self.path(p))
    }
}

/// Zawartość pliku bez białych znaków na brzegach; `None`, gdy pusta lub nieczytelna.
pub fn read(p: impl AsRef<Path>) -> Option<String> {
    let bytes = fs::read(p).ok()?;
    let s = String::from_utf8_lossy(&bytes);
    let s = s.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!s.is_empty()).then(|| s.to_string())
}

pub fn num<T: FromStr>(p: impl AsRef<Path>) -> Option<T> {
    read(p)?.parse().ok()
}

/// Liczba szesnastkowa, z przedrostkiem `0x` lub bez.
pub fn hex(p: impl AsRef<Path>) -> Option<u32> {
    let s = read(p)?;
    u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

/// Wpisy katalogu w kolejności naturalnej (`cpu2` przed `cpu10`).
pub fn list(p: impl AsRef<Path>) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(p) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    v.sort_by(|a, b| natural_cmp(&file_name(a), &file_name(b)));
    v
}

pub fn file_name(p: impl AsRef<Path>) -> String {
    p.as_ref()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Nazwa celu dowiązania, np. sterownika dla `.../driver`.
pub fn link_name(p: impl AsRef<Path>) -> Option<String> {
    let t = fs::read_link(p).ok()?;
    Some(file_name(t)).filter(|s| !s.is_empty())
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = 0u64;
                    while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(d as u64);
                        it.next();
                    }
                    n
                };
                match take(&mut a).cmp(&take(&mut b)) {
                    Ordering::Equal => {}
                    o => return o,
                }
            }
            (Some(x), Some(y)) => match x.cmp(&y) {
                Ordering::Equal => {
                    a.next();
                    b.next();
                }
                o => return o,
            },
        }
    }
}

/// Rozwija listę w stylu jądra: `0-3,8` → `[0, 1, 2, 3, 8]`.
pub fn parse_cpu_list(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        let mut it = part.splitn(2, '-').map(|x| x.trim().parse::<usize>());
        match (it.next(), it.next()) {
            (Some(Ok(a)), Some(Ok(b))) if a <= b && b - a < 8192 => out.extend(a..=b),
            (Some(Ok(a)), None) => out.push(a),
            _ => {}
        }
    }
    out
}

/// Pełny, jednorazowy spis sprzętu.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub cpu: cpu::CpuInfo,
    pub board: memory::BoardInfo,
    pub gpus: Vec<gpu::GpuInfo>,
    pub disks: Vec<storage::DiskInfo>,
    pub devices: Vec<devices::Device>,
}

impl Inventory {
    pub fn collect(root: &Root) -> Self {
        let cpu = cpu::collect(root);
        let gpus = gpu::collect(root);
        let disks = storage::collect(root);
        let devices = devices::collect(root, &cpu, &gpus, &disks);
        Self {
            cpu,
            board: memory::collect(root),
            gpus,
            disks,
            devices,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["cpu10", "cpu2", "cpu1", "cpu"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["cpu", "cpu1", "cpu2", "cpu10"]);
    }

    #[test]
    fn cpu_lists() {
        assert_eq!(parse_cpu_list("0-3,8,10-11"), [0, 1, 2, 3, 8, 10, 11]);
        assert!(parse_cpu_list("").is_empty());
        assert!(parse_cpu_list("5-2").is_empty());
    }
}
