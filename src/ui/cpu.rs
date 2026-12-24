//! Procesor: odpowiednik kart CPU i Caches z CPU-Z.

use super::{layout, widgets::*, Change, Ctx, Page};
use crate::{
    fmt,
    sys::cpu::{Cache, CoreType, CpuInfo},
};
use adw::prelude::*;
use std::{collections::BTreeMap, rc::Rc};

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    Page::new(
        ctx,
        "Procesor",
        &[Change::Inventory, Change::Smbios, Change::Sensors],
        build,
    )
}

pub fn core_summary(c: &CpuInfo) -> String {
    let (p, e) = (
        c.core_count(CoreType::Performance),
        c.core_count(CoreType::Efficient),
    );
    if e > 0 {
        format!("{} ({p} P + {e} E)", c.cores)
    } else {
        c.cores.to_string()
    }
}

pub fn cache_name(c: &Cache) -> String {
    let k = match c.kind.as_str() {
        "Data" => " danych",
        "Instruction" => " instrukcji",
        _ => "",
    };
    format!("L{}{k}", c.level)
}

pub fn cache_text(c: &Cache) -> String {
    let size = fmt::bytes_bin(c.size);
    if c.instances > 1 {
        format!("{} × {size}", c.instances)
    } else {
        size
    }
}

pub fn vulnerability(s: &str) -> (String, bool) {
    if s.starts_with("Not affected") {
        ("Nie dotyczy".into(), false)
    } else if let Some(m) = s.strip_prefix("Mitigation: ") {
        (format!("Załatana: {m}"), false)
    } else if let Some(r) = s.strip_prefix("Vulnerable") {
        (format!("Podatny{r}"), true)
    } else {
        (s.to_string(), false)
    }
}

