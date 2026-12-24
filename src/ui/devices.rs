//! Menedżer urządzeń: drzewo po lewej, właściwości po prawej.

use super::{widgets::*, Change, Ctx};
use crate::{
    helper::Request,
    sys::devices::{candidate_modules, Category, Device, Status, Toggle},
};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    process::{Command, Stdio},
    rc::Rc,
};

enum Node {
    Category(Category, Vec<usize>, bool),
    Device(usize),
}

struct State {
    query: RefCell<String>,
    by_connection: Cell<bool>,
    hidden: Cell<bool>,
    selected: RefCell<Option<std::path::PathBuf>>,
}

struct View {
    ctx: std::rc::Weak<Ctx>,
    state: State,
    tree: adw::Bin,
    detail: gtk::Box,
    split: adw::OverlaySplitView,
}

pub struct DevicesPage {
    pub nav: adw::NavigationPage,
    pub split: adw::OverlaySplitView,
}

pub fn new(ctx: &Rc<Ctx>) -> DevicesPage {
    let tree = adw::Bin::new();
    let detail = vbox(18);
    detail.set_margin_top(12);
    detail.set_margin_bottom(24);
    detail.set_margin_start(16);
    detail.set_margin_end(16);
    let detail_sw = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&detail)
        .build();
    let split = adw::OverlaySplitView::builder()
        .sidebar_position(gtk::PackType::End)
        .sidebar(&detail_sw)
        .content(&tree)
        .min_sidebar_width(330.0)
        .max_sidebar_width(460.0)
        .sidebar_width_fraction(0.46)
        .build();
    let view = Rc::new(View {
        ctx: Rc::downgrade(ctx),
        state: State {
            query: RefCell::default(),
            by_connection: false.into(),
            hidden: false.into(),
            selected: RefCell::default(),
        },
        tree,
        detail,
        split: split.clone(),
    });

    let header = adw::HeaderBar::new();
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Szukaj urządzenia, producenta lub sterownika")
        .hexpand(true)
        .build();
    let clamp = adw::Clamp::builder()
        .maximum_size(420)
        .child(&search)
        .build();
    header.set_title_widget(Some(&clamp));
    let v = view.clone();
    search.connect_search_changed(move |s| {
        v.state.query.replace(s.text().trim().to_string());
        v.rebuild();
    });

    let actions = gio::SimpleActionGroup::new();
    let focus = gio::SimpleAction::new("search", None);
    let s = search.clone();
    focus.connect_activate(move |_, _| {
        s.grab_focus();
    });
    actions.add_action(&focus);
    let mode = gio::SimpleAction::new_stateful(
        "view",
        Some(glib::VariantTy::STRING),
        &"type".to_variant(),
    );
    let v = view.clone();
    mode.connect_activate(move |a, p| {
        if let Some(p) = p {
            a.set_state(p);
            v.state.by_connection.set(p.str() == Some("connection"));
            v.rebuild();
        }
    });
    actions.add_action(&mode);
    let hidden = gio::SimpleAction::new_stateful("hidden", None, &false.to_variant());
    let v = view.clone();
    hidden.connect_activate(move |a, _| {
        let on = !v.state.hidden.get();
        a.set_state(&on.to_variant());
        v.state.hidden.set(on);
        v.rebuild();
    });
    actions.add_action(&hidden);
    let rescan = gio::SimpleAction::new("rescan-bus", None);
    let c = Rc::downgrade(ctx);
    rescan.connect_activate(move |_, _| {
        let Some(c) = c.upgrade() else { return };
        glib::spawn_future_local(async move {
            if !c.ensure_unlocked().await {
                return;
            }
            match c.request(Request::Rescan).await {
                Ok(_) => {
                    let _ = WidgetExt::activate_action(&c.window, "win.refresh", None);
                }
                Err(e) => c.toast(&e),
            }
        });
    });
    actions.add_action(&rescan);

    let menu = gio::Menu::new();
    let m = gio::Menu::new();
    m.append(Some("Według typu"), Some("page.view::type"));
    m.append(Some("Według połączenia"), Some("page.view::connection"));
    menu.append_section(Some("Widok"), &m);
    let m = gio::Menu::new();
    m.append(Some("Pokaż ukryte urządzenia"), Some("page.hidden"));
    m.append(
        Some("Wyszukaj nowe urządzenia PCI"),
        Some("page.rescan-bus"),
    );
    menu.append_section(None, &m);
    header.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Widok i akcje")
            .menu_model(&menu)
            .build(),
    );
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Odśwież spis sprzętu (F5)")
        .action_name("win.refresh")
        .build();
    header.pack_end(&refresh);

    let bars = adw::ToolbarView::new();
    bars.add_top_bar(&header);
    bars.set_content(Some(&split));
    let nav = adw::NavigationPage::builder()
        .title("Urządzenia")
        .child(&bars)
        .build();
    nav.insert_action_group("page", Some(&actions));

    view.rebuild();
    view.show_detail(None);
    let v = view.clone();
    ctx.on_change(move |c| {
        if c == Change::Inventory {
            v.rebuild();
        }
    });
    DevicesPage { nav, split }
}

