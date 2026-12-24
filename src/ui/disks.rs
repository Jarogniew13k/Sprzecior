//! Dyski: odpowiednik CrystalDiskInfo.

use super::{layout, widgets::*, Change, Ctx, Page, Width};
use crate::{
    fmt,
    sys::{
        smart::{Health, Smart},
        storage::{DiskInfo, DiskKind},
    },
};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    let selected = Rc::new(Cell::new(0usize));
    let me: Rc<RefCell<std::rc::Weak<Page>>> = Rc::default();
    let m = me.clone();
    let p = Page::new(
        ctx,
        "Dyski",
        &[
            Change::Inventory,
            Change::Smart,
            Change::Access,
            Change::Width,
        ],
        move |ctx, body, live| build(ctx, body, live, &selected, &m),
    );
    *me.borrow_mut() = Rc::downgrade(&p);
    p.add_unlock_banner(
        ctx,
        "Odczyt stanu dysków (S.M.A.R.T.) wymaga uprawnień administratora",
        |c| c.inv().disks.iter().any(|d| d.kind != DiskKind::Virtual),
    );
    let b = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Odczytaj dane S.M.A.R.T. ponownie")
        .build();
    let c = Rc::downgrade(ctx);
    b.connect_clicked(move |b| {
        let Some(c) = c.upgrade() else { return };
        let b = b.clone();
        glib::spawn_future_local(async move {
            b.set_sensitive(false);
            if c.helper.unlocked() {
                c.load_privileged().await;
                c.toast("Odświeżono dane S.M.A.R.T.");
            } else {
                c.ensure_unlocked().await;
            }
            b.set_sensitive(true);
        });
    });
    p.header.pack_end(&b);
    p
}

fn disk_button(ctx: &Rc<Ctx>, live: &mut Live, d: &DiskInfo) -> gtk::ToggleButton {
    let b = vbox(6);
    let top = hbox(8);
    top.append(&gtk::Image::from_icon_name(d.kind.icon()));
    let n = label(&d.model, &["heading"]);
    n.set_ellipsize(pango::EllipsizeMode::End);
    n.set_hexpand(true);
    top.append(&n);
    b.append(&top);
    let bottom = hbox(8);
    let h = ctx.health(&d.dev);
    let life = match ctx.smart.borrow().get(&d.dev) {
        Some(Ok(Smart { life: Some(l), .. })) => format!(" {l} %"),
        _ => String::new(),
    };
    bottom.append(&label(
        &format!("{}{life}", h.label()),
        &["pill-status", "num", h.css()],
    ));
    let t = label("", &["dim-label", "num"]);
    t.set_hexpand(true);
    let id = format!("disk.{}.temp", d.dev);
    let size = fmt::bytes_dec(d.size);
    let t2 = t.clone();
    live.on(move |c| {
        t2.set_label(&match c.store.borrow().text(&id) {
            Some(x) => format!("{x}, {size}"),
            None => size.clone(),
        })
    });
    bottom.append(&t);
    b.append(&bottom);
    gtk::ToggleButton::builder()
        .css_classes(["card", "disk-card"])
        .child(&b)
        .tooltip_text(format!("/dev/{}", d.dev))
        .build()
}

fn health_card(d: &DiskInfo, s: Option<&Result<Smart, String>>, unlocked: bool) -> gtk::Box {
    let b = vbox(4);
    b.add_css_class("health");
    let ok = s.and_then(|r| r.as_ref().ok());
    let h = ok.map(|s| s.health).unwrap_or_default();
    b.add_css_class(h.css());
    b.append(&label("Stan dysku", &["caption-heading"]));
    let row = hbox(12);
    row.append(&label(h.label(), &["health-value"]));
    b.append(&row);
    let mut lines: Vec<String> = Vec::new();
    match (ok, s) {
        (Some(s), _) => {
            if let Some(l) = s.life {
                lines.push(format!("Pozostało {l} % żywotności"));
            }
            if s.reasons.is_empty() {
                lines.push("Brak niepokojących wskaźników".into());
            }
            lines.extend(s.reasons.clone());
            if s.health >= Health::Caution {
                lines.push("Zrób kopię zapasową danych z tego dysku.".into());
            }
        }
        (None, Some(Err(e))) => lines.push(e.clone()),
        _ if unlocked => lines.push("Trwa odczyt danych S.M.A.R.T.…".into()),
        _ if d.kind == DiskKind::Virtual => {
            lines.push("Dyski wirtualne nie mają danych S.M.A.R.T.".into())
        }
        _ => lines.push("Odblokuj dostęp, aby odczytać S.M.A.R.T.".into()),
    }
    for l in lines {
        let l = label(&l, &[]);
        l.set_wrap(true);
        b.append(&l);
    }
    b
}

