//! Interpretacja wyniku `smartctl -j -x` i ocena stanu dysku.

use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Health {
    #[default]
    Unknown,
    Good,
    Caution,
    Bad,
}

impl Health {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Brak danych",
            Self::Good => "Dobry",
            Self::Caution => "Uwaga",
            Self::Bad => "Zły",
        }
    }
    pub fn css(self) -> &'static str {
        match self {
            Self::Unknown => "neutral",
            Self::Good => "good",
            Self::Caution => "caution",
            Self::Bad => "bad",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Attr {
    pub id: String,
    pub name: String,
    pub value: Option<u32>,
    pub worst: Option<u32>,
    pub thresh: Option<u32>,
    pub raw: String,
    pub health: Health,
}

#[derive(Clone, Debug, Default)]
pub struct Smart {
    pub health: Health,
    pub reasons: Vec<String>,
    pub life: Option<u8>,
    pub temp: Option<f64>,
    pub hours: Option<u64>,
    pub cycles: Option<u64>,
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub standard: Option<String>,
    pub interface: Option<String>,
    pub rpm: Option<u64>,
    pub form: Option<String>,
    pub features: Vec<&'static str>,
    pub attrs: Vec<Attr>,
    pub nvme: bool,
}

/// Polskie nazwy atrybutów ATA; dla nieznanych zostaje nazwa ze smartctl.
fn ata_name(id: u64) -> Option<&'static str> {
    Some(match id {
        1 => "Częstość błędów odczytu",
        2 => "Wydajność dysku",
        3 => "Czas rozpędzania talerzy",
        4 => "Liczba uruchomień i zatrzymań",
        5 => "Realokowane sektory",
        7 => "Częstość błędów pozycjonowania",
        8 => "Wydajność pozycjonowania",
        9 => "Czas pracy (godziny)",
        10 => "Ponowne próby rozpędzenia",
        11 => "Ponowne próby kalibracji",
        12 => "Liczba włączeń zasilania",
        170 => "Dostępna przestrzeń zapasowa",
        171 => "Błędy programowania",
        172 => "Błędy kasowania",
        173 => "Średnia liczba kasowań bloku",
        174 => "Nagłe utraty zasilania",
        175 => "Błąd ochrony przed utratą zasilania",
        177 => "Zużycie komórek (wear leveling)",
        179 => "Wykorzystane bloki zapasowe",
        180 => "Pozostałe bloki zapasowe",
        181 => "Błędy programowania (łącznie)",
        182 => "Błędy kasowania (łącznie)",
        183 => "Obniżenia prędkości SATA",
        184 => "Błędy typu end-to-end",
        187 => "Zgłoszone błędy nienaprawialne",
        188 => "Przekroczenia czasu poleceń",
        189 => "Zapisy na zbyt dużej wysokości",
        190 => "Temperatura przepływu powietrza",
        191 => "Wstrząsy podczas pracy",
        192 => "Awaryjne parkowania głowic",
        193 => "Cykle ładowania głowic",
        194 => "Temperatura",
        195 => "Błędy skorygowane przez ECC",
        196 => "Zdarzenia realokacji",
        197 => "Sektory oczekujące na realokację",
        198 => "Sektory nienaprawialne",
        199 => "Błędy CRC magistrali",
        200 => "Częstość błędów zapisu",
        202 => "Pozostała żywotność",
        206 => "Częstość błędów zapisu",
        210 => "Udane odzyskania RAIN",
        230 => "Wskaźnik zużycia",
        231 => "Pozostała żywotność SSD",
        232 => "Dostępne bloki zapasowe",
        233 => "Wskaźnik zużycia nośnika",
        235 => "Odzyskania po utracie zasilania",
        240 => "Czas pracy głowic",
        241 => "Zapisane dane",
        242 => "Odczytane dane",
        246 => "Zapisane sektory (host)",
        247 => "Zapisane strony (host)",
        248 => "Zapisane strony (kontroler)",
        249 => "Zapisy w pamięci NAND",
        254 => "Ochrona przed upadkiem",
        _ => return None,
    })
}

fn total(name: &str, raw: u64, block: u64) -> Option<u64> {
    let mul = if name.contains("32MiB") {
        32 << 20
    } else if name.contains("GiB") {
        1 << 30
    } else if name.contains("GB") {
        1_000_000_000
    } else if name.contains("LBA") || name.contains("Sector") {
        block
    } else {
        return None;
    };
    raw.checked_mul(mul)
}