fn status_icon(s: Status) -> Option<(&'static str, &'static str)> {
    match s {
        Status::NoDriver => Some(("dialog-warning-symbolic", "warning")),
        Status::Disabled => Some(("process-stop-symbolic", "dim-label")),
        _ => None,
    }
}

impl View {
    fn visible(&self, inv: &[Device]) -> Vec<usize> {
        let q = self.state.query.borrow();
        (0..inv.len())
            .filter(|i| self.state.hidden.get() || !inv[*i].hidden)
            .filter(|i| q.is_empty() || inv[*i].matches(&q))
            .collect()
    }

    fn rebuild(self: &Rc<Self>) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        let inv = ctx.inv();
        let vis = self.visible(&inv.devices);
        let searching = !self.state.query.borrow().is_empty();
        let connection = self.state.by_connection.get() && !searching;

        let root = gio::ListStore::new::<glib::BoxedAnyObject>();
        if connection {
            for i in vis.iter().filter(|i| inv.devices[**i].parent.is_none()) {
                root.append(&glib::BoxedAnyObject::new(Node::Device(*i)));
            }
        } else {
            let mut cats: BTreeMap<glib::CollationKey, (Category, Vec<usize>)> = BTreeMap::new();
            for i in &vis {
                let c = inv.devices[*i].category;
                cats.entry(glib::CollationKey::from(c.label()))
                    .or_insert((c, vec![]))
                    .1
                    .push(*i);
            }
            for (c, mut l) in cats.into_values() {
                l.sort_by_key(|i| {
                    let d = &inv.devices[*i];
                    // Procesory mają tę samą nazwę, więc liczy się kolejność wątków.
                    let key = if c == Category::Cpu { "" } else { &d.name };
                    glib::CollationKey::from(key)
                });
                let bad = l.iter().any(|i| inv.devices[*i].status.is_problem());
                root.append(&glib::BoxedAnyObject::new(Node::Category(c, l, bad)));
            }
        }
        if vis.is_empty() {
            let s = adw::StatusPage::builder()
                .icon_name("edit-find-symbolic")
                .title("Brak wyników")
                .description("Szukaj po nazwie, producencie, sterowniku albo identyfikatorze, np. 1002:744C.")
                .build();
            self.tree.set_child(Some(&s));
            return;
        }

