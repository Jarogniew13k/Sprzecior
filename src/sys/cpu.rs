//! Procesor: identyfikacja, topologia, pamięć podręczna, instrukcje.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cache {
    pub level: u32,
    pub kind: String,
    pub size: u64,
    pub ways: u32,
    pub line: u32,
    pub shared: usize,
    pub instances: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoreType {
    #[default]
    Uniform,
    Performance,
    Efficient,
}

#[derive(Clone, Debug, Default)]
pub struct Thread {
    pub index: usize,
    pub core: usize,
    pub kind: CoreType,
}

#[derive(Clone, Debug, Default)]
pub struct CpuInfo {
    pub name: String,
    pub vendor: String,
    pub codename: Option<&'static str>,
    pub arch: Option<&'static str>,
    pub process: Option<&'static str>,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    pub microcode: Option<String>,
    pub sockets: usize,
    pub cores: usize,
    pub threads: Vec<Thread>,
    pub base_mhz: Option<f64>,
    pub min_mhz: Option<f64>,
    pub max_mhz: Option<f64>,
    pub caches: Vec<Cache>,
    pub features: Vec<&'static str>,
    pub level: Option<u8>,
    pub virtualization: Option<&'static str>,
    pub hypervisor: bool,
    pub address_sizes: Option<String>,
    pub vulnerabilities: Vec<(String, String)>,
    pub freq_driver: Option<String>,
    pub governor: Option<String>,
    pub epp: Option<String>,
    pub pl1: Option<f64>,
    pub pl2: Option<f64>,
}

impl CpuInfo {
    pub fn core_count(&self, kind: CoreType) -> usize {
        self.threads
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.core)
            .collect::<BTreeSet<_>>()
            .len()
    }
}