fn build(
    ctx: &Rc<Ctx>,
    body: &gtk::Box,
    live: &mut Live,
    selected: &Rc<Cell<usize>>,
    me: &Rc<RefCell<std::rc::Weak<Page>>>,
) {
    let inv = ctx.inv();
    if inv.disks.is_empty() {
        body.append(
            &adw::StatusPage::builder()
                .icon_name("drive-harddisk-symbolic")
                .title("Nie znaleziono dysków")
                .description("System nie zgłasza żadnego fizycznego dysku.")
                .vexpand(true)
                .build(),
        );
        return;
    }
    let i = selected.get().min(inv.disks.len() - 1);

    let strip = layout::grid(230, 4, 12);
    let mut first: Option<gtk::ToggleButton> = None;
    for (n, d) in inv.disks.iter().enumerate() {
        let t = disk_button(ctx, live, d);
        t.set_active(n == i);
        t.set_group(first.as_ref());
        first.get_or_insert(t.clone());
        let (sel, me, c) = (selected.clone(), me.clone(), Rc::downgrade(ctx));
        t.connect_toggled(move |t| {
            if t.is_active() && sel.replace(n) != n {
                let (me, c) = (me.clone(), c.clone());
                glib::idle_add_local_once(move || {
                    if let (Some(p), Some(c)) = (me.borrow().upgrade(), c.upgrade()) {
                        p.rebuild(&c);
                    }
                });
            }
        });
        strip.append(&t);
    }
    body.append(&strip);

    let d = &inv.disks[i];
    let smart = ctx.smart.borrow();
    let entry = smart.get(&d.dev);
    let s = entry.and_then(|r| r.as_ref().ok());
    let id = |k: &str| format!("disk.{}.{k}", d.dev);

    body.append(&hero(
        &d.model,
        &format!(
            "{}, {}, /dev/{}",
            d.kind.label(),
            fmt::bytes_dec(d.size),
            d.dev
        ),
    ));

    let grid = layout::masonry();
    grid.append(&health_card(d, entry, ctx.helper.unlocked()));

    let sp = Spec::new("Dane dysku");
    let pick = |a: Option<&String>, b: Option<&String>| a.or(b).cloned();
    sp.opt(
        "Numer seryjny",
        pick(s.and_then(|s| s.serial.as_ref()), d.serial.as_ref()),
    );
    sp.opt(
        "Oprogramowanie układowe",
        pick(s.and_then(|s| s.firmware.as_ref()), d.firmware.as_ref()),
    );
    sp.opt(
        "Interfejs",
        pick(s.and_then(|s| s.interface.as_ref()), d.interface.as_ref()),
    );
    sp.opt("Standard", s.and_then(|s| s.standard.as_ref()));
    sp.opt(
        "Prędkość obrotowa",
        s.and_then(|s| s.rpm).map(|r| format!("{r} obr./min")),
    );
    sp.opt("Format", s.and_then(|s| s.form.as_ref()));
    sp.row(
        "Sektor logiczny i fizyczny",
        format!("{} B, {} B", d.logical_block, d.physical_block),
    );
    sp.opt("Planista wejścia/wyjścia", d.scheduler.as_ref());
    if let Some(f) = s.map(|s| s.features.join(", ")).filter(|f| !f.is_empty()) {
        sp.row("Funkcje", f);
    }
    grid.append(&sp.root);

    let sp = Spec::new("Praca dysku");
    if ctx.store.borrow().tracks.contains_key(&id("temp")) {
        sp.live(live, "Temperatura", id("temp"));
    } else {
        sp.opt(
            "Temperatura",
            s.and_then(|s| s.temp)
                .map(|t| fmt::value(fmt::Kind::Temp, t)),
        );
    }
    if let Some(s) = s {
        sp.opt(
            "Czas pracy",
            s.hours.map(|h| {
                let d = h / 24;
                let days = fmt::plural(d, "dzień", "dni", "dni");
                format!("{} godz. ({} {days})", fmt::int(h), fmt::int(d))
            }),
        );
        sp.opt("Liczba włączeń", s.cycles.map(fmt::int));
        sp.opt("Odczytano łącznie", s.read.map(fmt::bytes_dec));
        sp.opt("Zapisano łącznie", s.written.map(fmt::bytes_dec));
    }
    sp.live(live, "Odczyt", id("read"));
    sp.live(live, "Zapis", id("write"));
    sp.live(live, "Aktywność", id("busy"));
    grid.append(&sp.root);
    body.append(&grid);

    if !d.partitions.is_empty() {
        let l = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list", "spec"])
            .build();
        for p in &d.partitions {
            let b = vbox(6);
            b.add_css_class("spec-row");
            let top = hbox(12);
            let name = label(p.mount.as_deref().unwrap_or(&p.name), &["heading"]);
            name.set_ellipsize(pango::EllipsizeMode::Middle);
            name.set_hexpand(true);
            top.append(&name);
            let info = [
                p.mount.is_some().then(|| p.name.clone()),
                p.fs.clone(),
                Some(fmt::bytes_dec(p.size)),
            ];
            let info: Vec<String> = info.into_iter().flatten().collect();
            top.append(&label(&info.join(", "), &["dim-label", "num"]));
            b.append(&top);
            if let Some(m) = p.mount.clone().filter(|_| !ctx.root.is_test()) {
                usage_bar(&b, m);
            }
            let r = gtk::ListBoxRow::builder()
                .activatable(false)
                .focusable(false)
                .child(&b)
                .build();
            l.append(&r);
        }
        body.append(&section("Partycje", &l));
    }

    if let Some(s) = s.filter(|s| !s.attrs.is_empty()) {
        body.append(&section(
            "Atrybuty S.M.A.R.T.",
            &attributes(s, ctx.width.get()),
        ));
    }
}