fn build(ctx: &Rc<Ctx>, body: &gtk::Box, live: &mut Live) {
    let inv = ctx.inv();
    let c = &inv.cpu;
    let smb = inv.board.smbios.as_ref();
    let line: Vec<&str> = [c.codename, c.arch, c.process]
        .into_iter()
        .flatten()
        .collect();
    body.append(&hero(&c.name, &line.join(", ")));
    if c.hypervisor {
        let l = label(
            "System działa w maszynie wirtualnej, więc część danych pochodzi od hiperwizora.",
            &["dim-label"],
        );
        l.set_wrap(true);
        body.append(&l);
    }

    let tiles = layout::grid(200, 4, 12);
    for (title, id, class, scale) in [
        ("Obciążenie", "cpu.load", "c-load", Scale::Fixed(100.0)),
        (
            "Najszybszy rdzeń",
            "cpu.freq",
            "c-load",
            Scale::Fixed(c.max_mhz.unwrap_or(5000.0) * 1.05),
        ),
        ("Temperatura", "cpu.temp", "c-temp", Scale::Span(30.0)),
        (
            "Pobór mocy",
            "cpu.power",
            "c-pow",
            Scale::Auto(c.pl1.unwrap_or(15.0)),
        ),
    ] {
        if ctx.store.borrow().tracks.contains_key(id) {
            let sub = min_max(id);
            tiles.append(&tile(
                ctx,
                live,
                Tile {
                    title,
                    id,
                    class,
                    scale,
                    sub,
                },
            ));
        }
    }
    body.append(&tiles);

    // Kafel na każdy rdzeń fizyczny, z paskiem na każdy jego wątek.
    let cores = layout::grid(118, 8, 8);
    let mut by_core: BTreeMap<usize, Vec<_>> = BTreeMap::new();
    for t in &c.threads {
        by_core.entry(t.core).or_default().push(t);
    }
    for (n, threads) in by_core {
        let kind = match threads[0].kind {
            CoreType::Uniform => "",
            CoreType::Performance => " P",
            CoreType::Efficient => " E",
        };
        let b = vbox(6);
        b.add_css_class("card");
        b.add_css_class("core");
        b.append(&label(
            &format!("Rdzeń{kind} {n}"),
            &["dim-label", "caption"],
        ));
        let f = label("—", &["heading", "num"]);
        b.append(&f);
        let ids: Vec<usize> = threads.iter().map(|t| t.index).collect();
        let bars: Vec<_> = ids
            .iter()
            .map(|_| {
                let p = gtk::ProgressBar::new();
                b.append(&p);
                p
            })
            .collect();
        let card = b.clone();
        live.on(move |c| {
            let s = c.store.borrow();
            let freq = ids
                .iter()
                .filter_map(|i| s.get(&format!("cpu.freq.{i}")))
                .reduce(f64::max);
            f.set_label(&freq.map(fmt::mhz).unwrap_or_else(|| "—".into()));
            let mut tip = Vec::new();
            for (i, p) in ids.iter().zip(&bars) {
                let l = s.get(&format!("cpu.load.{i}")).unwrap_or(0.0);
                p.set_fraction(l / 100.0);
                tip.push(format!("Wątek {i}: {} %", fmt::num(l, 0)));
            }
            card.set_tooltip_text(Some(&tip.join("\n")));
        });
        cores.append(&b);
    }
    body.append(&section("Rdzenie i wątki", &cores));

    let grid = layout::masonry();
    let s = Spec::new("Identyfikacja");
    s.row("Producent", &c.vendor);
    s.opt("Nazwa kodowa", c.codename);
    s.opt("Architektura", c.arch);
    s.opt("Proces technologiczny", c.process);
    s.opt("Gniazdo", smb.and_then(|s| s.cpu_socket.as_ref()));
    if c.sockets > 1 {
        s.row("Liczba procesorów", c.sockets.to_string());
    }
    s.row("Rdzenie", core_summary(c));
    s.row("Wątki", c.threads.len().to_string());
    if c.family > 0 {
        s.row(
            "Rodzina, model, stepping",
            format!("{:X}h, {:X}h, {:X}h", c.family, c.model, c.stepping),
        );
    }
    s.opt("Mikrokod", c.microcode.as_ref());
    s.opt("Adresowanie", c.address_sizes.as_ref());
    grid.append(&s.root);

    let s = Spec::new("Taktowanie i zasilanie");
    s.opt("Bazowe", c.base_mhz.map(fmt::mhz));
    s.opt("Maksymalne", c.max_mhz.map(fmt::mhz));
    s.opt("Minimalne", c.min_mhz.map(fmt::mhz));
    if c.level.is_some() {
        let real = smb.map(|s| s.external_clock as f64).filter(|m| *m > 50.0);
        let bclk = real.unwrap_or(100.0);
        s.row(
            "Magistrala (BCLK)",
            match real {
                Some(m) => format!("{} MHz", fmt::num(m, 0)),
                None => "100 MHz (nominalnie)".into(),
            },
        );
        let m = s.row("Mnożnik", "—");
        live.on(move |c| {
            if let Some(f) = c.store.borrow().get("cpu.freq") {
                m.set_label(&format!("× {}", fmt::num(f / bclk, 1)));
            }
        });
    }
    s.live(live, "Średnie taktowanie", "cpu.freq.avg");
    let w = |v: Option<f64>| v.map(|v| format!("{} W", fmt::num(v, 0)));
    s.opt("Limit mocy długotrwałej (PL1)", w(c.pl1));
    s.opt("Limit mocy chwilowej (PL2)", w(c.pl2));
    s.opt("Sterownik częstotliwości", c.freq_driver.as_ref());
    s.opt("Zarządca", c.governor.as_ref());
    s.opt("Preferencja energii (EPP)", c.epp.as_ref());
    grid.append(&s.root);

    if !c.caches.is_empty() {
        let s = Spec::new("Pamięć podręczna");
        for k in &c.caches {
            let shared = match k.shared {
                0 | 1 => String::new(),
                n => format!(", wspólna dla {n} wątków"),
            };
            let l = s.row(&cache_name(k), "");
            l.set_markup(&format!(
                "<b>{}</b>\n<small>{}-drożna, linia {} B{shared}</small>",
                cache_text(k),
                k.ways,
                k.line
            ));
        }
        grid.append(&s.root);
    }

    let mut items: Vec<(String, bool)> = Vec::new();
    if let Some(l) = c.level {
        items.push((format!("x86-64-v{l}"), true));
    }
    items.extend(c.virtualization.map(|v| (v.to_string(), true)));
    items.extend(
        c.features
            .iter()
            .filter(|f| !matches!(**f, "VT-x" | "AMD-V"))
            .map(|f| (f.to_string(), false)),
    );
    grid.append(&section("Zestawy instrukcji", &chips(items)));
    body.append(&grid);

    if !c.vulnerabilities.is_empty() {
        let v: Vec<_> = c
            .vulnerabilities
            .iter()
            .map(|(n, s)| (n, vulnerability(s)))
            .collect();
        let open = v.iter().filter(|x| x.1 .1).count();
        let fixed = v.iter().filter(|x| x.1 .0.starts_with("Załatana")).count();
        let e = adw::ExpanderRow::builder()
            .title("Znane luki w procesorze")
            .subtitle(format!(
                "Załatane: {fixed}, nie dotyczą: {}, podatne: {open}",
                v.len() - fixed - open
            ))
            .build();
        for (n, (t, bad)) in &v {
            let r = adw::ActionRow::builder()
                .title(n.as_str())
                .subtitle(t)
                .use_markup(false)
                .subtitle_selectable(true)
                .build();
            if *bad {
                let i = gtk::Image::from_icon_name("dialog-warning-symbolic");
                i.add_css_class("warning");
                r.add_suffix(&i);
            }
            e.add_row(&r);
        }
        let l = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        l.append(&e);
        body.append(&section("Bezpieczeństwo", &l));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn vulnerability_texts() {
        let f = super::vulnerability;
        assert_eq!(f("Not affected"), ("Nie dotyczy".into(), false));
        assert_eq!(f("Mitigation: PTI").0, "Załatana: PTI");
        assert!(f("Vulnerable: No microcode").1);
    }
}
