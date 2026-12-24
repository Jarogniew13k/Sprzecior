//! Karty graficzne: odpowiednik GPU-Z.

use super::{layout, widgets::*, Change, Ctx, Page};
use crate::{
    fmt::{self, Kind},
    sys::gpu,
};
use adw::prelude::*;
use gtk::{gio, glib};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

type Api = Rc<RefCell<HashMap<String, Vec<(&'static str, String)>>>>;

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    let selected = Rc::new(Cell::new(0usize));
    let api: Api = Rc::default();
    // Strona potrzebuje dostępu do samej siebie, by przebudować się po wyborze karty.
    let me: Rc<RefCell<std::rc::Weak<Page>>> = Rc::default();
    let m = me.clone();
    let p = Page::new(
        ctx,
        "Grafika",
        &[Change::Inventory, Change::Sensors],
        move |ctx, body, live| build(ctx, body, live, &selected, &api, &m),
    );
    *me.borrow_mut() = Rc::downgrade(&p);
    p
}

fn build(
    ctx: &Rc<Ctx>,
    body: &gtk::Box,
    live: &mut Live,
    selected: &Rc<Cell<usize>>,
    api: &Api,
    me: &Rc<RefCell<std::rc::Weak<Page>>>,
) {
    let inv = ctx.inv();
    if inv.gpus.is_empty() {
        body.append(
            &adw::StatusPage::builder()
                .icon_name("sprzecior-gpu-symbolic")
                .title("Nie znaleziono karty graficznej")
                .description("System nie zgłasza żadnego układu graficznego na magistrali PCI.")
                .vexpand(true)
                .build(),
        );
        return;
    }
    let i = selected.get().min(inv.gpus.len() - 1);
    let g = &inv.gpus[i];

    let rebuild = {
        let (me, ctx) = (me.clone(), Rc::downgrade(ctx));
        move || {
            if let (Some(p), Some(c)) = (me.borrow().upgrade(), ctx.upgrade()) {
                p.rebuild(&c);
            }
        }
    };
    if inv.gpus.len() > 1 {
        let b = hbox(0);
        b.add_css_class("linked");
        b.set_halign(gtk::Align::Start);
        let mut first: Option<gtk::ToggleButton> = None;
        for (n, x) in inv.gpus.iter().enumerate() {
            let t = gtk::ToggleButton::builder()
                .label(&x.name)
                .active(n == i)
                .build();
            t.set_group(first.as_ref());
            first.get_or_insert(t.clone());
            let (sel, rebuild) = (selected.clone(), rebuild.clone());
            t.connect_toggled(move |t| {
                if t.is_active() && sel.replace(n) != n {
                    let r = rebuild.clone();
                    glib::idle_add_local_once(r);
                }
            });
            b.append(&t);
        }
        body.append(&b);
    }

    let mut line: Vec<String> = vec![g.vendor_name.clone()];
    line.extend(g.chip.clone());
    line.extend(g.vram.map(|v| format!("{} VRAM", fmt::bytes_bin(v))));
    body.append(&hero(&g.name, &line.join(", ")));

    let id = |k: &str| format!("gpu{i}.{k}");
    let tiles = layout::grid(200, 4, 12);
    let vram = g.vram.unwrap_or(1 << 30);
    let ids = [
        ("Obciążenie", id("load"), "c-load", Scale::Fixed(100.0)),
        ("Temperatura", id("temp1"), "c-temp", Scale::Span(30.0)),
        (
            "Zajęta pamięć VRAM",
            id("vram"),
            "c-mem",
            Scale::Fixed(vram as f64),
        ),
        ("Pobór mocy", id("power1"), "c-pow", Scale::Auto(20.0)),
        (
            "Zegar rdzenia",
            id("freq1"),
            "c-load",
            Scale::Auto(g.max_core.unwrap_or(1000.0)),
        ),
    ];
    let mut shown = 0;
    for (title, id, class, scale) in &ids {
        if shown < 4 && ctx.store.borrow().tracks.contains_key(id) {
            shown += 1;
            let sub: Option<Update2> = if *class == "c-mem" {
                Some(Box::new(move |_| format!("z {}", fmt::bytes_bin(vram))))
            } else {
                min_max(id)
            };
            tiles.append(&tile(
                ctx,
                live,
                Tile {
                    title,
                    id,
                    class,
                    scale: *scale,
                    sub,
                },
            ));
        }
    }
    if shown > 0 {
        body.append(&tiles);
    }

    let grid = layout::masonry();
    let s = Spec::new("Układ graficzny");
    s.opt("Układ", g.chip.as_ref());
    s.opt("Architektura", g.arch.as_ref());
    s.opt(
        "Jednostki obliczeniowe",
        g.compute_units.map(|c| c.to_string()),
    );
    if let Some((n, c)) = g.shaders {
        s.row(n, fmt::int(c as u64));
    }
    s.opt("Producent karty", g.board_vendor.as_ref());
    s.row("Identyfikator", format!("{:04X}:{:04X}", g.ids.0, g.ids.1));
    s.row("Podsystem", format!("{:04X}:{:04X}", g.ids.2, g.ids.3));
    s.row("Rewizja", format!("{:02X}", g.revision));
    s.opt("BIOS karty", g.vbios.as_ref());
    grid.append(&s.root);

    // Wszystkie pozostałe czujniki karty, jak w karcie Sensors z GPU-Z.
    let s = Spec::new("Czujniki");
    {
        let store = ctx.store.borrow();
        let group = store
            .sample
            .groups
            .iter()
            .find(|x| x.id == format!("gpu{i}"));
        for r in group.iter().flat_map(|g| &g.readings) {
            s.live(live, &r.label, &r.id);
        }
    }
    if s.is_empty() {
        let why = if g.driver.as_deref() == Some("nvidia") {
            "Karta jest uśpiona albo sterownik nie udostępnia NVML."
        } else {
            "Sterownik tej karty nie udostępnia czujników."
        };
        let l = label(why, &["dim-label"]);
        l.set_wrap(true);
        grid.append(&section("Czujniki", &l));
    } else {
        grid.append(&s.root);
    }

    let s = Spec::new("Pamięć i zegary");
    s.opt("Pojemność VRAM", g.vram.map(fmt::bytes_bin));
    s.opt("Producent pamięci", g.vram_vendor.as_ref());
    s.opt("Szerokość szyny", g.bus_width.map(|b| format!("{b} bitów")));
    let f = |v: Option<f64>| v.map(|v| fmt::value(Kind::Freq, v));
    s.opt("Maks. zegar rdzenia", f(g.max_core));
    s.opt("Maks. zegar pamięci", f(g.max_mem));
    if !s.is_empty() {
        grid.append(&s.root);
    }

    let s = Spec::new("Magistrala i sterownik");
    s.row("Adres PCI", &g.pci);
    s.opt("Bieżące łącze", g.link.text());
    s.opt("Maksymalne łącze", g.link_max.text());
    s.opt(
        "Resizable BAR",
        g.rebar.map(|r| if r { "Włączony" } else { "Wyłączony" }),
    );
    s.opt("Sterownik", g.driver.as_ref());
    s.opt("Wersja sterownika", g.driver_version.as_ref());
    s.opt("Węzeł renderowania", g.render_node.as_ref());
    match api.borrow().get(&g.pci) {
        Some(v) => {
            for (k, t) in v {
                s.row(k, t);
            }
        }
        None if !ctx.root.is_test() => {
            // Odczyt trwa chwilę, więc wynik dopisujemy do strony później.
            let (g, api, rebuild) = (g.clone(), api.clone(), rebuild.clone());
            glib::spawn_future_local(async move {
                let pci = g.pci.clone();
                let v = gio::spawn_blocking(move || gpu::api_info(&g))
                    .await
                    .unwrap_or_default();
                let any = !v.is_empty();
                api.borrow_mut().insert(pci, v);
                if any {
                    rebuild();
                }
            });
        }
        None => {}
    }
    grid.append(&s.root);
    body.append(&grid);

    if !g.outputs.is_empty() {
        let l = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let mut outs: Vec<_> = g.outputs.iter().collect();
        outs.sort_by_key(|o| !o.connected);
        for o in outs {
            let mut parts = Vec::new();
            if let Some(m) = &o.monitor {
                if let Some((w, h, r)) = m.preferred {
                    parts.push(format!("{w} × {h}, {} Hz", fmt::num(r, 0)));
                }
                if let Some(d) = m.diagonal() {
                    let ppi = m
                        .ppi()
                        .map(|p| format!(" ({} PPI)", fmt::num(p, 0)))
                        .unwrap_or_default();
                    parts.push(format!("{}″{ppi}", fmt::num(d, 1)));
                }
                if let Some(b) = m.bpc {
                    parts.push(format!("{b} bitów na kolor"));
                }
                if m.year > 1990 {
                    parts.push(format!("rok produkcji {}", m.year));
                }
            }
            let title = match (&o.monitor, o.connected) {
                (Some(m), _) => m.title(),
                (None, true) => "Podłączony monitor".into(),
                _ => "Wolne wyjście".into(),
            };
            let r = adw::ActionRow::builder()
                .title(title)
                .subtitle(parts.join(", "))
                .use_markup(false)
                .sensitive(o.connected)
                .build();
            r.add_prefix(&gtk::Image::from_icon_name("video-display-symbolic"));
            r.add_suffix(&label(&o.name, &["dim-label", "num"]));
            l.append(&r);
        }
        body.append(&section("Wyjścia obrazu", &l));
    }
}
