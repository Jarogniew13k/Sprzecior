//! Płyta główna, BIOS i pamięć: karty Mainboard, Memory i SPD z CPU-Z.

use super::{layout, widgets::*, Change, Ctx, Page, Width};
use crate::{
    fmt,
    sys::{ids, memory::BoardInfo, smbios::Dimm},
};
use adw::prelude::*;
use std::rc::Rc;

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    let p = Page::new(
        ctx,
        "Płyta i pamięć",
        &[Change::Inventory, Change::Smbios, Change::Width],
        build,
    );
    p.add_unlock_banner(
        ctx,
        "Dane o gniazdach i modułach RAM wymagają uprawnień administratora",
        |c| c.inv().board.smbios.is_none(),
    );
    p
}

fn dimm_speed(d: &Dimm) -> u32 {
    if d.configured > 0 {
        d.configured
    } else {
        d.speed
    }
}

/// „31 GiB DDR5-6000, 2 moduły”
pub fn memory_summary(b: &BoardInfo) -> String {
    let used: Vec<&Dimm> = b
        .smbios
        .iter()
        .flat_map(|s| &s.dimms)
        .filter(|d| d.populated())
        .collect();
    if let Some(d) = used.first() {
        let total: u64 = used.iter().map(|d| d.size).sum();
        let n = used.len() as u64;
        return format!(
            "{} {}-{}, {n} {}",
            fmt::bytes_bin(total),
            d.kind,
            dimm_speed(d),
            fmt::plural(n, "moduł", "moduły", "modułów")
        );
    }
    let kind = b
        .spd
        .first()
        .map(|s| format!(" {}", s.kind))
        .unwrap_or_default();
    format!("{}{kind} dostępne dla systemu", fmt::bytes_bin(b.mem_total))
}

