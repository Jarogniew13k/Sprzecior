//! Dekoder tablic SMBIOS (`/sys/firmware/dmi/tables/DMI`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dimm {
    pub locator: String,
    pub bank: String,
    pub size: u64,
    pub kind: String,
    pub form: String,
    pub speed: u32,
    pub configured: u32,
    pub manufacturer: String,
    pub part: String,
    pub serial: String,
    pub ranks: u8,
    pub data_width: u16,
    pub total_width: u16,
    pub millivolts: u16,
}

impl Dimm {
    pub fn populated(&self) -> bool {
        self.size > 0
    }
    pub fn ecc(&self) -> bool {
        self.data_width > 0 && self.total_width > self.data_width
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub used: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Smbios {
    pub dimms: Vec<Dimm>,
    pub slots: Vec<Slot>,
    pub max_capacity: u64,
    pub cpu_socket: Option<String>,
    pub external_clock: u16,
    pub board_serial: Option<String>,
    pub system_serial: Option<String>,
}

struct Rec<'a> {
    kind: u8,
    data: &'a [u8],
    strings: Vec<String>,
}

impl Rec<'_> {
    fn u8(&self, o: usize) -> u8 {
        self.data.get(o).copied().unwrap_or(0)
    }
    fn u16(&self, o: usize) -> u16 {
        u16::from_le_bytes([self.u8(o), self.u8(o + 1)])
    }
    fn u32(&self, o: usize) -> u32 {
        self.u16(o) as u32 | (self.u16(o + 2) as u32) << 16
    }
    fn u64(&self, o: usize) -> u64 {
        self.u32(o) as u64 | (self.u32(o + 4) as u64) << 32
    }
    fn str(&self, o: usize) -> String {
        let i = self.u8(o) as usize;
        let s = i
            .checked_sub(1)
            .and_then(|i| self.strings.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        match s.to_ascii_lowercase().as_str() {
            "unknown"
            | "not specified"
            | "to be filled by o.e.m."
            | "default string"
            | "none"
            | "no dimm"
            | "[empty]"
            | "undefined" => String::new(),
            _ => s.to_string(),
        }
    }
}

fn records(b: &[u8]) -> Vec<Rec<'_>> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 4 <= b.len() {
        let (kind, len) = (b[p], b[p + 1] as usize);
        if len < 4 || p + len > b.len() {
            break;
        }
        let data = &b[p..p + len];
        let mut q = p + len;
        let mut strings = Vec::new();
        // Napisy kończą się podwójnym zerem.
        loop {
            let Some(n) = b.get(q..).and_then(|r| r.iter().position(|c| *c == 0)) else {
                q = b.len();
                break;
            };
            if n == 0 {
                q += if strings.is_empty() { 2 } else { 1 };
                break;
            }
            strings.push(String::from_utf8_lossy(&b[q..q + n]).into_owned());
            q += n + 1;
        }
        out.push(Rec {
            kind,
            data,
            strings,
        });
        if kind == 127 {
            break;
        }
        p = q;
    }
    out
}

fn mem_type(t: u8) -> String {
    match t {
        0x0F => "SDRAM",
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        _ => "",
    }
    .into()
}

fn form_factor(f: u8) -> String {
    match f {
        0x09 => "DIMM",
        0x0B => "wlutowana",
        0x0D => "SO-DIMM",
        0x0F => "FB-DIMM",
        0x10 => "układ na płycie",
        0x11 => "CAMM",
        _ => "",
    }
    .into()
}

fn dimm(r: &Rec) -> Dimm {
    let size = match r.u16(0x0C) {
        0 | 0xFFFF => 0,
        0x7FFF => (r.u32(0x1C) as u64 & 0x7FFF_FFFF) << 20,
        s if s & 0x8000 != 0 => (s as u64 & 0x7FFF) << 10,
        s => (s as u64) << 20,
    };
    // 0xFFFF oznacza „patrz pole rozszerzone” (moduły powyżej 65 GT/s).
    let speed = |o: usize, ext: usize| match r.u16(o) {
        0xFFFF => r.u32(ext),
        s => s as u32,
    };
    let clean = |v: u16| if v == 0xFFFF { 0 } else { v };
    Dimm {
        locator: r.str(0x10),
        bank: r.str(0x11),
        size,
        kind: mem_type(r.u8(0x12)),
        form: form_factor(r.u8(0x0E)),
        speed: speed(0x15, 0x54),
        configured: speed(0x20, 0x58),
        manufacturer: r.str(0x17),
        serial: r.str(0x18),
        part: r.str(0x1A),
        ranks: r.u8(0x1B) & 0x0F,
        total_width: clean(r.u16(0x08)),
        data_width: clean(r.u16(0x0A)),
        millivolts: r.u16(0x26),
    }
}

