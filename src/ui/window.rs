//! Okno główne: nawigacja, menu, skróty i obieg danych.

use super::{
    board, cpu, devices, disks, gpu, overview, sensors, store::Store, widgets::*, Change, Ctx,
    Page, Width, APP_ID, RES,
};
use crate::{
    helper::Client,
    report,
    sys::{
        sampler::{Control, Sample, Sampler},
        smart::Health,
        Inventory, Root,
    },
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{atomic::Ordering, Arc},
};

// ------------------------------------------------------------------ ustawienia

fn settings_path() -> PathBuf {
    glib::user_config_dir().join("sprzecior/settings.ini")
}

struct Settings {
    width: i32,
    height: i32,
    maximized: bool,
    interval: u64,
}

impl Settings {
    fn load() -> Self {
        let k = glib::KeyFile::new();
        let _ = k.load_from_file(settings_path(), glib::KeyFileFlags::NONE);
        let i = |g: &str, n: &str, d: i32| k.integer(g, n).unwrap_or(d);
        Self {
            width: i("okno", "szerokosc", 1180).clamp(360, 8000),
            height: i("okno", "wysokosc", 800).clamp(300, 8000),
            maximized: k.boolean("okno", "zmaksymalizowane").unwrap_or(false),
            interval: i("pomiar", "odstep_ms", 1000).clamp(500, 10_000) as u64,
        }
    }

    fn save(&self) {
        let k = glib::KeyFile::new();
        k.set_integer("okno", "szerokosc", self.width);
        k.set_integer("okno", "wysokosc", self.height);
        k.set_boolean("okno", "zmaksymalizowane", self.maximized);
        k.set_integer("pomiar", "odstep_ms", self.interval as i32);
        let p = settings_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = k.save_to_file(p);
    }
}

// ----------------------------------------------------------------------- start

pub fn start(app: &adw::Application) {
    if let Some(w) = app.active_window() {
        w.present();
        return;
    }
    let css = gtk::CssProvider::new();
    css.load_from_resource(&format!("{RES}/style.css"));
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &d,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        gtk::IconTheme::for_display(&d).add_resource_path(&format!("{RES}/icons"));
    }
    gtk::Window::set_default_icon_name(APP_ID);

    let set = Settings::load();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Sprzęcior")
        .default_width(set.width)
        .default_height(set.height)
        .maximized(set.maximized)
        .width_request(360)
        .height_request(300)
        .build();
    let toasts = adw::ToastOverlay::new();
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let loading = adw::ToolbarView::new();
    loading.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    loading.set_content(Some(&spinner));
    toasts.set_child(Some(&loading));
    window.set_content(Some(&toasts));
    window.present();

    let root = Root::detect();
    let helper = Arc::new(Client::new(root.clone()));
    glib::spawn_future_local(async move {
        let r = root.clone();
        let inv = gio::spawn_blocking(move || Inventory::collect(&r))
            .await
            .unwrap_or_default();
        let ctx = Rc::new(Ctx {
            root,
            window,
            toasts,
            inv: RefCell::new(Rc::new(inv)),
            store: RefCell::new(Store::default()),
            helper,
            control: RefCell::new(Control::new(set.interval)),
            smart: RefCell::default(),
            recorder: RefCell::default(),
            turned_off: RefCell::default(),
            width: Cell::new(Width::Wide),
            listeners: RefCell::default(),
            unlocking: Cell::new(false),
        });
        let rx = spawn_sampler(&ctx);
        // Strony powstają po pierwszym pomiarze, gdy wiadomo, jakie są czujniki.
        if let Ok(s) = rx.recv().await {
            ctx.store.borrow_mut().push(s);
        }
        let ui = Ui::build(&ctx);
        ui.listen(rx);
    });
}

fn spawn_sampler(ctx: &Rc<Ctx>) -> async_channel::Receiver<Sample> {
    let old = ctx.control.borrow().clone();
    old.stop.store(true, Ordering::Relaxed);
    let control = Control::new(old.interval_ms.load(Ordering::Relaxed));
    control
        .wake_nvidia
        .store(old.wake_nvidia.load(Ordering::Relaxed), Ordering::Relaxed);
    *ctx.control.borrow_mut() = control.clone();
    let inv = ctx.inv();
    let s = Sampler::new(
        ctx.root.clone(),
        inv.gpus.clone(),
        inv.disks.clone(),
        ctx.helper.clone(),
        control,
    );
    let (tx, rx) = async_channel::bounded(2);
    std::thread::Builder::new()
        .name("pomiary".into())
        .spawn(move || s.run(tx))
        .expect("nie można uruchomić wątku pomiarowego");
    rx
}

