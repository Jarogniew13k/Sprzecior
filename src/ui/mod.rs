//! Interfejs libadwaita.

mod board;
mod cpu;
mod devices;
mod disks;
mod gpu;
mod layout;
mod overview;
mod sensors;
mod store;
mod widgets;
pub mod window;

use crate::{
    helper::{Client, Request},
    sys::{devices::Status, sampler::Control, smart, smart::Smart, Inventory, Root},
};
use adw::prelude::*;
use gtk::{gio, glib};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{atomic::Ordering, Arc},
};
use store::Store;
use widgets::Live;

pub const APP_ID: &str = "io.github.Jarogniew13k.Sprzecior";
pub const RES: &str = "/io/github/Jarogniew13k/Sprzecior";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Nowy spis sprzętu.
    Inventory,
    /// Nadeszły dane SMART.
    Smart,
    /// Znana jest już tablica SMBIOS.
    Smbios,
    /// Pojawiły się nowe czujniki.
    Sensors,
    /// Zmienił się stan dostępu administratora.
    Access,
    /// Okno przekroczyło próg szerokości.
    Width,
}

/// Ile miejsca mają tabele.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Width {
    Narrow,
    Medium,
    Wide,
}

type Listener = Rc<dyn Fn(Change)>;

/// Wspólny stan wszystkich stron.
pub struct Ctx {
    pub root: Root,
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub inv: RefCell<Rc<Inventory>>,
    pub store: RefCell<Store>,
    pub helper: Arc<Client>,
    pub control: RefCell<Arc<Control>>,
    pub smart: RefCell<HashMap<String, Result<Smart, String>>>,
    pub recorder: RefCell<Option<sensors::Recorder>>,
    /// Urządzenia PCI wyłączone w tej sesji. Jądro nie odróżnia ich od
    /// urządzeń, które nigdy nie miały sterownika.
    pub turned_off: RefCell<HashSet<String>>,
    pub width: Cell<Width>,
    listeners: RefCell<Vec<Listener>>,
    unlocking: Cell<bool>,
}

impl Ctx {
    pub fn set_inventory(&self, mut inv: Inventory) {
        let off = self.turned_off.borrow();
        for d in &mut inv.devices {
            if d.bus == "PCI" && d.drivers.is_empty() && off.contains(&d.address) {
                d.status = Status::Disabled;
            }
        }
        *self.inv.borrow_mut() = Rc::new(inv);
    }

    pub fn inv(&self) -> Rc<Inventory> {
        self.inv.borrow().clone()
    }

    pub fn interval(&self) -> u64 {
        self.control.borrow().interval_ms.load(Ordering::Relaxed)
    }