pub fn parse(b: &[u8]) -> Smbios {
    let mut s = Smbios::default();
    let some = |x: String| (!x.is_empty()).then_some(x);
    for r in records(b) {
        match r.kind {
            1 if s.system_serial.is_none() => s.system_serial = some(r.str(0x07)),
            2 if s.board_serial.is_none() => s.board_serial = some(r.str(0x07)),
            4 if s.cpu_socket.is_none() => {
                s.cpu_socket = some(r.str(0x04));
                s.external_clock = r.u16(0x12);
            }
            9 => s.slots.push(Slot {
                name: r.str(0x04),
                used: match r.u8(0x07) {
                    3 => Some(false),
                    4 => Some(true),
                    _ => None,
                },
            }),
            // Use = 3: pamięć systemowa
            16 if r.u8(0x05) == 3 => {
                s.max_capacity += match r.u32(0x07) {
                    0x8000_0000 => r.u64(0x0F),
                    kb => (kb as u64) << 10,
                }
            }
            17 => s.dimms.push(dimm(&r)),
            _ => {}
        }
    }
    s
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn rec(kind: u8, body: &[u8], strings: &[&str]) -> Vec<u8> {
        let mut v = vec![kind, body.len() as u8 + 4, 0, 0];
        v.extend(body);
        for s in strings {
            v.extend(s.as_bytes());
            v.push(0);
        }
        if strings.is_empty() {
            v.push(0);
        }
        v.push(0);
        v
    }

    #[test]
    fn decodes_dimm() {
        let mut body = vec![0u8; 0x54 - 4];
        let mut set = |o: usize, b: &[u8]| body[o - 4..o - 4 + b.len()].copy_from_slice(b);
        set(0x08, &64u16.to_le_bytes());
        set(0x0A, &64u16.to_le_bytes());
        set(0x0C, &16384u16.to_le_bytes());
        set(0x0E, &[0x09, 0, 1, 2, 0x22]);
        set(0x15, &6000u16.to_le_bytes());
        set(0x17, &[3, 0, 0, 4, 1]);
        set(0x20, &6000u16.to_le_bytes());
        set(0x26, &1350u16.to_le_bytes());
        let mut t = rec(16, &[3, 3, 3, 0, 0, 0, 8, 0, 0, 2, 0], &[]);
        t.extend(rec(
            17,
            &body,
            &["DIMM_A2", "BANK 1", "G.Skill", "F5-6000J3038F16G"],
        ));
        let mut empty = vec![0u8; 0x54 - 4];
        empty[0x10 - 4] = 1;
        t.extend(rec(17, &empty, &["DIMM_A1"]));
        t.extend(rec(127, &[], &[]));
        let s = parse(&t);
        assert_eq!(s.dimms.len(), 2);
        let d = &s.dimms[0];
        assert_eq!(d.size, 16 << 30);
        assert_eq!((d.kind.as_str(), d.form.as_str()), ("DDR5", "DIMM"));
        assert_eq!((d.speed, d.configured, d.millivolts), (6000, 6000, 1350));
        assert_eq!(d.part, "F5-6000J3038F16G");
        assert!(!d.ecc() && d.populated());
        assert!(!s.dimms[1].populated());
        assert_eq!(s.dimms[1].locator, "DIMM_A1");
        assert_eq!(s.max_capacity, 128 << 30);
    }

    #[test]
    fn survives_garbage() {
        parse(&[]);
        parse(&[17, 3, 0]);
        parse(&[17, 200, 0, 0, 1]);
        parse(&[17, 4, 0, 0, b'a', b'b']);
        parse(&vec![0xFF; 4096]);
    }
}
