//! Raport tekstowy, który można dołączyć do zgłoszenia lub posta na forum.

use crate::{
    fmt,
    sys::{
        devices::{Device, Status},
        ids,
        smart::Smart,
        Inventory,
    },
};
use std::{collections::HashMap, fmt::Write};

fn title(o: &mut String, t: &str) {
    let _ = writeln!(o, "\n{t}\n{}", "=".repeat(t.chars().count()));
}

fn row(o: &mut String, k: &str, v: impl AsRef<str>) {
    let pad = 28usize.saturating_sub(k.chars().count());
    let _ = writeln!(o, "  {k}{} {}", " ".repeat(pad), v.as_ref());
}

fn opt(o: &mut String, k: &str, v: Option<impl AsRef<str>>) {
    if let Some(v) = v {
        row(o, k, v);
    }
}

/// Nazwa, producent, adres i sterownik. Puste pola są pomijane.
fn device_line(d: &Device) -> String {
    let mut l = d.name.clone();
    if !d.vendor.is_empty() {
        let _ = write!(l, " ({})", ids::short_vendor(&d.vendor));
    }
    if !d.address.is_empty() {
        let _ = write!(l, " [{}]", d.address);
    }
    match d.status {
        Status::NoDriver => l.push_str(" BRAK STEROWNIKA"),
        Status::Disabled => l.push_str(" wyłączone"),
        _ if !d.drivers.is_empty() => {
            let _ = write!(l, " {}", d.drivers.join(", "));
        }
        _ => {}
    }
    l
}

/// `serials` decyduje, czy w raporcie znajdą się numery seryjne.
pub fn text(
    inv: &Inventory,
    smart: &HashMap<String, Result<Smart, String>>,
    sensors: &[crate::sys::sampler::Group],
    serials: bool,
) -> String {
    let mut o = String::from("Raport programu Sprzęcior\n");
    let (b, c) = (&inv.board, &inv.cpu);

    title(&mut o, "System");
    row(&mut o, "System operacyjny", &b.os);
    row(&mut o, "Jądro", &b.kernel);
    opt(&mut o, "Komputer", b.system.as_ref());
    opt(&mut o, "Płyta główna", b.board_name.as_ref());
    opt(
        &mut o,
        "BIOS",
        b.bios_version
            .as_ref()
            .map(|v| format!("{v}, {}", b.bios_date.as_deref().unwrap_or("bez daty"))),
    );

    title(&mut o, "Procesor");
    row(&mut o, "Nazwa", &c.name);
    opt(&mut o, "Nazwa kodowa", c.codename);
    row(
        &mut o,
        "Rdzenie / wątki",
        format!("{} / {}", c.cores, c.threads.len()),
    );
    opt(&mut o, "Taktowanie bazowe", c.base_mhz.map(fmt::mhz));
    opt(&mut o, "Taktowanie maksymalne", c.max_mhz.map(fmt::mhz));
    opt(&mut o, "Mikrokod", c.microcode.as_ref());
    row(&mut o, "Instrukcje", c.features.join(", "));

    title(&mut o, "Pamięć");
    row(&mut o, "Dostępna dla systemu", fmt::bytes_bin(b.mem_total));
    for d in b.smbios.iter().flat_map(|s| &s.dimms) {
        row(
            &mut o,
            &d.locator,
            if d.populated() {
                format!(
                    "{} {}-{} {} {}",
                    fmt::bytes_bin(d.size),
                    d.kind,
                    d.configured.max(d.speed.min(d.configured)),
                    d.manufacturer,
                    d.part
                )
            } else {
                "puste".into()
            },
        );
    }

    for g in &inv.gpus {
        title(
            &mut o,
            &format!("Karta graficzna: {} {}", g.vendor_name, g.name),
        );
        opt(&mut o, "Układ", g.chip.as_ref());
        row(
            &mut o,
            "Identyfikator",
            format!("{:04X}:{:04X}", g.ids.0, g.ids.1),
        );
        opt(&mut o, "VRAM", g.vram.map(fmt::bytes_bin));
        opt(&mut o, "BIOS karty", g.vbios.as_ref());
        opt(&mut o, "Łącze", g.link.text());
        opt(&mut o, "Sterownik", g.driver.as_ref());
        opt(&mut o, "Wersja sterownika", g.driver_version.as_ref());
    }

    for d in &inv.disks {
        title(&mut o, &format!("Dysk {}: {}", d.dev, d.model));
        row(&mut o, "Pojemność", fmt::bytes_dec(d.size));
        opt(&mut o, "Interfejs", d.interface.as_ref());
        opt(&mut o, "Oprogramowanie", d.firmware.as_ref());
        if serials {
            opt(&mut o, "Numer seryjny", d.serial.as_ref());
        }
        match smart.get(&d.dev) {
            Some(Ok(s)) => {
                row(&mut o, "Stan", s.health.label());
                for r in &s.reasons {
                    row(&mut o, "", r);
                }
                opt(&mut o, "Żywotność", s.life.map(|l| format!("{l} %")));
                opt(&mut o, "Czas pracy", s.hours.map(|h| format!("{h} godz.")));
                opt(&mut o, "Zapisano", s.written.map(fmt::bytes_dec));
                for a in &s.attrs {
                    row(&mut o, &format!("  {} {}", a.id, a.name), &a.raw);
                }
            }
            Some(Err(e)) => row(&mut o, "Stan", e),
            None => row(&mut o, "Stan", "nie odczytano S.M.A.R.T."),
        }
    }

    title(&mut o, "Czujniki");
    for g in sensors.iter().filter(|g| g.id != "cpu.threads") {
        let _ = writeln!(o, "  {}", g.name);
        for r in &g.readings {
            row(
                &mut o,
                &format!("  {}", r.label),
                fmt::value(r.kind, r.value),
            );
        }
    }

    title(&mut o, "Urządzenia");
    let mut dev: Vec<_> = inv.devices.iter().filter(|d| !d.hidden).collect();
    dev.sort_by_key(|d| d.category.label());
    let mut last = "";
    for d in dev {
        if d.category.label() != last {
            last = d.category.label();
            let _ = writeln!(o, "  {last}");
        }
        let _ = writeln!(o, "    {}", device_line(d));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::storage::DiskInfo;

    #[test]
    fn serial_numbers_are_optional() {
        let inv = Inventory {
            disks: vec![DiskInfo {
                dev: "sda".into(),
                serial: Some("TAJNY123".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let f = |s| text(&inv, &HashMap::new(), &[], s);
        assert!(f(true).contains("TAJNY123"));
        assert!(!f(false).contains("TAJNY123"));
    }
}
