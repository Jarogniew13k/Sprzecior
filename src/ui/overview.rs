//! Przegląd: stan komputera na jednym ekranie.

use super::{layout, widgets::*, Change, Ctx, Page};
use crate::{
    fmt,
    sys::{devices::Status, smart::Health},
};
use adw::prelude::*;
use std::rc::Rc;

struct Alert {
    severity: Health,
    title: String,
    detail: String,
    page: &'static str,
}

fn alerts(ctx: &Ctx) -> Vec<Alert> {
    let inv = ctx.inv();
    let mut v = Vec::new();
    for d in &inv.disks {
        if let Some(Ok(s)) = ctx.smart.borrow().get(&d.dev) {
            if s.health >= Health::Caution {
                v.push(Alert {
                    severity: s.health,
                    title: format!("{} ({})", d.model, d.dev),
                    detail: s.reasons.join(". "),
                    page: "disks",
                });
            }
        }
    }
    for d in &inv.devices {
        let detail = match d.status {
            Status::NoDriver => "Urządzenie nie ma załadowanego sterownika",
            Status::Disabled => "Urządzenie jest wyłączone",
            _ => continue,
        };
        v.push(Alert {
            severity: Health::Caution,
            title: d.name.clone(),
            detail: detail.into(),
            page: "devices",
        });
    }
    v.sort_by_key(|a| std::cmp::Reverse(a.severity));
    v
}

fn link_row(
    title: &str,
    value: &str,
    icon: &str,
    page: &'static str,
    ctx: &Rc<Ctx>,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(value)
        .use_markup(false)
        .activatable(true)
        .css_classes(["property"])
        .build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let c = Rc::downgrade(ctx);
    row.connect_activated(move |_| {
        if let Some(c) = c.upgrade() {
            c.goto(page);
        }
    });
    row
}

fn list(rows: &[adw::ActionRow]) -> gtk::ListBox {
    let l = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for r in rows {
        l.append(r);
    }
    l
}

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    Page::new(
        ctx,
        "Przegląd",
        &[
            Change::Inventory,
            Change::Smart,
            Change::Smbios,
            Change::Sensors,
        ],
        build,
    )
}

fn build(ctx: &Rc<Ctx>, body: &gtk::Box, live: &mut Live) {
    let inv = ctx.inv();
    let b = &inv.board;
    let title = b
        .system
        .clone()
        .or_else(|| b.board_name.clone())
        .unwrap_or_else(|| b.hostname.clone());
    let top = hero(&title, "");
    let sub = label("", &["dim-label"]);
    sub.set_wrap(true);
    top.append(&sub);
    let (os, kernel) = (b.os.clone(), b.kernel.clone());
    live.on(move |c| {
        let up = c
            .root
            .read("/proc/uptime")
            .and_then(|s| s.split('.').next()?.parse().ok())
            .unwrap_or(0);
        let t = format!("{os}, jądro {kernel}, włączony od {}", fmt::duration(up));
        if sub.label() != t {
            sub.set_label(&t);
        }
    });
    body.append(&top);

    let a = alerts(ctx);
    if !a.is_empty() {
        let rows: Vec<_> = a
            .iter()
            .map(|a| {
                let r = link_row(&a.title, &a.detail, "dialog-warning-symbolic", a.page, ctx);
                r.remove_css_class("property");
                if let Some(i) = r.first_child().and_then(|c| c.first_child()) {
                    i.add_css_class(if a.severity == Health::Bad {
                        "error"
                    } else {
                        "warning"
                    });
                }
                r
            })
            .collect();
        body.append(&section("Wymaga uwagi", &list(&rows)));
    }

    let tiles = layout::grid(220, 3, 12);
    let gpu = inv.gpus.first().map(|g| g.name.clone()).unwrap_or_default();
    let total = b.mem_total;
    let cpu_sub: Update2 = Box::new(|c| {
        let s = c.store.borrow();
        [s.text("cpu.freq"), s.text("cpu.power")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    });
    let pair = |a: &'static str, ta: &'static str, b: &'static str, tb: &'static str| -> Update2 {
        Box::new(move |c| {
            let s = c.store.borrow();
            let f = |id| fmt::rate(s.get(id).unwrap_or(0.0));
            format!("{ta} {}, {tb} {}", f(a), f(b))
        })
    };
    let io = Scale::Auto(5e6);
    let specs = [
        (
            "Procesor",
            "cpu.load",
            "c-load",
            Scale::Fixed(100.0),
            Some(cpu_sub),
        ),
        (
            "Temperatura procesora",
            "cpu.temp",
            "c-temp",
            Scale::Span(30.0),
            min_max("cpu.temp"),
        ),
        (
            "Pamięć RAM",
            "mem.used",
            "c-mem",
            Scale::Fixed(total as f64),
            Some(Box::new(move |c: &Ctx| {
                let p = c.store.borrow().get("mem.percent").unwrap_or(0.0);
                format!("{} % z {}", fmt::num(p, 0), fmt::bytes_bin(total))
            }) as Update2),
        ),
        (
            "Karta graficzna",
            "gpu0.load",
            "c-load",
            Scale::Fixed(100.0),
            Some(Box::new(move |c: &Ctx| {
                let s = c.store.borrow();
                match s.text("gpu0.temp1") {
                    Some(t) => format!("{gpu}, {t}"),
                    None => gpu.clone(),
                }
            }) as Update2),
        ),
        (
            "Dyski",
            "disk.total",
            "c-io",
            io,
            Some(pair("disk.read", "odczyt", "disk.write", "zapis")),
        ),
        (
            "Sieć",
            "net.total",
            "c-net",
            io,
            Some(pair("net.rx", "pobieranie", "net.tx", "wysyłanie")),
        ),
    ];
    for (title, id, class, scale, sub) in specs {
        if ctx.store.borrow().tracks.contains_key(id) {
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

    let c = &inv.cpu;
    let mut rows = vec![link_row(
        "Procesor",
        &format!(
            "{}, {} {}, {} {}",
            c.name,
            c.cores,
            fmt::plural(c.cores as u64, "rdzeń", "rdzenie", "rdzeni"),
            c.threads.len(),
            fmt::plural(c.threads.len() as u64, "wątek", "wątki", "wątków")
        ),
        "sprzecior-cpu-symbolic",
        "cpu",
        ctx,
    )];
    if let Some(n) = &b.board_name {
        rows.push(link_row(
            "Płyta główna",
            n,
            "sprzecior-board-symbolic",
            "board",
            ctx,
        ));
    }
    rows.push(link_row(
        "Pamięć",
        &super::board::memory_summary(&inv.board),
        "sprzecior-board-symbolic",
        "board",
        ctx,
    ));
    for g in &inv.gpus {
        let vram = g
            .vram
            .map(|v| format!(", {}", fmt::bytes_bin(v)))
            .unwrap_or_default();
        rows.push(link_row(
            "Karta graficzna",
            &format!("{} {}{vram}", g.vendor_name, g.name),
            "sprzecior-gpu-symbolic",
            "gpu",
            ctx,
        ));
    }
    for d in &inv.disks {
        let r = link_row(
            d.kind.label(),
            &format!("{}, {}", d.model, fmt::bytes_dec(d.size)),
            d.kind.icon(),
            "disks",
            ctx,
        );
        if let Some(Ok(s)) = ctx.smart.borrow().get(&d.dev) {
            let p = label(s.health.label(), &["pill-status", s.health.css()]);
            p.set_valign(gtk::Align::Center);
            r.add_suffix(&p);
        }
        rows.push(r);
    }
    body.append(&section("Podzespoły", &list(&rows)));
}