pub fn parse(j: &Value) -> Result<Smart, String> {
    let s = |p: &str| j.pointer(p).and_then(Value::as_str).map(str::to_string);
    let n = |p: &str| j.pointer(p).and_then(Value::as_u64);
    let b = |p: &str| j.pointer(p).and_then(Value::as_bool);

    let mut r = Smart {
        serial: s("/serial_number"),
        firmware: s("/firmware_version"),
        standard: s("/ata_version/string")
            .or_else(|| s("/nvme_version/string").map(|v| format!("NVMe {v}"))),
        interface: s("/interface_speed/current/string").map(|c| {
            let max = s("/interface_speed/max/string").unwrap_or_else(|| c.clone());
            let f = |x: &str| x.replace('.', ",");
            if c == max {
                format!("SATA {}", f(&c))
            } else {
                format!("SATA {} (maks. {})", f(&c), f(&max))
            }
        }),
        rpm: n("/rotation_rate").filter(|x| *x > 1),
        form: s("/form_factor/name").map(|x| x.replace(" inches", "″").replace('.', ",")),
        temp: j.pointer("/temperature/current").and_then(Value::as_f64),
        hours: n("/power_on_time/hours"),
        cycles: n("/power_cycle_count"),
        ..Default::default()
    };
    for (p, name) in [
        ("/smart_support/enabled", "S.M.A.R.T."),
        ("/trim/supported", "TRIM"),
        ("/write_cache/enabled", "Bufor zapisu"),
        ("/read_lookahead/enabled", "Odczyt z wyprzedzeniem"),
        ("/ata_apm/enabled", "APM"),
        ("/ata_aam/enabled", "AAM"),
    ] {
        if b(p) == Some(true) {
            r.features.push(name);
        }
    }

    let mut worst = Health::Unknown;
    let mut flag = |h: Health, why: Option<String>, reasons: &mut Vec<String>| {
        worst = worst.max(h);
        reasons.extend(why);
    };

    if let Some(l) = j.get("nvme_smart_health_information_log") {
        r.nvme = true;
        nvme(l, &mut r, &mut flag);
    } else if let Some(t) = j
        .pointer("/ata_smart_attributes/table")
        .and_then(Value::as_array)
    {
        let block = n("/logical_block_size").unwrap_or(512);
        ata(t, block, &mut r, &mut flag);
    } else if j.get("smart_status").is_none() {
        let msg = j
            .pointer("/smartctl/messages/0/string")
            .and_then(Value::as_str);
        return Err(match msg {
            Some(m) => format!("Dysk nie udostępnia danych S.M.A.R.T. ({m})"),
            None => "Dysk nie udostępnia danych S.M.A.R.T.".into(),
        });
    }

    // smartctl 7.4+ podaje zużycie wprost, niezależnie od producenta.
    if let Some(u) = n("/endurance_used/current_percent") {
        r.life = Some(100u64.saturating_sub(u) as u8);
    }
    if let Some(l) = r.life {
        if l <= 10 {
            let why = format!("Pozostało {l} % żywotności");
            flag(Health::Caution, Some(why), &mut r.reasons);
        }
    }
    match b("/smart_status/passed") {
        Some(true) => flag(Health::Good, None, &mut r.reasons),
        Some(false) => flag(
            Health::Bad,
            Some("Dysk sam zgłasza zbliżającą się awarię".into()),
            &mut r.reasons,
        ),
        None => {}
    }
    r.health = worst;
    Ok(r)
}

type Flag<'a> = dyn FnMut(Health, Option<String>, &mut Vec<String>) + 'a;

