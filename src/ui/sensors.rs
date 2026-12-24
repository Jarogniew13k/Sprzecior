//! Czujniki: odpowiednik okna Sensors z HWiNFO, z zapisem do CSV.

use super::{widgets::*, Change, Ctx, Page, Width};
use crate::fmt::{self, Kind};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::{
    cell::RefCell,
    collections::HashSet,
    fs::File,
    io::{BufWriter, Write},
    rc::Rc,
};

/// Zapis odczytów do CSV z polskimi separatorami (średnik i przecinek).
pub struct Recorder {
    out: BufWriter<File>,
    ids: Vec<String>,
    pub path: std::path::PathBuf,
    rows: u64,
}

fn unit(k: Kind) -> &'static str {
    match k {
        Kind::Temp => "°C",
        Kind::Fan => "obr./min",
        Kind::Volt => "V",
        Kind::Power => "W",
        Kind::Current => "A",
        Kind::Freq => "MHz",
        Kind::Percent => "%",
        Kind::Rate => "B/s",
        Kind::Bytes => "B",
        Kind::Humidity => "% RH",
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl Recorder {
    fn start(path: std::path::PathBuf, ctx: &Ctx) -> std::io::Result<Self> {
        let mut out = BufWriter::new(File::create(&path)?);
        let s = ctx.store.borrow();
        let mut ids = Vec::new();
        // BOM, żeby arkusze poprawnie rozpoznały polskie znaki.
        write!(out, "\u{feff}\"Czas\"")?;
        for g in &s.sample.groups {
            for r in &g.readings {
                let h = format!("{}: {} [{}]", g.name, r.label, unit(r.kind));
                write!(out, ";{}", quote(&h))?;
                ids.push(r.id.clone());
            }
        }
        writeln!(out)?;
        Ok(Self {
            out,
            ids,
            path,
            rows: 0,
        })
    }

    pub fn write(&mut self, s: &super::store::Store) -> std::io::Result<()> {
        let now = glib::DateTime::now_local()
            .and_then(|d| d.format("%Y-%m-%d %H:%M:%S"))
            .map(|s| s.to_string())
            .unwrap_or_default();
        write!(self.out, "{now}")?;
        for id in &self.ids {
            match s.get(id) {
                Some(v) => write!(self.out, ";{}", fmt::num(v, 3))?,
                None => write!(self.out, ";")?,
            }
        }
        writeln!(self.out)?;
        self.rows += 1;
        self.out.flush()
    }
}

#[derive(Default)]
struct Filter {
    query: RefCell<String>,
    /// Grupy, których stan rozwinięcia użytkownik zmienił względem domyślnego.
    toggled: RefCell<HashSet<String>>,
}

pub fn new(ctx: &Rc<Ctx>) -> Rc<Page> {
    let filter = Rc::new(Filter::default());
    let f = filter.clone();
    let p = Page::new(
        ctx,
        "Czujniki",
        &[Change::Inventory, Change::Sensors, Change::Width],
        move |ctx, body, live| build(ctx, body, live, &f),
    );
    p.add_unlock_banner(
        ctx,
        "Pobór mocy procesora wymaga uprawnień administratora",
        |c| {
            c.store.borrow().get("cpu.power").is_none()
                && c.root.path("/sys/class/powercap/intel-rapl:0").exists()
        },
    );

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Szukaj czujnika")
        .hexpand(true)
        .build();
    let clamp = adw::Clamp::builder()
        .maximum_size(420)
        .child(&search)
        .build();
    p.header.set_title_widget(Some(&clamp));
    let (weak, c) = (Rc::downgrade(&p), Rc::downgrade(ctx));
    search.connect_search_changed(move |s| {
        if let (Some(p), Some(c)) = (weak.upgrade(), c.upgrade()) {
            filter.query.replace(s.text().to_lowercase());
            p.rebuild(&c);
        }
    });
    let s = search.clone();
    let focus = gio::SimpleAction::new("search", None);
    focus.connect_activate(move |_, _| {
        s.grab_focus();
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&focus);
    p.nav.insert_action_group("page", Some(&actions));

    let reset = gtk::Button::builder()
        .icon_name("edit-clear-all-symbolic")
        .tooltip_text("Wyzeruj minimum, maksimum i średnią")
        .build();
    let (weak, c) = (Rc::downgrade(&p), Rc::downgrade(ctx));
    reset.connect_clicked(move |_| {
        if let (Some(p), Some(c)) = (weak.upgrade(), c.upgrade()) {
            c.store.borrow_mut().reset();
            p.update(&c);
        }
    });
    p.header.pack_end(&reset);

    let rec = gtk::ToggleButton::builder()
        .icon_name("media-record-symbolic")
        .tooltip_text("Zapisuj odczyty do pliku CSV")
        .build();
    let c = Rc::downgrade(ctx);
    rec.connect_clicked(move |b| {
        if let Some(c) = c.upgrade() {
            toggle_recording(&c, b);
        }
    });
    p.header.pack_end(&rec);
    p
}

fn toggle_recording(ctx: &Rc<Ctx>, b: &gtk::ToggleButton) {
    if let Some(r) = ctx.recorder.borrow_mut().take() {
        b.set_active(false);
        b.remove_css_class("error");
        b.set_tooltip_text(Some("Zapisuj odczyty do pliku CSV"));
        ctx.toast(&format!(
            "Zapisano {} {} w {}",
            r.rows,
            fmt::plural(r.rows, "pomiar", "pomiary", "pomiarów"),
            r.path.display()
        ));
        return;
    }
    b.set_active(false);
    let stamp = glib::DateTime::now_local()
        .and_then(|d| d.format("%Y-%m-%d_%H-%M"))
        .map(|s| s.to_string())
        .unwrap_or_default();
    let d = gtk::FileDialog::builder()
        .title("Zapis odczytów")
        .initial_name(format!("czujniki_{stamp}.csv"))
        .build();
    let (ctx, b) = (ctx.clone(), b.clone());
    glib::spawn_future_local(async move {
        let Ok(f) = d.save_future(Some(&ctx.window)).await else {
            return;
        };
        let Some(path) = f.path() else {
            ctx.toast("Wybierz miejsce na dysku lokalnym");
            return;
        };
        match Recorder::start(path, &ctx) {
            Ok(r) => {
                *ctx.recorder.borrow_mut() = Some(r);
                b.set_active(true);
                b.add_css_class("error");
                b.set_tooltip_text(Some("Zatrzymaj zapis"));
                ctx.toast("Rozpoczęto zapis odczytów");
            }
            Err(e) => ctx.toast(&format!("Nie udało się utworzyć pliku: {e}")),
        }
    });
}

fn build(ctx: &Rc<Ctx>, body: &gtk::Box, live: &mut Live, filter: &Rc<Filter>) {
    let store = ctx.store.borrow();
    let query = filter.query.borrow().clone();
    let words: Vec<&str> = query.split_whitespace().collect();
    let sizes = Table::groups(5);
    // Kolumny: wykres, teraz, minimum, maksimum, średnia.
    let columns: &[usize] = match ctx.width.get() {
        Width::Wide => &[0, 1, 2, 3, 4],
        Width::Medium => &[0, 1, 3],
        Width::Narrow => &[1, 3],
    };
    let mut any = false;
    for g in &store.sample.groups {
        let rows: Vec<_> = g
            .readings
            .iter()
            .filter(|r| {
                let hay = format!("{} {}", g.name, r.label).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        any = true;

        // Lista wątków jest długa, więc domyślnie zwinięta.
        let default_open = g.id != "cpu.threads";
        let open = !words.is_empty() || default_open != filter.toggled.borrow().contains(&g.id);
        let head = hbox(8);
        let arrow = gtk::Image::from_icon_name(if open {
            "pan-down-symbolic"
        } else {
            "pan-end-symbolic"
        });
        head.append(&arrow);
        head.append(&gtk::Image::from_icon_name(g.icon));
        let n = heading(&g.name);
        n.set_ellipsize(pango::EllipsizeMode::End);
        head.append(&n);
        head.append(&label(&rows.len().to_string(), &["dim-label", "num"]));
        let button = gtk::Button::builder()
            .css_classes(["flat", "group-toggle"])
            .halign(gtk::Align::Start)
            .child(&head)
            .build();

        let mut keys: Vec<(String, &'static str)> = Vec::new();
        let t = Table::new(&sizes);
        let titles = ["", "Teraz", "Min.", "Maks.", "Średnia"];
        t.head(
            "Czujnik",
            &columns.iter().map(|c| titles[*c]).collect::<Vec<_>>(),
        );
        for r in rows {
            let name = label(&r.label, &[]);
            if ctx.width.get() == Width::Narrow {
                name.set_wrap(true);
            } else {
                name.set_ellipsize(pango::EllipsizeMode::End);
            }
            let class = kind_class(r.kind);
            let spark = graph(ctx, live, &r.id, class, Scale::for_kind(r.kind), 60);
            spark.set_size_request(110, 22);
            spark.set_valign(gtk::Align::Center);
            let now = cell("—", 10, &["heading"]);
            let (min, max, avg) = (
                cell("—", 10, &["dim-label"]),
                cell("—", 10, &["dim-label"]),
                cell("—", 10, &["dim-label"]),
            );
            let cells: [gtk::Widget; 5] = [
                spark.upcast(),
                now.clone().upcast(),
                min.clone().upcast(),
                max.clone().upcast(),
                avg.clone().upcast(),
            ];
            let shown: Vec<_> = columns.iter().map(|c| cells[*c].clone()).collect();
            let row = t.row(&name, &shown);
            row.set_activatable(true);
            if let Some(l) = r.limit {
                row.set_tooltip_text(Some(&format!("Próg: {}", fmt::value(r.kind, l))));
            }
            let id = r.id.clone();
            keys.push((id.clone(), class));
            live.on(move |ctx| {
                let s = ctx.store.borrow();
                let Some(t) = s.tracks.get(&id) else { return };
                let present = s.get(&id).is_some();
                let f = |v| fmt::value(t.kind, v);
                now.set_label(&if present { f(t.last) } else { "—".into() });
                if t.over_limit() && present {
                    now.add_css_class("error");
                } else {
                    now.remove_css_class("error");
                }
                min.set_label(&f(t.min));
                max.set_label(&f(t.max));
                avg.set_label(&f(t.avg()));
            });
        }
        let c = Rc::downgrade(ctx);
        t.list.connect_row_activated(move |_, row| {
            // Wiersz zerowy to nagłówek tabeli.
            let key = (row.index() as usize)
                .checked_sub(1)
                .and_then(|i| keys.get(i));
            if let (Some((id, class)), Some(c)) = (key, c.upgrade()) {
                sensor_dialog(&c, id, class);
            }
        });
        // Miejsce na cień karty, który inaczej przyciąłby Revealer.
        for set in [
            gtk::ListBox::set_margin_top,
            gtk::ListBox::set_margin_bottom,
            gtk::ListBox::set_margin_start,
            gtk::ListBox::set_margin_end,
        ] {
            set(&t.list, 3);
        }
        let reveal = gtk::Revealer::builder()
            .reveal_child(open)
            .child(&t.list)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .build();
        let (f, id, rv) = (filter.clone(), g.id.clone(), reveal.clone());
        button.connect_clicked(move |_| {
            let open = !rv.reveals_child();
            rv.set_reveal_child(open);
            arrow.set_icon_name(Some(if open {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            }));
            let mut t = f.toggled.borrow_mut();
            if open == default_open {
                t.remove(&id);
            } else {
                t.insert(id.clone());
            }
        });
        let b = vbox(6);
        b.append(&button);
        b.append(&reveal);
        body.append(&b);
    }
    if !any {
        body.append(
            &adw::StatusPage::builder()
                .icon_name("edit-find-symbolic")
                .title("Brak pasujących czujników")
                .description("Spróbuj innej nazwy, na przykład „temperatura” albo „wentylator”.")
                .vexpand(true)
                .build(),
        );
    }
}
