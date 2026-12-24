//! Fabryczne parametry modułów RAM zapisane w pamięci SPD.
//!
//! Jądro udostępnia je przez sterowniki `ee1004` (DDR4) i `spd5118` (DDR5).

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spd {
    pub bus: String,
    pub kind: &'static str,
    pub part: String,
    pub mts: u32,
    pub cl: u32,
    pub trcd: u32,
    pub trp: u32,
    pub tras: u32,
    pub made: Option<(u16, u8)>,
}

fn bcd(b: u8) -> Option<u8> {
    let (h, l) = (b >> 4, b & 15);
    (h < 10 && l < 10 && b != 0).then_some(h * 10 + l)
}

fn text(b: &[u8]) -> String {
    b.iter()
        .take_while(|c| **c != 0 && **c != 0xFF)
        .filter(|c| c.is_ascii_graphic() || **c == b' ')
        .map(|c| *c as char)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Zaokrąglenie JEDEC: czas w ps → liczba taktów.
fn clocks(ps: i64, tck: i64) -> u32 {
    ((ps * 1000 / tck + 974) / 1000).max(0) as u32
}

fn rate(tck: i64) -> u32 {
    // Nominalne prędkości są wielokrotnością 400/3 (DDR4) lub 400 MT/s (DDR5).
    (2_000_000.0 / tck as f64).round() as u32
}

fn nominal(mts: u32, known: &[u32]) -> u32 {
    known
        .iter()
        .copied()
        .find(|k| k.abs_diff(mts) * 100 <= *k)
        .unwrap_or(mts)
}

pub fn decode(b: &[u8]) -> Option<Spd> {
    let made = |y: usize| Some((2000 + bcd(*b.get(y)?)? as u16, bcd(*b.get(y + 1)?)?));
    match b.get(2)? {
        0x0C if b.len() >= 384 => {
            let t = |mtb: usize, ftb: usize| b[mtb] as i64 * 125 + b[ftb] as i8 as i64;
            let tck = t(18, 125);
            if tck <= 0 {
                return None;
            }
            let tras = (((b[27] & 15) as i64) << 8 | b[28] as i64) * 125;
            Some(Spd {
                kind: "DDR4",
                part: text(&b[329..349]),
                mts: nominal(rate(tck), &[1600, 1866, 2133, 2400, 2666, 2933, 3200]),
                cl: clocks(t(24, 123), tck),
                trcd: clocks(t(25, 122), tck),
                trp: clocks(t(26, 121), tck),
                tras: clocks(tras, tck),
                made: made(323),
                ..Default::default()
            })
        }
        0x12 if b.len() >= 551 => {
            let t = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as i64;
            let tck = t(20);
            if tck <= 0 {
                return None;
            }
            // CL w DDR5 jest zawsze parzyste.
            let cl = clocks(t(30), tck);
            Some(Spd {
                kind: "DDR5",
                part: text(&b[521..551]),
                mts: nominal(
                    rate(tck),
                    &[4000, 4400, 4800, 5200, 5600, 6000, 6400, 6800, 7200, 8000],
                ),
                cl: cl + cl % 2,
                trcd: clocks(t(32), tck),
                trp: clocks(t(34), tck),
                tras: clocks(t(36), tck),
                made: made(515),
                ..Default::default()
            })
        }
        _ => None,
    }
}

pub fn collect(root: &Root) -> Vec<Spd> {
    ["ee1004", "spd5118"]
        .iter()
        .flat_map(|d| root.list(&format!("/sys/bus/i2c/drivers/{d}")))
        .filter_map(|p| {
            let mut s = decode(&fs::read(p.join("eeprom")).ok()?)?;
            s.bus = file_name(&p);
            Some(s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddr4_3200_22() {
        let mut b = vec![0u8; 512];
        b[2] = 0x0C;
        b[18] = 5; // 625 ps
        b[24] = 110; // 13,75 ns
        b[25] = 110;
        b[26] = 110;
        b[28] = 0; // tRAS 32 ns = 256 MTB
        b[27] = 1;
        b[323] = 0x21;
        b[324] = 0x34;
        b[329..340].copy_from_slice(b"M378A1K43EB");
        let s = decode(&b).unwrap();
        assert_eq!((s.mts, s.cl, s.trcd, s.trp, s.tras), (3200, 22, 22, 22, 52));
        assert_eq!(s.part, "M378A1K43EB");
        assert_eq!(s.made, Some((2021, 34)));
    }

    #[test]
    fn ddr5_4800_40() {
        let mut b = vec![0u8; 1024];
        b[2] = 0x12;
        let mut w = |o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        w(20, 416);
        w(30, 16000);
        w(32, 16000);
        w(34, 16000);
        w(36, 32000);
        let s = decode(&b).unwrap();
        assert_eq!((s.mts, s.cl, s.trcd, s.trp, s.tras), (4800, 40, 39, 39, 77));
    }

    #[test]
    fn rejects_short() {
        assert!(decode(&[]).is_none());
        assert!(decode(&[0, 0, 0x0C]).is_none());
        assert!(decode(&vec![0u8; 512]).is_none());
    }
}
