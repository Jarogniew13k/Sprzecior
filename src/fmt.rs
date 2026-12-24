//! Formatowanie liczb i jednostek po polsku (przecinek dziesiętny).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Temp,
    Fan,
    Volt,
    Power,
    Current,
    Freq,
    Percent,
    Rate,
    Bytes,
    Humidity,
}

pub fn num(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    // „-0,0” wygląda jak błąd, więc zamieniamy na „0,0”.
    let s = if s.starts_with('-') && s.chars().all(|c| matches!(c, '-' | '0' | '.')) {
        s[1..].to_string()
    } else {
        s
    };
    s.replace('.', ",")
}

/// Liczba całkowita z odstępami co trzy cyfry.
pub fn int(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 * 2);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

fn scaled(v: f64, base: f64, units: &[&str]) -> String {
    let mut v = v;
    let mut i = 0;
    while v.abs() >= base * 0.9995 && i + 1 < units.len() {
        v /= base;
        i += 1;
    }
    let dec = if i == 0 || v.abs() >= 99.95 { 0 } else { 1 };
    format!("{} {}", num(v, dec), units[i])
}

/// Pamięć RAM, VRAM, cache: jednostki dwójkowe.
pub fn bytes_bin(v: u64) -> String {
    let s = scaled(v as f64, 1024.0, &["B", "KiB", "MiB", "GiB", "TiB"]);
    s.replace(",0 ", " ")
}

/// Pojemność dysków: jednostki dziesiętne, jak na etykiecie producenta.
pub fn bytes_dec(v: u64) -> String {
    let s = scaled(v as f64, 1000.0, &["B", "kB", "MB", "GB", "TB", "PB"]);
    s.replace(",0 ", " ")
}

pub fn rate(v: f64) -> String {
    scaled(v, 1000.0, &["B/s", "kB/s", "MB/s", "GB/s"])
}

pub fn mhz(v: f64) -> String {
    if v >= 1000.0 {
        format!("{} GHz", num(v / 1000.0, 2))
    } else {
        format!("{} MHz", num(v, 0))
    }
}

pub fn value(kind: Kind, v: f64) -> String {
    match kind {
        Kind::Temp => format!("{} °C", num(v, 0)),
        Kind::Fan => format!("{} obr./min", num(v, 0)),
        Kind::Volt => format!("{} V", num(v, 3)),
        Kind::Power => format!("{} W", num(v, 1)),
        Kind::Current => format!("{} A", num(v, 2)),
        Kind::Freq => format!("{} MHz", num(v, 0)),
        Kind::Percent => format!("{} %", num(v, 0)),
        Kind::Rate => rate(v),
        Kind::Bytes => bytes_bin(v.max(0.0) as u64),
        Kind::Humidity => format!("{} % RH", num(v, 0)),
    }
}

pub fn duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} godz.")
    } else if h > 0 {
        format!("{h} godz. {m} min")
    } else {
        format!("{m} min")
    }
}

/// Polska odmiana: 1 rdzeń, 2 rdzenie, 5 rdzeni.
pub fn plural<'a>(n: u64, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match (n, n % 10, n % 100) {
        (1, _, _) => one,
        (_, 2..=4, h) if !(12..=14).contains(&h) => few,
        _ => many,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units() {
        assert_eq!(bytes_bin(32 << 30), "32 GiB");
        assert_eq!(bytes_bin(1536 << 20), "1,5 GiB");
        assert_eq!(bytes_dec(1_000_204_886_016), "1 TB");
        assert_eq!(bytes_dec(512_110_190_592), "512 GB");
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(12_340_000.0), "12,3 MB/s");
        assert_eq!(value(Kind::Temp, 54.4), "54 °C");
        assert_eq!(num(-0.01, 1), "0,0");
        assert_eq!(int(1234567), "1\u{202f}234\u{202f}567");
    }

    #[test]
    fn declension() {
        let f = |n| plural(n, "rdzeń", "rdzenie", "rdzeni");
        assert_eq!(
            [f(1), f(2), f(5), f(12), f(22), f(25), f(112)],
            ["rdzeń", "rdzenie", "rdzeni", "rdzeni", "rdzenie", "rdzeni", "rdzeni"]
        );
    }
}
