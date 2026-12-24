//! Dane monitora z bloku EDID.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edid {
    pub code: String,
    pub product: u16,
    pub name: Option<String>,
    pub serial: Option<String>,
    pub year: u16,
    pub week: u8,
    pub width_mm: u32,
    pub height_mm: u32,
    pub preferred: Option<(u32, u32, f64)>,
    pub bpc: Option<u8>,
    pub gamma: Option<f64>,
}

impl Edid {
    pub fn diagonal(&self) -> Option<f64> {
        let (w, h) = (self.width_mm as f64, self.height_mm as f64);
        (w > 0.0 && h > 0.0).then(|| w.hypot(h) / 25.4)
    }

    pub fn ppi(&self) -> Option<f64> {
        let (w, h, _) = self.preferred?;
        Some((w as f64).hypot(h as f64) / self.diagonal()?)
    }

    pub fn title(&self) -> String {
        let vendor = super::ids::pnp(&self.code)
            .map(|v| super::ids::short_vendor(&v))
            .unwrap_or_else(|| self.code.clone());
        match &self.name {
            Some(n) if n.to_lowercase().starts_with(&vendor.to_lowercase()) => n.clone(),
            Some(n) => format!("{vendor} {n}"),
            None => format!("{vendor} {:04X}", self.product),
        }
    }
}

pub fn parse(b: &[u8]) -> Option<Edid> {
    if b.len() < 128 || b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let v = u16::from_be_bytes([b[8], b[9]]);
    let letter = |s: u16| (b'@' + ((v >> s) & 31) as u8) as char;
    let mut e = Edid {
        code: [letter(10), letter(5), letter(0)].iter().collect(),
        product: u16::from_le_bytes([b[10], b[11]]),
        week: b[16],
        year: 1990 + b[17] as u16,
        width_mm: b[21] as u32 * 10,
        height_mm: b[22] as u32 * 10,
        gamma: (b[23] != 255).then(|| (b[23] as f64 + 100.0) / 100.0),
        ..Default::default()
    };
    if b[20] & 0x80 != 0 {
        e.bpc = match (b[20] >> 4) & 7 {
            n @ 1..=6 => Some(4 + n * 2),
            _ => None,
        };
    }
    for d in b[54..126].chunks(18) {
        let w = |lo: usize, hi: usize, sh: u8| d[lo] as u32 | ((d[hi] >> sh) as u32 & 15) << 8;
        if d[0] != 0 || d[1] != 0 {
            if e.preferred.is_some() {
                continue;
            }
            let clock = u16::from_le_bytes([d[0], d[1]]) as f64 * 10_000.0;
            let (hact, hbl) = (w(2, 4, 4), d[3] as u32 | (d[4] as u32 & 15) << 8);
            let (vact, vbl) = (w(5, 7, 4), d[6] as u32 | (d[7] as u32 & 15) << 8);
            let total = (hact + hbl) as f64 * (vact + vbl) as f64;
            if total > 0.0 {
                e.preferred = Some((hact, vact, clock / total));
            }
            // Dokładniejszy wymiar matrycy w milimetrach.
            let (mw, mh) = (w(12, 14, 4), d[13] as u32 | (d[14] as u32 & 15) << 8);
            if mw > 0 && mh > 0 {
                (e.width_mm, e.height_mm) = (mw, mh);
            }
        } else {
            let t = d[5..18]
                .iter()
                .take_while(|c| **c != 0x0A && **c != 0)
                .map(|c| *c as char)
                .collect::<String>();
            let t = t.trim().to_string();
            match d[3] {
                0xFC if !t.is_empty() => e.name = Some(t),
                0xFF if !t.is_empty() => e.serial = Some(t),
                _ => {}
            }
        }
    }
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_block() {
        let mut b = vec![0u8; 128];
        b[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        // „DEL”: 4, 5, 12
        b[8..10].copy_from_slice(&((4u16 << 10) | (5 << 5) | 12).to_be_bytes());
        b[17] = 33;
        b[20] = 0xA5;
        b[23] = 120;
        // 2560×1440 @ 60 Hz: 241,5 MHz, całość 2720×1481
        b[54..72].copy_from_slice(&[
            0x56, 0x5E, 0x00, 0xA0, 0xA0, 0xA0, 0x29, 0x50, 0x30, 0x20, 0x35, 0x00, 0x55, 0x50,
            0x21, 0x00, 0x00, 0x1A,
        ]);
        b[72..90].copy_from_slice(b"\0\0\0\xFC\0DELL U2722D\n ");
        let e = parse(&b).unwrap();
        assert_eq!(e.code, "DEL");
        assert_eq!(e.name.as_deref(), Some("DELL U2722D"));
        let (w, h, r) = e.preferred.unwrap();
        assert_eq!((w, h), (2560, 1440));
        assert!((r - 59.95).abs() < 0.02, "{r}");
        assert_eq!((e.width_mm, e.height_mm), (597, 336));
        assert_eq!(e.bpc, Some(8));
        assert_eq!(e.year, 2023);
        assert!((e.diagonal().unwrap() - 27.0).abs() < 0.1);
        assert!(parse(&b[..100]).is_none());
    }
}