fn ata(t: &[Value], block: u64, r: &mut Smart, flag: &mut Flag) {
    for a in t {
        let g = |k: &str| a.get(k).and_then(Value::as_u64);
        let id = g("id").unwrap_or(0);
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        let raw = a.pointer("/raw/value").and_then(Value::as_u64).unwrap_or(0);
        let (value, thresh) = (g("value").unwrap_or(0), g("thresh").unwrap_or(0));
        let prefail = a.pointer("/flags/prefailure").and_then(Value::as_bool) == Some(true);
        let title = ata_name(id)
            .map(str::to_string)
            .unwrap_or_else(|| name.replace('_', " "));

        let mut health = Health::Good;
        if prefail && thresh > 0 && value <= thresh {
            health = Health::Bad;
            flag(
                Health::Bad,
                Some(format!("„{title}” poniżej progu producenta")),
                &mut r.reasons,
            );
        } else if matches!(id, 5 | 197 | 198) && raw & 0xFFFF_FFFF > 0 {
            health = Health::Caution;
            flag(
                Health::Caution,
                Some(format!("{title}: {}", raw & 0xFFFF_FFFF)),
                &mut r.reasons,
            );
        } else {
            flag(Health::Good, None, &mut r.reasons);
        }
        // Znormalizowana wartość tych atrybutów to pozostały procent życia.
        let life_attr = matches!(id, 202 | 231 | 233 | 177 | 173 | 169)
            && ["Life", "Wear", "Remain", "Wearout", "Lifetime"]
                .iter()
                .any(|k| name.contains(k));
        if r.life.is_none() && r.rpm.is_none() && life_attr && (1..=100).contains(&value) {
            r.life = Some(value as u8);
        }
        match id {
            241 | 246 if r.written.is_none() => r.written = total(name, raw, block),
            242 if r.read.is_none() => r.read = total(name, raw, block),
            _ => {}
        }
        r.attrs.push(Attr {
            id: format!("{id:02X}"),
            name: title,
            value: Some(value as u32),
            worst: g("worst").map(|x| x as u32),
            thresh: Some(thresh as u32),
            raw: a
                .pointer("/raw/string")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| raw.to_string()),
            health,
        });
    }
}