/// (nazwa kodowa, architektura, proces)
type Code = (&'static str, &'static str, &'static str);

fn intel(family: u32, model: u32, stepping: u32) -> Option<Code> {
    if family == 18 {
        return match model {
            0x01 | 0x03 => Some(("Nova Lake", "Coyote Cove / Arctic Wolf", "")),
            _ => None,
        };
    }
    if family != 6 {
        return None;
    }
    Some(match model {
        0x1A | 0x1E | 0x1F | 0x2E => ("Nehalem", "Nehalem", "45 nm"),
        0x25 | 0x2C | 0x2F => ("Westmere", "Westmere", "32 nm"),
        0x2A => ("Sandy Bridge", "Sandy Bridge", "32 nm"),
        0x2D => ("Sandy Bridge-E", "Sandy Bridge", "32 nm"),
        0x3A => ("Ivy Bridge", "Ivy Bridge", "22 nm"),
        0x3E => ("Ivy Bridge-E", "Ivy Bridge", "22 nm"),
        0x3C | 0x45 | 0x46 => ("Haswell", "Haswell", "22 nm"),
        0x3F => ("Haswell-E", "Haswell", "22 nm"),
        0x3D | 0x47 => ("Broadwell", "Broadwell", "14 nm"),
        0x4F | 0x56 => ("Broadwell-E", "Broadwell", "14 nm"),
        0x4E | 0x5E => ("Skylake", "Skylake", "14 nm"),
        0x55 if stepping >= 10 => ("Cooper Lake", "Skylake", "14 nm"),
        0x55 if stepping >= 5 => ("Cascade Lake", "Skylake", "14 nm"),
        0x55 => ("Skylake-X", "Skylake", "14 nm"),
        0x8E if stepping == 10 => ("Coffee Lake-U", "Skylake", "14 nm"),
        0x8E if stepping == 11 => ("Whiskey Lake", "Skylake", "14 nm"),
        0x8E if stepping >= 12 => ("Comet Lake-U", "Skylake", "14 nm"),
        0x9E if stepping >= 10 => ("Coffee Lake", "Skylake", "14 nm"),
        0x8E | 0x9E => ("Kaby Lake", "Skylake", "14 nm"),
        0xA5 | 0xA6 => ("Comet Lake", "Skylake", "14 nm"),
        0x66 => ("Cannon Lake", "Palm Cove", "10 nm"),
        0x7D | 0x7E => ("Ice Lake", "Sunny Cove", "10 nm"),
        0x6A | 0x6C => ("Ice Lake-SP", "Sunny Cove", "10 nm"),
        0xA7 => ("Rocket Lake", "Cypress Cove", "14 nm"),
        0x8C | 0x8D => ("Tiger Lake", "Willow Cove", "10 nm"),
        0x97 | 0x9A => ("Alder Lake", "Golden Cove / Gracemont", "Intel 7"),
        0xBE => ("Alder Lake-N", "Gracemont", "Intel 7"),
        0xB7 | 0xBA | 0xBF => ("Raptor Lake", "Raptor Cove / Gracemont", "Intel 7"),
        0xAA | 0xAC => ("Meteor Lake", "Redwood Cove / Crestmont", "Intel 4"),
        0xC5 | 0xC6 => ("Arrow Lake", "Lion Cove / Skymont", "TSMC N3B"),
        0xB5 => ("Arrow Lake-U", "Redwood Cove / Crestmont", "Intel 3"),
        0xBD => ("Lunar Lake", "Lion Cove / Skymont", "TSMC N3B"),
        0xCC => ("Panther Lake", "Cougar Cove / Darkmont", "Intel 18A"),
        0x8F => ("Sapphire Rapids", "Golden Cove", "Intel 7"),
        0xCF => ("Emerald Rapids", "Raptor Cove", "Intel 7"),
        0xAD | 0xAE => ("Granite Rapids", "Redwood Cove", "Intel 3"),
        0xAF => ("Sierra Forest", "Crestmont", "Intel 3"),
        0x37 | 0x4A | 0x4D => ("Bay Trail", "Silvermont", "22 nm"),
        0x4C => ("Cherry Trail", "Airmont", "14 nm"),
        0x5C => ("Apollo Lake", "Goldmont", "14 nm"),
        0x5F => ("Denverton", "Goldmont", "14 nm"),
        0x7A => ("Gemini Lake", "Goldmont Plus", "14 nm"),
        0x96 => ("Elkhart Lake", "Tremont", "10 nm"),
        0x9C => ("Jasper Lake", "Tremont", "10 nm"),
        _ => return None,
    })
}

fn amd(family: u32, model: u32) -> Option<Code> {
    Some(match (family, model) {
        (0x15, 0x00..=0x01) => ("Zambezi", "Bulldozer", "32 nm"),
        (0x15, 0x02..=0x1F) => ("Vishera / Trinity", "Piledriver", "32 nm"),
        (0x15, 0x30..=0x3F) => ("Kaveri", "Steamroller", "28 nm"),
        (0x15, 0x60..=0x7F) => ("Carrizo / Bristol Ridge", "Excavator", "28 nm"),
        (0x16, 0x00..=0x0F) => ("Kabini", "Jaguar", "28 nm"),
        (0x16, _) => ("Beema", "Puma", "28 nm"),
        (0x17, 0x01) => ("Summit Ridge / Naples", "Zen", "14 nm"),
        (0x17, 0x08) => ("Pinnacle Ridge", "Zen+", "12 nm"),
        (0x17, 0x11) => ("Raven Ridge", "Zen", "14 nm"),
        (0x17, 0x18) => ("Picasso", "Zen+", "12 nm"),
        (0x17, 0x20) => ("Dali", "Zen", "14 nm"),
        (0x17, 0x31) => ("Rome / Castle Peak", "Zen 2", "7 nm"),
        (0x17, 0x60) => ("Renoir", "Zen 2", "7 nm"),
        (0x17, 0x68) => ("Lucienne", "Zen 2", "7 nm"),
        (0x17, 0x71) => ("Matisse", "Zen 2", "7 nm"),
        (0x17, 0x90..=0x91) => ("Van Gogh", "Zen 2", "7 nm"),
        (0x17, 0xA0) => ("Mendocino", "Zen 2", "6 nm"),
        (0x19, 0x01) => ("Milan", "Zen 3", "7 nm"),
        (0x19, 0x08) => ("Chagall", "Zen 3", "7 nm"),
        (0x19, 0x21) => ("Vermeer", "Zen 3", "7 nm"),
        (0x19, 0x40 | 0x44) => ("Rembrandt", "Zen 3+", "6 nm"),
        (0x19, 0x50) => ("Cezanne", "Zen 3", "7 nm"),
        (0x19, 0x11) => ("Genoa", "Zen 4", "5 nm"),
        (0x19, 0x18) => ("Storm Peak", "Zen 4", "5 nm"),
        (0x19, 0x61) => ("Raphael", "Zen 4", "5 nm"),
        (0x19, 0x74) => ("Phoenix", "Zen 4", "4 nm"),
        (0x19, 0x75) => ("Hawk Point", "Zen 4", "4 nm"),
        (0x19, 0x78) => ("Phoenix 2", "Zen 4 / Zen 4c", "4 nm"),
        (0x19, 0xA0) => ("Bergamo / Siena", "Zen 4c", "5 nm"),
        (0x1A, 0x02) => ("Turin", "Zen 5", "4 nm"),
        (0x1A, 0x11) => ("Turin Dense", "Zen 5c", "3 nm"),
        (0x1A, 0x24) => ("Strix Point", "Zen 5 / Zen 5c", "4 nm"),
        (0x1A, 0x44) => ("Granite Ridge", "Zen 5", "4 nm"),
        (0x1A, 0x60) => ("Krackan Point", "Zen 5 / Zen 5c", "4 nm"),
        (0x1A, 0x70) => ("Strix Halo", "Zen 5", "4 nm"),
        _ => return None,
    })
}

/// Flaga z `/proc/cpuinfo` → nazwa pokazywana użytkownikowi.
const FEATURES: &[(&str, &str)] = &[
    ("mmx", "MMX"),
    ("sse", "SSE"),
    ("sse2", "SSE2"),
    ("pni", "SSE3"),
    ("ssse3", "SSSE3"),
    ("sse4_1", "SSE4.1"),
    ("sse4_2", "SSE4.2"),
    ("sse4a", "SSE4a"),
    ("lm", "x86-64"),
    ("aes", "AES"),
    ("pclmulqdq", "CLMUL"),
    ("sha_ni", "SHA"),
    ("rdrand", "RDRAND"),
    ("rdseed", "RDSEED"),
    ("f16c", "F16C"),
    ("fma", "FMA3"),
    ("fma4", "FMA4"),
    ("bmi1", "BMI1"),
    ("bmi2", "BMI2"),
    ("adx", "ADX"),
    ("avx", "AVX"),
    ("avx2", "AVX2"),
    ("avx_vnni", "AVX-VNNI"),
    ("avx512f", "AVX-512F"),
    ("avx512bw", "AVX-512BW"),
    ("avx512cd", "AVX-512CD"),
    ("avx512dq", "AVX-512DQ"),
    ("avx512vl", "AVX-512VL"),
    ("avx512_vnni", "AVX-512 VNNI"),
    ("avx512_bf16", "AVX-512 BF16"),
    ("avx512_fp16", "AVX-512 FP16"),
    ("avx512_vp2intersect", "AVX-512 VP2INTERSECT"),
    ("amx_tile", "AMX"),
    ("rtm", "TSX"),
    ("sgx", "SGX"),
    ("sev", "SEV"),
    ("nx", "NX"),
    ("smep", "SMEP"),
    ("smap", "SMAP"),
    ("vmx", "VT-x"),
    ("svm", "AMD-V"),
    // AArch64
    ("asimd", "NEON"),
    ("sha2", "SHA2"),
    ("crc32", "CRC32"),
    ("atomics", "LSE"),
    ("asimddp", "DotProd"),
    ("sve", "SVE"),
    ("sve2", "SVE2"),
];

/// Poziom mikroarchitektury x86-64 (v1–v4).
fn x86_level(f: &BTreeSet<&str>) -> Option<u8> {
    let all = |l: &[&str]| l.iter().all(|x| f.contains(x));
    if !f.contains("lm") {
        return None;
    }
    let v2 = all(&[
        "cx16", "lahf_lm", "popcnt", "pni", "sse4_1", "sse4_2", "ssse3",
    ]);
    let v3 = v2
        && all(&[
            "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe", "xsave",
        ]);
    let v4 = v3 && all(&["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"]);
    Some(1 + v2 as u8 + v3 as u8 + v4 as u8)
}

fn clean_name(s: &str) -> String {
    let mut s = s
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .replace(" CPU", "")
        .replace(" Processor", "");
    if let Some(i) = s.find(" @ ") {
        s.truncate(i);
    }
    if let Some(i) = s.find(" with ") {
        s.truncate(i);
    }
    // „AMD Ryzen 7 7800X3D 8-Core” → bez dopisku o rdzeniach
    let words: Vec<&str> = s
        .split_whitespace()
        .filter(|w| !w.ends_with("-Core"))
        .collect();
    words.join(" ")
}

pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (n, m) = match s.chars().last()? {
        'K' => (&s[..s.len() - 1], 1u64 << 10),
        'M' => (&s[..s.len() - 1], 1 << 20),
        'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    n.parse::<u64>().ok().map(|x| x * m)
}

/// Poziom, rodzaj, rozmiar, drożność, długość linii i liczba współdzielących wątków.
type CacheKey = (u32, String, u64, u32, u32, usize);

pub fn collect(root: &Root) -> CpuInfo {
    let text = root.read("/proc/cpuinfo").unwrap_or_default();
    let first: BTreeMap<&str, &str> = text
        .lines()
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(a, b)| (a.trim(), b.trim()))
        .collect();
    let get = |k: &str| first.get(k).copied();
    let int = |k: &str| get(k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);

    let (family, model, stepping) = (int("cpu family"), int("model"), int("stepping"));
    let vendor_id = get("vendor_id").unwrap_or("");
    let code = match vendor_id {
        "GenuineIntel" => intel(family, model, stepping),
        "AuthenticAMD" => amd(family, model),
        _ => None,
    };
    let raw_name = get("model name")
        .map(str::to_string)
        .or_else(|| root.read("/sys/firmware/devicetree/base/model"))
        .unwrap_or_else(|| "Nieznany procesor".into());

    let flags: BTreeSet<&str> = get("flags")
        .or(get("Features"))
        .unwrap_or("")
        .split_whitespace()
        .collect();

    let cpu_dir = "/sys/devices/system/cpu";
    let cpus: Vec<(usize, PathBuf)> = root
        .list(cpu_dir)
        .into_iter()
        .filter_map(|p| {
            let n = file_name(&p).strip_prefix("cpu")?.parse().ok()?;
            Some((n, p))
        })
        .collect();

    // Rdzenie E w procesorach hybrydowych Intela mają własny PMU.
    let atom: BTreeSet<usize> = root
        .read("/sys/devices/cpu_atom/cpus")
        .map(|s| parse_cpu_list(&s).into_iter().collect())
        .unwrap_or_default();

    let mut core_ids: Vec<String> = Vec::new();
    let mut packages = BTreeSet::new();
    let mut threads = Vec::new();
    let mut caches: BTreeMap<CacheKey, BTreeSet<String>> = BTreeMap::new();
    for (n, p) in &cpus {
        let topo = p.join("topology");
        let Some(sib) = read(topo.join("thread_siblings_list")) else {
            // Procesor wyłączony (offline) nie ma topologii.
            continue;
        };
        packages.insert(read(topo.join("physical_package_id")).unwrap_or_default());
        let core = core_ids.iter().position(|x| *x == sib).unwrap_or_else(|| {
            core_ids.push(sib);
            core_ids.len() - 1
        });
        threads.push(Thread {
            index: *n,
            core,
            kind: match (atom.is_empty(), atom.contains(n)) {
                (true, _) => CoreType::Uniform,
                (_, true) => CoreType::Efficient,
                _ => CoreType::Performance,
            },
        });
        for c in list(p.join("cache")) {
            if !file_name(&c).starts_with("index") {
                continue;
            }
            let (Some(level), Some(size)) = (
                num::<u32>(c.join("level")),
                read(c.join("size")).and_then(|s| parse_size(&s)),
            ) else {
                continue;
            };
            let shared = read(c.join("shared_cpu_list")).unwrap_or_else(|| n.to_string());
            caches
                .entry((
                    level,
                    read(c.join("type")).unwrap_or_default(),
                    size,
                    num(c.join("ways_of_associativity")).unwrap_or(0),
                    num(c.join("coherency_line_size")).unwrap_or(0),
                    parse_cpu_list(&shared).len(),
                ))
                .or_default()
                .insert(shared);
        }
    }
    if threads.is_empty() {
        let n = text.lines().filter(|l| l.starts_with("processor")).count();
        threads = (0..n)
            .map(|i| Thread {
                index: i,
                core: i,
                kind: CoreType::Uniform,
            })
            .collect();
    }

    let cf = format!("{cpu_dir}/cpu0/cpufreq");
    let khz = |f: &str| {
        cpus.iter()
            .filter_map(|(_, p)| num::<f64>(p.join("cpufreq").join(f)))
            .fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
            .map(|k| k / 1000.0)
    };
    let base_mhz = khz("base_frequency")
        .or_else(|| {
            cpus.iter()
                .filter_map(|(_, p)| num::<f64>(p.join("acpi_cppc/nominal_freq")))
                .filter(|v| *v > 0.0)
                .reduce(f64::max)
        })
        .or_else(|| {
            let s = raw_name.split('@').nth(1)?.trim().to_string();
            s.strip_suffix("GHz")?
                .trim()
                .parse::<f64>()
                .ok()
                .map(|g| g * 1000.0)
        });

    let rapl = "/sys/class/powercap/intel-rapl:0";
    let watts = |f: &str| {
        root.num::<f64>(&format!("{rapl}/{f}"))
            .map(|u| u / 1e6)
            .filter(|w| *w > 0.0 && *w < 4096.0)
    };

    CpuInfo {
        name: clean_name(&raw_name),
        vendor: match vendor_id {
            "GenuineIntel" => "Intel".into(),
            "AuthenticAMD" => "AMD".into(),
            "" => get("CPU implementer").unwrap_or("nieznany").into(),
            v => v.into(),
        },
        codename: code.map(|c| c.0),
        arch: code.map(|c| c.1),
        process: code.map(|c| c.2).filter(|s| !s.is_empty()),
        family,
        model,
        stepping,
        microcode: get("microcode").map(str::to_string),
        sockets: packages.len().max(1),
        cores: core_ids.len().max(1),
        threads,
        base_mhz,
        min_mhz: khz("cpuinfo_min_freq"),
        max_mhz: khz("cpuinfo_max_freq"),
        caches: caches
            .into_iter()
            .map(|((level, kind, size, ways, line, shared), inst)| Cache {
                level,
                kind,
                size,
                ways,
                line,
                shared,
                instances: inst.len(),
            })
            .collect(),
        features: FEATURES
            .iter()
            .filter(|(f, _)| flags.contains(f))
            .map(|(_, n)| *n)
            .collect(),
        level: x86_level(&flags),
        virtualization: if flags.contains("vmx") {
            Some("Intel VT-x")
        } else if flags.contains("svm") {
            Some("AMD-V")
        } else {
            None
        },
        hypervisor: flags.contains("hypervisor"),
        address_sizes: get("address sizes").map(|s| {
            s.replace("bits physical", "bitów fizycznie")
                .replace("bits virtual", "bitów wirtualnie")
        }),
        vulnerabilities: root
            .list("/sys/devices/system/cpu/vulnerabilities")
            .into_iter()
            .filter_map(|p| Some((file_name(&p).replace('_', " "), read(&p)?)))
            .collect(),
        freq_driver: root.read(&format!("{cf}/scaling_driver")),
        governor: root.read(&format!("{cf}/scaling_governor")),
        epp: root.read(&format!("{cf}/energy_performance_preference")),
        pl1: watts("constraint_0_power_limit_uw"),
        pl2: watts("constraint_1_power_limit_uw"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            clean_name("AMD Ryzen 7 7800X3D 8-Core Processor"),
            "AMD Ryzen 7 7800X3D"
        );
        assert_eq!(
            clean_name("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz"),
            "Intel Core i7-9700K"
        );
        assert_eq!(
            clean_name("AMD Ryzen 7 5700U with Radeon Graphics"),
            "AMD Ryzen 7 5700U"
        );
    }

    #[test]
    fn levels() {
        let f = |s: &'static str| x86_level(&s.split(' ').collect());
        assert_eq!(f("lm"), Some(1));
        assert_eq!(f("lm cx16 lahf_lm popcnt pni sse4_1 sse4_2 ssse3"), Some(2));
        assert_eq!(f("asimd"), None);
    }

    #[test]
    fn codenames() {
        assert_eq!(amd(0x19, 0x61).unwrap().1, "Zen 4");
        assert_eq!(intel(6, 0x9E, 13).unwrap().0, "Coffee Lake");
        assert_eq!(intel(6, 0x9E, 9).unwrap().0, "Kaby Lake");
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("32K"), Some(32768));
        assert_eq!(parse_size("98304K"), Some(96 << 20));
        assert_eq!(parse_size("x"), None);
    }
}