// ------------------------------------------------------------------------ okno

struct Entry {
    id: &'static str,
    nav: adw::NavigationPage,
    page: Option<Rc<Page>>,
}

type Action = Box<dyn Fn(&Rc<Ui>)>;

struct Ui {
    ctx: Rc<Ctx>,
    entries: Vec<Entry>,
    current: Cell<usize>,
    split: adw::NavigationSplitView,
    list: gtk::ListBox,
    side: Live,
    refreshing: Cell<bool>,
}

fn sidebar_row(title: &str, icon: &str) -> (gtk::ListBoxRow, gtk::Label) {
    let b = hbox(12);
    b.add_css_class("sidebar-row");
    b.append(&gtk::Image::from_icon_name(icon));
    let t = label(title, &[]);
    t.set_hexpand(true);
    b.append(&t);
    let v = label("", &["dim-label", "caption", "num"]);
    b.append(&v);
    (gtk::ListBoxRow::builder().child(&b).build(), v)
}

impl Ui {
    fn build(ctx: &Rc<Ctx>) -> Rc<Self> {
        let dev = devices::new(ctx);
        let dev_split = dev.split.clone();
        let page = |id, p: Rc<Page>| Entry {
            id,
            nav: p.nav.clone(),
            page: Some(p),
        };
        let entries = vec![
            page("overview", overview::new(ctx)),
            page("cpu", cpu::new(ctx)),
            page("board", board::new(ctx)),
            page("gpu", gpu::new(ctx)),
            page("disks", disks::new(ctx)),
            page("sensors", sensors::new(ctx)),
            Entry {
                id: "devices",
                nav: dev.nav,
                page: None,
            },
        ];
        let icons = [
            "sprzecior-overview-symbolic",
            "sprzecior-cpu-symbolic",
            "sprzecior-board-symbolic",
            "sprzecior-gpu-symbolic",
            "drive-harddisk-symbolic",
            "sprzecior-sensors-symbolic",
            "sprzecior-devices-symbolic",
        ];
        let list = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar"])
            .build();
        let mut side = Live::default();
        for (e, icon) in entries.iter().zip(icons) {
            let (row, value) = sidebar_row(&e.nav.title(), icon);
            list.append(&row);
            match e.id {
                "cpu" => side.on(two(&value, "cpu.load", "cpu.temp")),
                "board" => side.on(two(&value, "mem.percent", "")),
                "gpu" => side.on(two(&value, "gpu0.load", "gpu0.temp1")),
                "disks" => side.on(move |c| {
                    let worst = c
                        .inv()
                        .disks
                        .iter()
                        .map(|d| c.health(&d.dev))
                        .max()
                        .unwrap_or_default();
                    let known = worst != Health::Unknown;
                    value.set_label(if known { worst.label() } else { "" });
                    value.set_css_classes(&if known {
                        ["pill-status", worst.css()]
                    } else {
                        ["caption", "dim-label"]
                    });
                }),
                "devices" => side.on(move |c| {
                    let n = c
                        .inv()
                        .devices
                        .iter()
                        .filter(|d| d.status.is_problem())
                        .count();
                    value.set_label(&if n > 0 { n.to_string() } else { String::new() });
                    value.set_css_classes(if n > 0 {
                        &["pill-status", "caution"]
                    } else {
                        &["caption"]
                    });
                    value.set_tooltip_text((n > 0).then_some("Urządzenia wymagające uwagi"));
                }),
                _ => {}
            }
        }

        let menu = gio::Menu::new();
        let m = gio::Menu::new();
        m.append(Some("Odśwież spis sprzętu"), Some("win.refresh"));
        m.append(Some("Zapisz raport…"), Some("win.report"));
        menu.append_section(None, &m);
        let sub = gio::Menu::new();
        for (t, ms) in [("0,5 s", 500), ("1 s", 1000), ("2 s", 2000), ("5 s", 5000)] {
            sub.append(Some(t), Some(&format!("win.interval({ms})")));
        }
        let m = gio::Menu::new();
        m.append_submenu(Some("Częstotliwość pomiarów"), &sub);
        menu.append_section(None, &m);
        let m = gio::Menu::new();
        m.append(Some("Skróty klawiszowe"), Some("win.shortcuts"));
        m.append(Some("O programie"), Some("win.about"));
        menu.append_section(None, &m);

        let hb = adw::HeaderBar::new();
        hb.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .tooltip_text("Menu główne")
                .primary(true)
                .menu_model(&menu)
                .build(),
        );
        let bars = adw::ToolbarView::new();
        bars.add_top_bar(&hb);
        bars.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&list)
                .build(),
        ));
        if ctx.root.is_test() {
            let l = label(
                "Dane testowe, nie z tego komputera",
                &["dim-label", "caption"],
            );
            l.set_wrap(true);
            l.set_margin_start(18);
            l.set_margin_end(18);
            l.set_margin_bottom(14);
            bars.add_bottom_bar(&l);
        }
        let split = adw::NavigationSplitView::builder()
            .sidebar(
                &adw::NavigationPage::builder()
                    .title("Sprzęcior")
                    .child(&bars)
                    .build(),
            )
            .content(&entries[0].nav)
            .min_sidebar_width(230.0)
            .max_sidebar_width(270.0)
            .build();
        ctx.toasts.set_child(Some(&split));

        // Wąskie okno: jedna kolumna. Średnie: szczegóły urządzenia na wierzchu.
        let cond = |s: &str| adw::BreakpointCondition::parse(s).expect("poprawny warunek");
        let medium = adw::Breakpoint::new(cond("max-width: 980sp"));
        medium.add_setter(&dev_split, "collapsed", Some(&true.to_value()));
        medium.add_setter(&dev_split, "show-sidebar", Some(&false.to_value()));
        let narrow = adw::Breakpoint::new(cond("max-width: 720sp"));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        narrow.add_setter(&dev_split, "collapsed", Some(&true.to_value()));
        narrow.add_setter(&dev_split, "show-sidebar", Some(&false.to_value()));
        for (b, w) in [(medium, Width::Medium), (narrow, Width::Narrow)] {
            for (on, w) in [(true, w), (false, Width::Wide)] {
                let c = Rc::downgrade(ctx);
                let f = move |_: &adw::Breakpoint| {
                    if let Some(c) = c.upgrade() {
                        set_width(c, w);
                    }
                };
                if on {
                    b.connect_apply(f);
                } else {
                    b.connect_unapply(f);
                }
            }
            ctx.window.add_breakpoint(b);
        }

        let ui = Rc::new(Self {
            ctx: ctx.clone(),
            entries,
            current: Cell::new(0),
            split,
            list,
            side,
            refreshing: Cell::new(false),
        });
        ui.list.select_row(ui.list.row_at_index(0).as_ref());
        let u = ui.clone();
        ui.list.connect_row_selected(move |_, r| {
            if let Some(r) = r {
                u.show(r.index() as usize);
            }
        });
        // W wąskim oknie ponowne stuknięcie zaznaczonej pozycji też otwiera stronę.
        let u = ui.clone();
        ui.list
            .connect_row_activated(move |_, _| u.split.set_show_content(true));

        ui.actions();
        let u = ui.clone();
        ctx.window.connect_close_request(move |w| {
            let (width, height) = w.default_size();
            Settings {
                width,
                height,
                maximized: w.is_maximized(),
                interval: u.ctx.interval(),
            }
            .save();
            u.ctx.control.borrow().stop.store(true, Ordering::Relaxed);
            glib::Propagation::Proceed
        });
        let u = ui.clone();
        ctx.on_change(move |_| u.side.run(&u.ctx));
        ui.side.run(ctx);
        // Dane testowe nie wymagają hasła, chyba że sprawdzamy ekran przed odblokowaniem.
        if ctx.root.is_test() && std::env::var_os("SPRZECIOR_LOCKED").is_none() {
            ctx.unlock();
        }
        ui
    }

    fn show(&self, i: usize) {
        let Some(e) = self.entries.get(i) else { return };
        self.current.set(i);
        self.split.set_content(Some(&e.nav));
        self.split.set_show_content(true);
        self.ctx.control.borrow().wake_nvidia.store(
            matches!(e.id, "overview" | "gpu" | "sensors"),
            Ordering::Relaxed,
        );
        if let Some(p) = &e.page {
            p.update(&self.ctx);
        }
    }

    fn listen(self: &Rc<Self>, rx: async_channel::Receiver<Sample>) {
        let ui = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(s) = rx.recv().await {
                ui.sample(s);
            }
        });
    }

    fn sample(&self, s: Sample) {
        let c = &self.ctx;
        let new = {
            let mut st = c.store.borrow_mut();
            let before = st.tracks.len();
            st.push(s);
            st.tracks.len() > before
        };
        if new {
            c.emit(Change::Sensors);
        }
        self.side.run(c);
        if let Some(p) = &self.entries[self.current.get()].page {
            p.update(c);
        }
        let failed = match c.recorder.borrow_mut().as_mut() {
            Some(r) => r.write(&c.store.borrow()).err(),
            None => None,
        };
        if let Some(e) = failed {
            c.recorder.borrow_mut().take();
            c.toast(&format!("Przerwano zapis odczytów: {e}"));
        }
    }

    fn refresh(self: &Rc<Self>) {
        if self.refreshing.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let c = &ui.ctx;
            let r = c.root.clone();
            if let Ok(mut inv) = gio::spawn_blocking(move || Inventory::collect(&r)).await {
                // Tablica SMBIOS nie zmienia się w trakcie pracy systemu.
                if inv.board.smbios.is_none() {
                    inv.board.smbios = c.inv().board.smbios.clone();
                }
                c.set_inventory(inv);
                ui.listen(spawn_sampler(c));
                c.emit(Change::Inventory);
                if c.helper.unlocked() {
                    c.load_privileged().await;
                }
            }
            ui.refreshing.set(false);
        });
    }

    fn save_report(self: &Rc<Self>) {
        let c = self.ctx.clone();
        glib::spawn_future_local(async move {
            let q = adw::AlertDialog::builder()
                .heading("Dołączyć numery seryjne?")
                .body("Jeśli raport trafi na forum lub do zgłoszenia błędu, lepiej je pominąć.")
                .close_response("cancel")
                .default_response("no")
                .build();
            q.add_responses(&[("cancel", "Anuluj"), ("yes", "Dołącz"), ("no", "Pomiń")]);
            q.set_response_appearance("no", adw::ResponseAppearance::Suggested);
            let serials = match q.choose_future(Some(&c.window)).await.as_str() {
                "yes" => true,
                "no" => false,
                _ => return,
            };
            let d = gtk::FileDialog::builder()
                .title("Zapis raportu")
                .initial_name("raport-sprzecior.txt")
                .build();
            let Ok(f) = d.save_future(Some(&c.window)).await else {
                return;
            };
            let t = report::text(
                &c.inv(),
                &c.smart.borrow(),
                &c.store.borrow().sample.groups,
                serials,
            );
            let r = f
                .replace_contents_future(t, None, false, gio::FileCreateFlags::NONE)
                .await;
            match r {
                Ok(_) => c.toast("Zapisano raport"),
                Err((_, e)) => c.toast(&format!("Nie udało się zapisać raportu: {e}")),
            }
        });
    }

    fn actions(self: &Rc<Self>) {
        let w = &self.ctx.window;
        let add = |name: &str, f: Action| {
            let a = gio::SimpleAction::new(name, None);
            let ui = self.clone();
            a.connect_activate(move |_, _| f(&ui));
            w.add_action(&a);
        };
        add("refresh", Box::new(|u| u.refresh()));
        add("report", Box::new(|u| u.save_report()));
        add("about", Box::new(|u| about(&u.ctx)));
        add("shortcuts", Box::new(|u| shortcuts(&u.ctx)));
        add(
            "search",
            Box::new(|u| {
                // Na stronach bez wyszukiwarki przechodzimy do listy urządzeń.
                let e = &u.entries[u.current.get()];
                if !matches!(e.id, "sensors" | "devices") {
                    u.ctx.goto("devices");
                }
                let nav = &u.entries[u.current.get()].nav;
                let _ = WidgetExt::activate_action(nav, "page.search", None);
            }),
        );
        let goto = gio::SimpleAction::new("goto", Some(glib::VariantTy::STRING));
        let ui = self.clone();
        goto.connect_activate(move |_, p| {
            let id = p.and_then(|p| p.str().map(str::to_string));
            if let Some(i) = ui.entries.iter().position(|e| Some(e.id) == id.as_deref()) {
                ui.list.select_row(ui.list.row_at_index(i as i32).as_ref());
            }
        });
        w.add_action(&goto);
        let interval = gio::SimpleAction::new_stateful(
            "interval",
            Some(glib::VariantTy::INT32),
            &(self.ctx.interval() as i32).to_variant(),
        );
        let ui = self.clone();
        interval.connect_activate(move |a, p| {
            if let Some(ms) = p.and_then(|p| p.get::<i32>()) {
                a.set_state(&ms.to_variant());
                let c = ui.ctx.control.borrow();
                c.interval_ms.store(ms as u64, Ordering::Relaxed);
            }
        });
        w.add_action(&interval);

        if let Some(app) = w.application() {
            for (a, k) in [
                ("win.refresh", "F5"),
                ("win.report", "<Ctrl>s"),
                ("win.search", "<Ctrl>f"),
                ("win.shortcuts", "<Ctrl>question"),
                ("window.close", "<Ctrl>w"),
                ("app.quit", "<Ctrl>q"),
            ] {
                app.set_accels_for_action(a, &[k]);
            }
            for (i, e) in self.entries.iter().enumerate() {
                let k = format!("<Alt>{}", i + 1);
                app.set_accels_for_action(&format!("win.goto::{}", e.id), &[&k]);
            }
        }
    }
}