        let inv2 = inv.clone();
        let shown = Rc::new(vis);
        let model = gtk::TreeListModel::new(root, false, connection || searching, move |o| {
            let node = o.downcast_ref::<glib::BoxedAnyObject>()?.borrow::<Node>();
            let kids: Vec<usize> = match &*node {
                Node::Category(_, l, _) => l.clone(),
                Node::Device(i) if connection => shown
                    .iter()
                    .copied()
                    .filter(|k| inv2.devices[*k].parent == Some(*i))
                    .collect(),
                Node::Device(_) => vec![],
            };
            if kids.is_empty() {
                return None;
            }
            let s = gio::ListStore::new::<glib::BoxedAnyObject>();
            for k in kids {
                s.append(&glib::BoxedAnyObject::new(Node::Device(k)));
            }
            Some(s.upcast())
        });

        // Kategorie z problemami są od razu rozwinięte, jak w Windows.
        let mut i = 0;
        while let Some(row) = model.item(i).and_downcast::<gtk::TreeListRow>() {
            if let Some(o) = row.item().and_downcast::<glib::BoxedAnyObject>() {
                if matches!(&*o.borrow::<Node>(), Node::Category(_, _, true)) {
                    row.set_expanded(true);
                }
            }
            i += 1;
        }

        let sel = gtk::SingleSelection::builder()
            .model(&model)
            .autoselect(false)
            .can_unselect(true)
            .build();
        sel.set_selected(gtk::INVALID_LIST_POSITION);

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let b = hbox(10);
            b.append(&gtk::Image::new());
            let l = label("", &[]);
            l.set_ellipsize(pango::EllipsizeMode::End);
            l.set_hexpand(true);
            b.append(&l);
            b.append(&label("", &["dim-label", "caption", "num"]));
            b.append(&gtk::Image::new());
            let e = gtk::TreeExpander::new();
            e.set_child(Some(&b));
            it.set_child(Some(&e));
        });
        let inv3 = inv.clone();
        factory.connect_bind(move |_, it| {
            let it = it.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(row), Some(e)) = (
                it.item().and_downcast::<gtk::TreeListRow>(),
                it.child().and_downcast::<gtk::TreeExpander>(),
            ) else {
                return;
            };
            e.set_list_row(Some(&row));
            let Some(o) = row.item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let mut w = e.child().and_then(|b| b.first_child());
            let mut next = || {
                let x = w.clone();
                w = x.as_ref().and_then(|x| x.next_sibling());
                x
            };
            let (Some(icon), Some(text), Some(note), Some(mark)) = (
                next().and_downcast::<gtk::Image>(),
                next().and_downcast::<gtk::Label>(),
                next().and_downcast::<gtk::Label>(),
                next().and_downcast::<gtk::Image>(),
            ) else {
                return;
            };
            mark.set_css_classes(&[]);
            mark.set_icon_name(None);
            let node = o.borrow::<Node>();
            match &*node {
                Node::Category(c, l, _) => {
                    icon.set_icon_name(Some(c.icon()));
                    text.set_label(c.label());
                    text.set_css_classes(&["heading"]);
                    note.set_label(&l.len().to_string());
                }
                Node::Device(i) => {
                    let d = &inv3.devices[*i];
                    icon.set_icon_name(Some(d.category.icon()));
                    text.set_label(&d.name);
                    text.set_css_classes(if d.status == Status::Disabled || d.hidden {
                        &["dim-label"]
                    } else {
                        &[]
                    });
                    note.set_label(if d.category == Category::Cpu {
                        &d.address
                    } else {
                        ""
                    });
                    if let Some((name, class)) = status_icon(d.status) {
                        mark.set_icon_name(Some(name));
                        mark.add_css_class(class);
                    }
                }
            }
        });

        let lv = gtk::ListView::builder()
            .model(&sel)
            .factory(&factory)
            .css_classes(["navigation-sidebar", "device-tree"])
            .build();
        // Podwójne kliknięcie lub Enter rozwija gałąź.
        let m = model.clone();
        let v = Rc::downgrade(self);
        lv.connect_activate(move |_, pos| {
            let Some(row) = m.row(pos) else { return };
            if row.is_expandable() {
                row.set_expanded(!row.is_expanded());
            } else if let Some(v) = v.upgrade() {
                v.split.set_show_sidebar(true);
            }
        });
        let v = Rc::downgrade(self);
        let inv4 = inv.clone();
        sel.connect_selected_item_notify(move |s| {
            let Some(v) = v.upgrade() else { return };
            let d = s
                .selected_item()
                .and_downcast::<gtk::TreeListRow>()
                .and_then(|r| r.item())
                .and_downcast::<glib::BoxedAnyObject>()
                .and_then(|o| match &*o.borrow::<Node>() {
                    Node::Device(i) => Some(inv4.devices[*i].clone()),
                    _ => None,
                });
            if let Some(d) = d {
                v.show_detail(Some(&d));
                if v.split.is_collapsed() {
                    v.split.set_show_sidebar(true);
                }
            }
        });
        let sw = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&lv)
            .build();
        self.tree.set_child(Some(&sw));

        // Po odświeżeniu spisu pokazujemy aktualny stan tego samego urządzenia.
        let path = self.state.selected.borrow().clone();
        if let Some(p) = path {
            let d = inv.devices.iter().find(|d| d.sysfs == p);
            self.show_detail(d);
        }
    }

    fn show_detail(self: &Rc<Self>, d: Option<&Device>) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        clear(&self.detail);
        self.state.selected.replace(d.map(|d| d.sysfs.clone()));
        let Some(d) = d else {
            self.detail.append(
                &adw::StatusPage::builder()
                    .icon_name("sprzecior-devices-symbolic")
                    .title("Wybierz urządzenie")
                    .description("Tu pojawi się jego stan, sterownik i zasoby.")
                    .vexpand(true)
                    .build(),
            );
            return;
        };

        let head = hbox(14);
        let icon = gtk::Image::from_icon_name(d.category.icon());
        icon.set_pixel_size(32);
        icon.set_valign(gtk::Align::Start);
        head.append(&icon);
        let t = vbox(4);
        t.set_hexpand(true);
        let n = label(&d.name, &["title-3"]);
        n.set_wrap(true);
        n.set_wrap_mode(pango::WrapMode::WordChar);
        t.append(&n);
        t.append(&label(d.category.label(), &["dim-label"]));
        head.append(&t);
        self.detail.append(&head);

        let (class, text, note) = match d.status {
            Status::Ok => ("good", "Działa poprawnie", None),
            Status::Passive => (
                "neutral",
                "Bez sterownika",
                Some("To urządzenie zwykle nie potrzebuje osobnego sterownika."),
            ),
            Status::NoDriver => (
                "caution",
                "Brak sterownika",
                Some("Jądro nie znalazło sterownika, więc urządzenie nie działa."),
            ),
            Status::Disabled => ("neutral", "Wyłączone", None),
        };
        let b = vbox(8);
        let p = label(text, &["pill-status", class]);
        p.set_halign(gtk::Align::Start);
        b.append(&p);
        let advice = label(note.unwrap_or(""), &["dim-label"]);
        advice.set_wrap(true);
        advice.set_visible(note.is_some());
        b.append(&advice);
        self.detail.append(&b);
        if d.status == Status::NoDriver {
            if let Some(m) = d.modalias.clone() {
                let root = ctx.root.clone();
                glib::spawn_future_local(async move {
                    let mods = gio::spawn_blocking(move || candidate_modules(&root, &m))
                        .await
                        .unwrap_or_default();
                    advice.set_label(&if mods.is_empty() {
                        "Żaden moduł w zainstalowanym jądrze nie obsługuje tego urządzenia. \
                         Może wymagać pakietu ze sterownikiem producenta."
                            .to_string()
                    } else {
                        format!(
                            "Pasujący moduł jądra: {}. Nie jest załadowany albo nie zdołał uruchomić urządzenia.",
                            mods.join(", ")
                        )
                    });
                });
            }
        }
        self.toggle_button(&ctx, d);

        let s = Spec::new("Ogólne");
        if !d.vendor.is_empty() {
            s.row("Producent", &d.vendor);
        }
        s.row("Magistrala", d.bus);
        if !d.address.is_empty() {
            s.row("Położenie", &d.address);
        }
        if let Some(p) = d.parent.and_then(|p| ctx.inv().devices.get(p).cloned()) {
            s.row("Podłączone do", &p.name);
        }
        for (k, v) in &d.props {
            s.row(k, v);
        }
        self.detail.append(&s.root);

        if !d.drivers.is_empty() {
            let s = Rc::new(Spec::new("Sterownik"));
            s.row("Nazwa", d.drivers.join(", "));
            self.detail.append(&s.root);
            if let (Some(m), false) = (d.modules.first().cloned(), ctx.root.is_test()) {
                let s = s.clone();
                glib::spawn_future_local(async move {
                    let info = gio::spawn_blocking(move || modinfo(&m))
                        .await
                        .unwrap_or_default();
                    for (k, v) in info {
                        s.row(k, v);
                    }
                });
            } else if let Some(m) = d.modules.first() {
                s.row("Moduł jądra", m);
            }
        }

        if !d.resources.is_empty() {
            let s = Spec::new("Zasoby");
            for (k, v) in &d.resources {
                s.row(k, v);
            }
            self.detail.append(&s.root);
        }

        let s = Spec::new("Identyfikatory");
        s.opt("Identyfikator sprzętu", d.hw_id.as_ref());
        s.opt("Alias modułu", d.modalias.as_ref());
        s.row("Ścieżka w sysfs", d.sysfs.display().to_string());
        self.detail.append(&s.root);

        if matches!(d.bus, "PCI" | "USB") && !ctx.root.is_test() {
            let id = d.log_id();
            let detail = self.detail.downgrade();
            let me = Rc::downgrade(self);
            let path = d.sysfs.clone();
            glib::spawn_future_local(async move {
                let l = gio::spawn_blocking(move || kernel_log(&id))
                    .await
                    .unwrap_or_default();
                let same = me
                    .upgrade()
                    .is_some_and(|v| v.state.selected.borrow().as_ref() == Some(&path));
                if let (Some(detail), true, false) = (detail.upgrade(), same, l.is_empty()) {
                    let t = label(&l.join("\n"), &["log"]);
                    t.set_wrap(true);
                    t.set_wrap_mode(pango::WrapMode::WordChar);
                    t.set_selectable(true);
                    t.set_focusable(false);
                    let c = vbox(0);
                    c.add_css_class("card");
                    c.add_css_class("dimm");
                    c.append(&t);
                    detail.append(&section("Zdarzenia jądra", &c));
                }
            });
        }
    }

    fn toggle_button(self: &Rc<Self>, ctx: &Rc<Ctx>, d: &Device) {
        // Urządzenie bez sterownika można najwyżej spróbować podłączyć ponownie.
        let off = matches!(d.status, Status::Disabled | Status::NoDriver);
        let req = match (&d.toggle, off) {
            (Toggle::Pci(a), false) => Request::PciDisable { addr: a.clone() },
            (Toggle::Pci(a), true) => Request::PciEnable { addr: a.clone() },
            (Toggle::Usb(a), off) => Request::Usb {
                dev: a.clone(),
                on: off,
            },
            (Toggle::Blocked(why), _) => {
                let b = gtk::Button::builder()
                    .label("Wyłącz urządzenie")
                    .sensitive(false)
                    .halign(gtk::Align::Start)
                    .build();
                let w = vbox(6);
                w.append(&b);
                let l = label(why, &["dim-label", "caption"]);
                l.set_wrap(true);
                w.append(&l);
                self.detail.append(&w);
                return;
            }
            (Toggle::None, _) => return,
        };
        let text = match d.status {
            Status::NoDriver => "Spróbuj podłączyć sterownik",
            Status::Disabled => "Włącz urządzenie",
            _ => "Wyłącz urządzenie",
        };
        let b = gtk::Button::builder()
            .label(text)
            .halign(gtk::Align::Start)
            .build();
        let (ctx, name) = (Rc::downgrade(ctx), d.name.clone());
        b.connect_clicked(move |_| {
            let Some(ctx) = ctx.upgrade() else { return };
            let (req, name) = (req.clone(), name.clone());
            glib::spawn_future_local(async move {
                if !off && !confirm(&ctx, &name).await {
                    return;
                }
                if !ctx.ensure_unlocked().await {
                    return;
                }
                let pci = match &req {
                    Request::PciDisable { addr } | Request::PciEnable { addr } => {
                        Some(addr.clone())
                    }
                    _ => None,
                };
                match ctx.request(req).await {
                    Ok(_) => {
                        if let Some(a) = pci {
                            let mut t = ctx.turned_off.borrow_mut();
                            if off {
                                t.remove(&a);
                            } else {
                                t.insert(a);
                            }
                        }
                        // Jądro potrzebuje chwili na podłączenie sterownika.
                        glib::timeout_future(std::time::Duration::from_millis(500)).await;
                        ctx.toast(&format!(
                            "{name}: {}",
                            if off { "włączono" } else { "wyłączono" }
                        ));
                        let _ = WidgetExt::activate_action(&ctx.window, "win.refresh", None);
                    }
                    Err(e) => ctx.toast(&format!("Nie udało się: {e}")),
                }
            });
        });
        self.detail.append(&b);
    }
}