    pub fn on_change(&self, f: impl Fn(Change) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    pub fn emit(&self, c: Change) {
        let l = self.listeners.borrow().clone();
        for f in l {
            f(c);
        }
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// Przechodzi na stronę o podanym identyfikatorze.
    pub fn goto(&self, page: &str) {
        let _ = WidgetExt::activate_action(&self.window, "win.goto", Some(&page.to_variant()));
    }

    pub fn health(&self, disk: &str) -> smart::Health {
        match self.smart.borrow().get(disk) {
            Some(Ok(s)) => s.health,
            _ => smart::Health::Unknown,
        }
    }

    /// Wykonuje żądanie pomocnika poza wątkiem interfejsu.
    pub async fn request(&self, r: Request) -> Result<serde_json::Value, String> {
        let h = self.helper.clone();
        gio::spawn_blocking(move || h.request(&r))
            .await
            .unwrap_or_else(|_| Err("Błąd wewnętrzny pomocnika".into()))
    }

    /// Prosi o hasło administratora i dociąga dane, które go wymagają.
    pub async fn ensure_unlocked(self: &Rc<Self>) -> bool {
        if self.helper.unlocked() {
            return true;
        }
        if self.unlocking.replace(true) {
            return false;
        }
        let h = self.helper.clone();
        let r = gio::spawn_blocking(move || h.unlock())
            .await
            .unwrap_or_else(|_| Err("Błąd wewnętrzny pomocnika".into()));
        self.unlocking.set(false);
        match r {
            Ok(()) => {
                self.emit(Change::Access);
                let ctx = self.clone();
                glib::spawn_future_local(async move { ctx.load_privileged().await });
                true
            }
            Err(e) => {
                self.toast(&e);
                false
            }
        }
    }

    pub fn unlock(self: &Rc<Self>) {
        let ctx = self.clone();
        glib::spawn_future_local(async move {
            ctx.ensure_unlocked().await;
        });
    }

    pub async fn load_privileged(self: &Rc<Self>) {
        if self.inv().board.smbios.is_none() {
            if let Ok(v) = self.request(Request::Dmi).await {
                if let Ok(s) = serde_json::from_value(v) {
                    let mut inv = (*self.inv()).clone();
                    inv.board.smbios = Some(s);
                    self.set_inventory(inv);
                    self.emit(Change::Smbios);
                }
            }
        }
        let disks: Vec<String> = self.inv().disks.iter().map(|d| d.dev.clone()).collect();
        for disk in disks {
            let r = self.request(Request::Smart { disk: disk.clone() }).await;
            let r = r.and_then(|v| smart::parse(&v));
            self.smart.borrow_mut().insert(disk, r);
            self.emit(Change::Smart);
        }
    }
}

type Build = Box<dyn Fn(&Rc<Ctx>, &gtk::Box, &mut Live)>;

/// Strona, której treść można zbudować od nowa po zmianie danych.
pub struct Page {
    pub nav: adw::NavigationPage,
    pub bars: adw::ToolbarView,
    pub header: adw::HeaderBar,
    body: gtk::Box,
    live: RefCell<Live>,
    build: Build,
}

impl Page {
    pub fn new(
        ctx: &Rc<Ctx>,
        title: &str,
        rebuild_on: &'static [Change],
        build: impl Fn(&Rc<Ctx>, &gtk::Box, &mut Live) + 'static,
    ) -> Rc<Self> {
        let (sw, body) = widgets::page_body();
        let header = adw::HeaderBar::new();
        let bars = adw::ToolbarView::new();
        bars.add_top_bar(&header);
        bars.set_content(Some(&sw));
        let p = Rc::new(Self {
            nav: adw::NavigationPage::builder()
                .title(title)
                .child(&bars)
                .build(),
            bars,
            header,
            body,
            live: RefCell::default(),
            build: Box::new(build),
        });
        p.rebuild(ctx);
        let (weak, wctx) = (Rc::downgrade(&p), Rc::downgrade(ctx));
        ctx.on_change(move |c| {
            if let (Some(p), Some(ctx)) = (weak.upgrade(), wctx.upgrade()) {
                if rebuild_on.contains(&c) {
                    p.rebuild(&ctx);
                }
            }
        });
        p
    }

    pub fn rebuild(&self, ctx: &Rc<Ctx>) {
        widgets::clear(&self.body);
        let mut live = Live::default();
        (self.build)(ctx, &self.body, &mut live);
        live.run(ctx);
        *self.live.borrow_mut() = live;
    }

    pub fn update(&self, ctx: &Ctx) {
        self.live.borrow().run(ctx);
    }

    /// Pasek z prośbą o uprawnienia, widoczny tylko, gdy czegoś brakuje.
    pub fn add_unlock_banner(
        &self,
        ctx: &Rc<Ctx>,
        text: &str,
        needed: impl Fn(&Ctx) -> bool + 'static,
    ) {
        let b = adw::Banner::builder()
            .title(text)
            .button_label("Odblokuj")
            .build();
        self.bars.add_top_bar(&b);
        let c = Rc::downgrade(ctx);
        b.connect_button_clicked(move |_| {
            if let Some(c) = c.upgrade() {
                c.unlock();
            }
        });
        let c = Rc::downgrade(ctx);
        let refresh = move || {
            if let Some(c) = c.upgrade() {
                b.set_revealed(!c.helper.unlocked() && needed(&c));
            }
        };
        refresh();
        ctx.on_change(move |_| refresh());
    }
}