fn dimm_card(d: &Dimm) -> gtk::Box {
    let b = vbox(4);
    b.add_css_class("card");
    b.add_css_class("dimm");
    let slot = if d.locator.is_empty() {
        "Gniazdo"
    } else {
        &d.locator
    };
    b.append(&label(slot, &["dim-label", "caption-heading"]));
    if !d.populated() {
        b.add_css_class("empty");
        b.append(&label("Puste", &["dim-label"]));
        return b;
    }
    b.append(&label(&fmt::bytes_bin(d.size), &["title-2", "num"]));
    b.append(&label(
        &format!("{}-{}", d.kind, dimm_speed(d)),
        &["heading", "num"],
    ));
    let mut lines = vec![[d.manufacturer.as_str(), d.part.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n")];
    let mut extra = Vec::new();
    if !d.form.is_empty() {
        extra.push(d.form.clone());
    }
    if d.ranks > 0 {
        extra.push(format!("{}R", d.ranks));
    }
    if d.ecc() {
        extra.push("ECC".into());
    }
    if d.millivolts > 0 {
        extra.push(format!("{} V", fmt::num(d.millivolts as f64 / 1000.0, 2)));
    }
    lines.push(extra.join(", "));
    if d.configured > 0 && d.speed > d.configured {
        lines.push(format!("Działa poniżej znamionowych {} MT/s", d.speed));
    }
    for l in lines.iter().filter(|l| !l.is_empty()) {
        let l = label(l, &["dim-label", "caption"]);
        l.set_wrap(true);
        b.append(&l);
    }
    b
}

fn build(ctx: &Rc<Ctx>, body: &gtk::Box, live: &mut Live) {
    let inv = ctx.inv();
    let b = &inv.board;
    let title = b
        .board_name
        .clone()
        .or_else(|| b.system.clone())
        .unwrap_or_else(|| "Płyta główna".into());
    let sub = b
        .board_vendor
        .as_deref()
        .map(ids::short_vendor)
        .unwrap_or_default();
    body.append(&hero(&title, &sub));

    let tiles = layout::grid(260, 2, 12);
    let total = b.mem_total;
    tiles.append(&tile(
        ctx,
        live,
        Tile {
            title: "Zajęta pamięć RAM",
            id: "mem.used",
            class: "c-mem",
            scale: Scale::Fixed(total as f64),
            sub: Some(Box::new(move |c| {
                let u = c.store.borrow().get("mem.used").unwrap_or(0.0) as u64;
                format!(
                    "wolne {} z {}",
                    fmt::bytes_bin(total.saturating_sub(u)),
                    fmt::bytes_bin(total)
                )
            })),
        },
    ));
    if b.swap_total > 0 {
        let swap = b.swap_total;
        tiles.append(&tile(
            ctx,
            live,
            Tile {
                title: "Pamięć wymiany",
                id: "mem.swap",
                class: "c-mem",
                scale: Scale::Fixed(swap as f64),
                sub: Some(Box::new(move |_| format!("z {}", fmt::bytes_bin(swap)))),
            },
        ));
    }
    body.append(&tiles);

    if let Some(s) = &b.smbios {
        if !s.dimms.is_empty() {
            let g = layout::grid(170, 4, 12);
            for d in &s.dimms {
                g.append(&dimm_card(d));
            }
            let t = section("Gniazda pamięci", &g);
            if s.max_capacity > 0 {
                t.append(&label(
                    &format!(
                        "Płyta obsługuje do {} pamięci.",
                        fmt::bytes_bin(s.max_capacity)
                    ),
                    &["dim-label", "caption"],
                ));
            }
            body.append(&t);
        }
    }

    if !b.spd.is_empty() {
        let t = Table::new(&Table::groups(4));
        // W wąskim oknie zostają tylko prędkość i opóźnienia.
        let columns: &[usize] = match ctx.width.get() {
            Width::Narrow => &[1, 2],
            _ => &[0, 1, 2, 3],
        };
        let titles = ["Typ", "Taktowanie", "Opóźnienia", "Produkcja"];
        t.head(
            "Moduł",
            &columns.iter().map(|c| titles[*c]).collect::<Vec<_>>(),
        );
        for s in &b.spd {
            let name = if s.part.is_empty() { &s.bus } else { &s.part };
            let n = label(name, &[]);
            n.set_ellipsize(gtk::pango::EllipsizeMode::End);
            let made = s
                .made
                .map(|(y, w)| format!("{y}, tydz. {w}"))
                .unwrap_or_else(|| "—".into());
            let texts = [
                s.kind.to_string(),
                format!("{} MT/s", s.mts),
                format!("{}-{}-{}-{}", s.cl, s.trcd, s.trp, s.tras),
                made,
            ];
            let cells: Vec<gtk::Widget> = columns
                .iter()
                .map(|c| cell(&texts[*c], [5, 9, 11, 13][*c], &[]).upcast())
                .collect();
            t.row(&n, &cells);
        }
        let s = section("Profil bazowy JEDEC (SPD)", &t.list);
        let l = label(
            "To parametry fabryczne modułu. Profile XMP i EXPO włączane w BIOS-ie mogą działać szybciej.",
            &["dim-label", "caption"],
        );
        l.set_wrap(true);
        s.append(&l);
        body.append(&s);
    }

    let grid = layout::masonry();
    let s = Spec::new("Płyta główna");
    s.opt("Producent", b.board_vendor.as_ref());
    s.opt("Model", b.board_name.as_ref());
    s.opt("Wersja", b.board_version.as_ref());
    s.opt("Komputer", b.system.as_ref());
    s.opt("Obudowa", b.chassis);
    s.opt(
        "Numer seryjny",
        b.smbios.as_ref().and_then(|s| s.board_serial.as_ref()),
    );
    if !s.is_empty() {
        grid.append(&s.root);
    }

    let s = Spec::new("BIOS i rozruch");
    s.opt("Dostawca", b.bios_vendor.as_ref());
    s.opt("Wersja", b.bios_version.as_ref());
    s.opt("Data", b.bios_date.as_ref());
    s.row(
        "Tryb rozruchu",
        if b.uefi { "UEFI" } else { "BIOS (Legacy)" },
    );
    s.opt(
        "Secure Boot",
        b.secure_boot
            .map(|x| if x { "Włączony" } else { "Wyłączony" }),
    );
    s.opt("Moduł TPM", b.tpm.as_ref());
    grid.append(&s.root);

    let s = Spec::new("System");
    s.row("System operacyjny", &b.os);
    s.row("Jądro", &b.kernel);
    s.row("Nazwa komputera", &b.hostname);
    grid.append(&s.root);

    if let Some(slots) = b
        .smbios
        .as_ref()
        .map(|s| &s.slots)
        .filter(|s| !s.is_empty())
    {
        let s = Spec::new("Gniazda rozszerzeń");
        for x in slots {
            s.row(
                &x.name,
                match x.used {
                    Some(true) => "Zajęte",
                    Some(false) => "Wolne",
                    None => "Nieznany stan",
                },
            );
        }
        grid.append(&s.root);
    }
    body.append(&grid);
}