/// Zapamiętuje szerokość i przebudowuje tabele już po ułożeniu okna.
fn set_width(ctx: Rc<Ctx>, w: Width) {
    let old = ctx.width.replace(w);
    glib::idle_add_local_once(move || {
        if ctx.width.get() == w && old != w {
            ctx.emit(Change::Width);
        }
    });
}

/// Podpis w pasku bocznym z jedną lub dwiema wartościami na żywo.
fn two(l: &gtk::Label, a: &'static str, b: &'static str) -> impl Fn(&Ctx) + 'static {
    let l = l.clone();
    move |c| {
        let s = c.store.borrow();
        let v: Vec<String> = [a, b].iter().filter_map(|i| s.text(i)).collect();
        l.set_label(&v.join("  "));
    }
}

fn about(ctx: &Ctx) {
    let d = adw::AboutDialog::builder()
        .application_name("Sprzęcior")
        .application_icon(APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(
            "Informacje o procesorze, płycie, pamięci i kartach graficznych, czujniki na żywo, \
             stan dysków oraz menedżer urządzeń.",
        )
        .developer_name("Jarogniew13k")
        .website("https://github.com/Jarogniew13k/Sprzecior")
        .issue_url("https://github.com/Jarogniew13k/Sprzecior/issues")
        .license_type(gtk::License::Gpl30)
        .build();
    d.present(Some(&ctx.window));
}

fn shortcuts(ctx: &Ctx) {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for (t, k) in [
        ("Przejdź do strony", "<Alt>1...7"),
        ("Szukaj", "<Ctrl>f"),
        ("Odśwież spis sprzętu", "F5"),
        ("Zapisz raport", "<Ctrl>s"),
        ("Zamknij program", "<Ctrl>q"),
    ] {
        let r = adw::ActionRow::builder().title(t).build();
        let s = gtk::ShortcutLabel::new(k);
        s.set_valign(gtk::Align::Center);
        r.add_suffix(&s);
        list.append(&r);
    }
    list.set_margin_top(6);
    list.set_margin_bottom(18);
    list.set_margin_start(18);
    list.set_margin_end(18);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&list));
    adw::Dialog::builder()
        .title("Skróty klawiszowe")
        .content_width(420)
        .child(&tv)
        .build()
        .present(Some(&ctx.window));
}