fn nvme(l: &Value, r: &mut Smart, flag: &mut Flag) {
    let g = |k: &str| l.get(k).and_then(Value::as_u64);
    let warn = g("critical_warning").unwrap_or(0);
    let used = g("percentage_used").unwrap_or(0);
    let (spare, spare_min) = (g("available_spare"), g("available_spare_threshold"));
    let media = g("media_errors").unwrap_or(0);
    // Jednostka danych NVMe to 1000 bloków po 512 bajtów.
    let units = |k: &str| g(k).and_then(|x| x.checked_mul(512_000));
    r.life = Some(100u64.saturating_sub(used) as u8);
    r.read = units("data_units_read");
    r.written = units("data_units_written");
    r.hours = r.hours.or_else(|| g("power_on_hours"));
    r.cycles = r.cycles.or_else(|| g("power_cycles"));
    r.temp = r
        .temp
        .or_else(|| l.get("temperature").and_then(Value::as_f64));

    for (bit, why) in [
        (0, "Kończą się bloki zapasowe"),
        (1, "Temperatura poza zakresem"),
        (2, "Spadek niezawodności nośnika"),
        (3, "Nośnik przeszedł w tryb tylko do odczytu"),
        (4, "Awaria podtrzymania pamięci ulotnej"),
    ] {
        if warn >> bit & 1 == 1 {
            let h = if bit == 1 {
                Health::Caution
            } else {
                Health::Bad
            };
            flag(h, Some(why.into()), &mut r.reasons);
        }
    }
    let spare_bad = matches!((spare, spare_min), (Some(a), Some(b)) if a < b);
    if spare_bad && warn & 1 == 0 {
        flag(
            Health::Bad,
            Some("Kończą się bloki zapasowe".into()),
            &mut r.reasons,
        );
    }
    if media > 0 {
        flag(
            Health::Caution,
            Some(format!("Błędy integralności danych: {media}")),
            &mut r.reasons,
        );
    }
    flag(Health::Good, None, &mut r.reasons);

    let int = |k: &str| g(k).map(crate::fmt::int);
    let pct = |v: Option<u64>| v.map(|x| format!("{x} %"));
    let bytes = |v: Option<u64>| v.map(crate::fmt::bytes_dec);
    let min = |k: &str| g(k).map(|x| format!("{x} min"));
    let rows: Vec<(&str, Option<String>, Health)> = vec![
        (
            "Ostrzeżenie krytyczne",
            Some(format!("0x{warn:02X}")),
            if warn == 0 { Health::Good } else { Health::Bad },
        ),
        (
            "Temperatura",
            g("temperature").map(|t| format!("{t} °C")),
            if warn & 2 == 0 {
                Health::Good
            } else {
                Health::Caution
            },
        ),
        (
            "Dostępna przestrzeń zapasowa",
            pct(spare),
            if spare_bad { Health::Bad } else { Health::Good },
        ),
        ("Próg przestrzeni zapasowej", pct(spare_min), Health::Good),
        (
            "Zużycie nośnika",
            pct(Some(used)),
            if used >= 90 {
                Health::Caution
            } else {
                Health::Good
            },
        ),
        ("Odczytane dane", bytes(r.read), Health::Good),
        ("Zapisane dane", bytes(r.written), Health::Good),
        ("Polecenia odczytu", int("host_reads"), Health::Good),
        ("Polecenia zapisu", int("host_writes"), Health::Good),
        (
            "Czas zajętości kontrolera",
            min("controller_busy_time"),
            Health::Good,
        ),
        (
            "Liczba włączeń zasilania",
            int("power_cycles"),
            Health::Good,
        ),
        ("Czas pracy (godziny)", int("power_on_hours"), Health::Good),
        (
            "Nagłe utraty zasilania",
            int("unsafe_shutdowns"),
            Health::Good,
        ),
        (
            "Błędy integralności danych",
            int("media_errors"),
            if media > 0 {
                Health::Caution
            } else {
                Health::Good
            },
        ),
        (
            "Wpisy w dzienniku błędów",
            int("num_err_log_entries"),
            Health::Good,
        ),
        (
            "Czas z ostrzeżeniem o temperaturze",
            min("warning_temp_time"),
            Health::Good,
        ),
        (
            "Czas w temperaturze krytycznej",
            min("critical_comp_time"),
            Health::Good,
        ),
    ];
    r.attrs = rows
        .into_iter()
        .enumerate()
        .filter_map(|(i, (name, raw, health))| {
            Some(Attr {
                id: format!("{:02X}", i + 1),
                name: name.into(),
                raw: raw?,
                health,
                ..Default::default()
            })
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn attr(id: u64, name: &str, value: u64, thresh: u64, raw: u64, pre: bool) -> Value {
        json!({"id": id, "name": name, "value": value, "worst": value, "thresh": thresh,
               "flags": {"prefailure": pre}, "raw": {"value": raw, "string": raw.to_string()}})
    }

    fn disk(passed: bool, t: Vec<Value>) -> Smart {
        parse(
            &json!({"smart_status": {"passed": passed}, "logical_block_size": 512,
                      "ata_smart_attributes": {"table": t}}),
        )
        .unwrap()
    }

    #[test]
    fn healthy_ssd() {
        let s = disk(
            true,
            vec![
                attr(5, "Reallocated_Sector_Ct", 100, 10, 0, true),
                attr(177, "Wear_Leveling_Count", 93, 0, 120, true),
                attr(241, "Total_LBAs_Written", 99, 0, 2_000_000_000, false),
            ],
        );
        assert_eq!(s.health, Health::Good);
        assert_eq!(s.life, Some(93));
        assert_eq!(s.written, Some(1_024_000_000_000));
        assert!(s.reasons.is_empty());
    }

    #[test]
    fn pending_sectors_mean_caution() {
        let s = disk(
            true,
            vec![attr(197, "Current_Pending_Sector", 200, 0, 8, false)],
        );
        assert_eq!(s.health, Health::Caution);
        assert_eq!(s.reasons.len(), 1);
    }

    #[test]
    fn below_threshold_means_bad() {
        let s = disk(
            true,
            vec![attr(5, "Reallocated_Sector_Ct", 5, 36, 900, true)],
        );
        assert_eq!(s.health, Health::Bad);
        assert_eq!(disk(false, vec![]).health, Health::Bad);
    }

    #[test]
    fn nvme_log() {
        let s = parse(&json!({"smart_status": {"passed": true},
            "nvme_smart_health_information_log": {"critical_warning": 0, "temperature": 41,
              "available_spare": 100, "available_spare_threshold": 10, "percentage_used": 3,
              "data_units_written": 10_000_000u64, "power_on_hours": 4000, "media_errors": 0}}))
        .unwrap();
        assert_eq!(
            (s.health, s.life, s.temp),
            (Health::Good, Some(97), Some(41.0))
        );
        assert_eq!(s.written, Some(5_120_000_000_000));
    }

    #[test]
    fn no_smart_support() {
        assert!(parse(&json!({"smartctl": {"messages": [{"string": "x"}]}})).is_err());
    }
}