/// Dopisuje zajętość systemu plików, gdy tylko system ją poda.
fn usage_bar(parent: &gtk::Box, mount: String) {
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let Ok(i) = gio::File::for_path(mount)
            .query_filesystem_info_future(
                "filesystem::size,filesystem::free",
                glib::Priority::DEFAULT,
            )
            .await
        else {
            return;
        };
        let (size, free) = (
            i.attribute_uint64("filesystem::size"),
            i.attribute_uint64("filesystem::free"),
        );
        if size == 0 {
            return;
        }
        let used = size.saturating_sub(free);
        let p = gtk::ProgressBar::builder()
            .fraction(used as f64 / size as f64)
            .css_classes(["usage"])
            .build();
        parent.append(&p);
        parent.append(&label(
            &format!(
                "Zajęte {}, wolne {}",
                fmt::bytes_dec(used),
                fmt::bytes_dec(free)
            ),
            &["dim-label", "caption", "num"],
        ));
    });
}

fn attributes(s: &Smart, width: Width) -> gtk::ListBox {
    let class = |h: Health| match h {
        Health::Good => "t-good",
        Health::Caution => "t-caution",
        Health::Bad => "t-bad",
        Health::Unknown => "t-neutral",
    };
    let name = |a: &crate::sys::smart::Attr| {
        let b = hbox(10);
        let dot = gtk::Image::from_icon_name(match a.health {
            Health::Caution | Health::Bad => "dialog-warning-symbolic",
            _ => "media-record-symbolic",
        });
        dot.set_pixel_size(if a.health >= Health::Caution { 14 } else { 8 });
        dot.set_size_request(14, -1);
        dot.add_css_class(class(a.health));
        dot.set_tooltip_text(Some(a.health.label()));
        b.append(&dot);
        b.append(&label(&a.id, &["dim-label", "num", "monospace"]));
        let l = label(&a.name, &[]);
        if width == Width::Narrow {
            l.set_wrap(true);
        } else {
            l.set_ellipsize(pango::EllipsizeMode::End);
        }
        b.append(&l);
        b
    };
    if s.nvme {
        let t = Table::new(&Table::groups(1));
        for a in &s.attrs {
            t.row(&name(a), &[cell(&a.raw, 12, &[]).upcast()]);
        }
        return t.list;
    }
    let t = Table::new(&Table::groups(4));
    let narrow = width == Width::Narrow;
    if narrow {
        t.head("Atrybut", &["Bieżąca", "Dane surowe"]);
    } else {
        t.head("Atrybut", &["Bieżąca", "Najgorsza", "Próg", "Dane surowe"]);
    }
    let n = |v: Option<u32>| v.map(|v| v.to_string()).unwrap_or_else(|| "—".into());
    for a in &s.attrs {
        let raw = cell(&a.raw, 12, &[]);
        raw.set_ellipsize(pango::EllipsizeMode::End);
        raw.set_max_width_chars(16);
        raw.set_tooltip_text(Some(&a.raw));
        let mut cells = vec![cell(&n(a.value), 5, &[]).upcast()];
        if !narrow {
            cells.push(cell(&n(a.worst), 5, &["dim-label"]).upcast());
            cells.push(cell(&n(a.thresh), 4, &["dim-label"]).upcast());
        }
        cells.push(raw.upcast());
        t.row(&name(a), &cells);
    }
    t.list
}