async fn confirm(ctx: &Ctx, name: &str) -> bool {
    let d = adw::AlertDialog::builder()
        .heading("Wyłączyć urządzenie?")
        .body(format!(
            "„{name}” przestanie działać do ponownego włączenia tutaj albo do restartu komputera."
        ))
        .close_response("cancel")
        .default_response("cancel")
        .build();
    d.add_responses(&[("cancel", "Anuluj"), ("off", "Wyłącz")]);
    d.set_response_appearance("off", adw::ResponseAppearance::Destructive);
    d.choose_future(Some(&ctx.window)).await == "off"
}

fn run(cmds: &[&str], args: &[&str]) -> Option<String> {
    cmds.iter().find_map(|c| {
        let o = Command::new(c)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&o.stdout).into_owned())
    })
}

fn modinfo(module: &str) -> Vec<(&'static str, String)> {
    let t = run(
        &["modinfo", "/usr/sbin/modinfo", "/sbin/modinfo"],
        &["--", module],
    )
    .unwrap_or_default();
    let get = |k: &str| {
        t.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(':'))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let mut out = vec![("Moduł jądra", module.to_string())];
    out.extend(get("description").map(|v| ("Opis", v)));
    out.extend(get("version").map(|v| ("Wersja", v)));
    out.extend(get("filename").map(|v| {
        let v = if v.contains("builtin") {
            "wbudowany w jądro".into()
        } else {
            v
        };
        ("Plik", v)
    }));
    out.extend(get("license").map(|v| ("Licencja", v)));
    out.extend(get("signer").map(|v| ("Podpis", v)));
    out
}

/// Ostatnie wpisy z dziennika jądra dotyczące urządzenia.
fn kernel_log(id: &str) -> Vec<String> {
    let args = ["-k", "-b", "-q", "--no-pager", "-o", "short"];
    let t = run(&["journalctl"], &args).unwrap_or_default();
    let mut v: Vec<String> = t
        .lines()
        .filter(|l| {
            // „1-2” nie może pasować do „1-2.3” ani „11-2”.
            l.match_indices(id).any(|(i, _)| {
                let before = l[..i].chars().next_back();
                let after = l[i + id.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '-')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '-')
            })
        })
        .map(|l| match l.split_once("kernel: ") {
            Some((time, msg)) => {
                let t: Vec<&str> = time.split_whitespace().take(3).collect();
                format!("{}  {msg}", t.join(" "))
            }
            None => l.to_string(),
        })
        .collect();
    v.split_off(v.len().saturating_sub(15))
}
