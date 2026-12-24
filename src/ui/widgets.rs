//! Klocki wspólne dla wszystkich stron.

use super::{layout, Ctx};
use crate::fmt::{self, Kind};
use gtk::{cairo, glib, pango, prelude::*};
use std::{collections::VecDeque, rc::Rc};

type Update = Box<dyn Fn(&Ctx)>;

/// Zbiór funkcji odświeżających widżety po każdym nowym odczycie.
#[derive(Default)]
pub struct Live(Vec<Update>);

impl Live {
    pub fn on(&mut self, f: impl Fn(&Ctx) + 'static) {
        self.0.push(Box::new(f));
    }
    pub fn run(&self, ctx: &Ctx) {
        for f in &self.0 {
            f(ctx);
        }
    }
    /// Etykieta zawsze pokazująca bieżącą wartość czujnika.
    pub fn bind(&mut self, l: &gtk::Label, id: impl Into<String>) {
        let (l, id) = (l.clone(), id.into());
        self.on(move |c| {
            let t = c.store.borrow().text(&id).unwrap_or_else(|| "—".into());
            if l.label() != t {
                l.set_label(&t);
            }
        });
    }
}

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(classes.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .build()
}

/// Identyfikatory i ścieżki łamiemy bez dopisywania łącznika.
pub fn no_hyphens() -> pango::AttrList {
    let a = pango::AttrList::new();
    a.insert(pango::AttrInt::new_insert_hyphens(false));
    a
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// Przewijana, wyśrodkowana treść strony.
pub fn page_body() -> (gtk::ScrolledWindow, gtk::Box) {
    let body = vbox(24);
    body.set_margin_top(12);
    body.set_margin_bottom(32);
    body.set_margin_start(18);
    body.set_margin_end(18);
    let clamp = adw::Clamp::builder()
        .maximum_size(1100)
        .tightening_threshold(900)
        .child(&body)
        .build();
    let sw = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    (sw, body)
}

/// Duży tytuł z opisem: nazwa układu, dysku albo komputera.
pub fn hero(title: &str, subtitle: &str) -> gtk::Box {
    let b = vbox(4);
    let t = label(title, &["page-title"]);
    t.set_wrap(true);
    t.set_selectable(true);
    // Bez tego GTK zaznacza cały tytuł po wejściu na stronę.
    t.set_focusable(false);
    b.append(&t);
    if !subtitle.is_empty() {
        let s = label(subtitle, &["dim-label"]);
        s.set_wrap(true);
        b.append(&s);
    }
    b
}

pub fn heading(text: &str) -> gtk::Label {
    label(text, &["heading"])
}

/// Sekcja: nagłówek i zawartość pod nim.
pub fn section(title: &str, child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = vbox(10);
    b.append(&heading(title));
    b.append(child);
    b
}

/// Zwarta karta „etykieta – wartość”, odpowiednik ramek z CPU-Z.
pub struct Spec {
    pub root: gtk::Box,
    list: gtk::ListBox,
    rows: std::cell::Cell<u32>,
}

impl Spec {
    pub fn new(title: &str) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list", "spec"])
            .build();
        Self {
            root: section(title, &list),
            list,
            rows: 0.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.get() == 0
    }

    pub fn widget(&self, key: &str, value: &impl IsA<gtk::Widget>) {
        let b = hbox(16);
        b.add_css_class("spec-row");
        let k = label(key, &["dim-label"]);
        k.set_valign(gtk::Align::Baseline);
        b.append(&k);
        value.set_hexpand(true);
        value.set_valign(gtk::Align::Baseline);
        b.append(value);
        let row = gtk::ListBoxRow::builder()
            .activatable(false)
            .focusable(false)
            .child(&b)
            .build();
        self.list.append(&row);
        self.rows.set(self.rows.get() + 1);
    }

    pub fn row(&self, key: &str, value: impl AsRef<str>) -> gtk::Label {
        let v = gtk::Label::builder()
            .label(value.as_ref())
            .xalign(1.0)
            .justify(gtk::Justification::Right)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .focusable(false)
            .css_classes(["num"])
            .attributes(&no_hyphens())
            .build();
        self.widget(key, &v);
        v
    }

    /// Dodaje wiersz tylko wtedy, gdy wartość jest znana.
    pub fn opt(&self, key: &str, value: Option<impl AsRef<str>>) {
        if let Some(v) = value {
            self.row(key, v);
        }
    }

    pub fn live(&self, live: &mut Live, key: &str, id: impl Into<String>) {
        live.bind(&self.row(key, "—"), id);
    }
}

/// Zakres osi pionowej wykresu.
#[derive(Clone, Copy)]
pub enum Scale {
    /// Od zera do stałej wartości.
    Fixed(f64),
    /// Od zera do największej widocznej wartości, nie mniej niż podana.
    Auto(f64),
    /// Dopasowana do danych z obu stron, o rozpiętości co najmniej podanej.
    Span(f64),
}

impl Scale {
    pub fn for_kind(k: Kind) -> Self {
        match k {
            Kind::Percent | Kind::Humidity => Self::Fixed(100.0),
            Kind::Temp => Self::Span(20.0),
            Kind::Fan => Self::Auto(1000.0),
            Kind::Volt => Self::Span(0.2),
            Kind::Power => Self::Auto(10.0),
            Kind::Current => Self::Auto(1.0),
            Kind::Freq => Self::Auto(1000.0),
            Kind::Rate => Self::Auto(1e6),
            Kind::Bytes => Self::Auto(1e9),
        }
    }

    fn range(self, pts: impl Iterator<Item = f32> + Clone) -> (f64, f64) {
        let max = pts.clone().fold(f32::MIN, f32::max) as f64;
        match self {
            Self::Fixed(m) => (0.0, m),
            Self::Auto(m) => (0.0, (max * 1.15).max(m)),
            Self::Span(s) => {
                let min = pts.fold(f32::MAX, f32::min) as f64;
                let (mid, half) = ((min + max) / 2.0, ((max - min) * 0.65).max(s / 2.0));
                (mid - half, mid + half)
            }
        }
    }
}

fn plot(
    cr: &cairo::Context,
    hist: &VecDeque<f32>,
    points: usize,
    scale: Scale,
    (x0, y0, w, h): (f64, f64, f64, f64),
    color: gtk::gdk::RGBA,
    line: f64,
) -> Option<(f64, f64)> {
    let skip = hist.len().saturating_sub(points);
    let pts = hist.iter().skip(skip).copied();
    if pts.len() < 2 {
        return None;
    }
    let (lo, hi) = scale.range(pts.clone());
    let step = w / (points - 1) as f64;
    let start = x0 + w - step * (pts.len() - 1) as f64;
    let pad = line;
    let y = |v: f32| {
        let f = ((v as f64 - lo) / (hi - lo)).clamp(0.0, 1.0);
        y0 + pad + (h - 2.0 * pad) * (1.0 - f)
    };
    let path = |cr: &cairo::Context| {
        for (i, v) in pts.clone().enumerate() {
            let x = start + step * i as f64;
            if i == 0 {
                cr.move_to(x, y(v));
            } else {
                cr.line_to(x, y(v));
            }
        }
    };
    let (r, g, b) = (
        color.red() as f64,
        color.green() as f64,
        color.blue() as f64,
    );
    path(cr);
    cr.line_to(x0 + w, y0 + h);
    cr.line_to(start, y0 + h);
    cr.close_path();
    let grad = cairo::LinearGradient::new(0.0, y0, 0.0, y0 + h);
    grad.add_color_stop_rgba(0.0, r, g, b, 0.34);
    grad.add_color_stop_rgba(1.0, r, g, b, 0.04);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();
    path(cr);
    cr.set_source_rgba(r, g, b, 1.0);
    cr.set_line_width(line);
    cr.set_line_join(cairo::LineJoin::Round);
    let _ = cr.stroke();
    Some((lo, hi))
}

/// Wykres przebiegu czujnika bez osi.
pub fn graph(
    ctx: &Rc<Ctx>,
    live: &mut Live,
    id: &str,
    class: &str,
    scale: Scale,
    points: usize,
) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder()
        .css_classes(["graph", class])
        .overflow(gtk::Overflow::Hidden)
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    let (weak, key) = (Rc::downgrade(ctx), id.to_string());
    a.set_draw_func(move |a, cr, w, h| {
        let Some(ctx) = weak.upgrade() else { return };
        let s = ctx.store.borrow();
        if let Some(t) = s.tracks.get(&key) {
            let line = if h < 34 { 1.4 } else { 2.0 };
            let area = (0.0, 0.0, w as f64, h as f64);
            plot(cr, &t.hist, points, scale, area, a.color(), line);
        }
    });
    let b = a.clone();
    live.on(move |_| b.queue_draw());
    a
}

/// Kafel: nazwa, duża wartość, podpis i wykres.
pub struct Tile<'a> {
    pub title: &'a str,
    pub id: &'a str,
    pub class: &'a str,
    pub scale: Scale,
    /// Podpis pod wartością, liczony przy każdym odczycie.
    pub sub: Option<Update2>,
}

pub type Update2 = Box<dyn Fn(&Ctx) -> String>;

pub fn tile(ctx: &Rc<Ctx>, live: &mut Live, t: Tile) -> gtk::Box {
    let b = vbox(0);
    b.add_css_class("card");
    b.add_css_class("tile");
    let text = vbox(2);
    text.add_css_class("tile-text");
    text.append(&label(t.title, &["dim-label", "caption-heading"]));
    let v = label("—", &["tile-value", "num"]);
    v.set_ellipsize(pango::EllipsizeMode::End);
    live.bind(&v, t.id);
    text.append(&v);
    let sub = label("", &["dim-label", "caption", "num"]);
    sub.set_ellipsize(pango::EllipsizeMode::End);
    if let Some(f) = t.sub {
        let s = sub.clone();
        live.on(move |c| s.set_label(&f(c)));
    }
    text.append(&sub);
    b.append(&text);
    let g = graph(ctx, live, t.id, t.class, t.scale, 60);
    g.set_content_height(52);
    g.set_vexpand(true);
    g.set_valign(gtk::Align::End);
    let (id, g2) = (t.id.to_string(), g.clone());
    // Po przekroczeniu progu wykres robi się czerwony.
    live.on(move |c| {
        let hot = c
            .store
            .borrow()
            .tracks
            .get(&id)
            .is_some_and(|t| t.over_limit());
        if hot {
            g2.add_css_class("c-hot");
        } else {
            g2.remove_css_class("c-hot");
        }
    });
    b.append(&g);
    b
}

/// Zakres minimum–maksimum do podpisu kafla.
pub fn min_max(id: &str) -> Option<Update2> {
    let id = id.to_string();
    Some(Box::new(move |c| {
        let s = c.store.borrow();
        s.tracks
            .get(&id)
            .map(|t| {
                format!(
                    "min. {}, maks. {}",
                    fmt::value(t.kind, t.min),
                    fmt::value(t.kind, t.max)
                )
            })
            .unwrap_or_default()
    }))
}

/// Tabela z kolumnami wyrównanymi między wierszami i między tabelami.
pub struct Table {
    pub list: gtk::ListBox,
    groups: Vec<gtk::SizeGroup>,
}

impl Table {
    pub fn new(groups: &[gtk::SizeGroup]) -> Self {
        Self {
            list: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list", "table"])
                .build(),
            groups: groups.to_vec(),
        }
    }

    pub fn groups(n: usize) -> Vec<gtk::SizeGroup> {
        (0..n)
            .map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal))
            .collect()
    }

    fn add(&self, name: &gtk::Widget, cells: &[gtk::Widget], class: &str) -> gtk::ListBoxRow {
        let b = hbox(14);
        b.add_css_class(class);
        name.set_hexpand(true);
        b.append(name);
        for (c, g) in cells.iter().zip(&self.groups) {
            g.add_widget(c);
            b.append(c);
        }
        let r = gtk::ListBoxRow::builder()
            .activatable(false)
            .child(&b)
            .build();
        self.list.append(&r);
        r
    }

    pub fn head(&self, name: &str, cells: &[&str]) {
        let c = ["dim-label", "caption-heading"];
        let cells: Vec<gtk::Widget> = cells
            .iter()
            .map(|t| {
                let l = label(t, &c);
                l.set_xalign(1.0);
                l.upcast()
            })
            .collect();
        self.add(&label(name, &c).upcast(), &cells, "head")
            .set_focusable(false);
    }

    pub fn row(&self, name: &impl IsA<gtk::Widget>, cells: &[gtk::Widget]) -> gtk::ListBoxRow {
        self.add(name.upcast_ref(), cells, "cells")
    }
}

/// Komórka liczbowa wyrównana do prawej.
pub fn cell(text: &str, chars: i32, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.add_css_class("num");
    l.set_xalign(1.0);
    l.set_width_chars(chars);
    l
}

pub fn chips(items: impl IntoIterator<Item = (String, bool)>) -> gtk::Box {
    let b = layout::wrap(6);
    for (t, accent) in items {
        let l = label(&t, &["chip"]);
        if accent {
            l.add_css_class("accent");
        }
        b.append(&l);
    }
    b
}

/// Okno z dużym wykresem wybranego czujnika.
pub fn sensor_dialog(ctx: &Rc<Ctx>, id: &str, class: &'static str) {
    let Some((label_text, group, kind)) = ctx
        .store
        .borrow()
        .tracks
        .get(id)
        .map(|t| (t.label.clone(), t.group.clone(), t.kind))
    else {
        return;
    };
    let area = gtk::DrawingArea::builder()
        .css_classes([class])
        .content_height(280)
        .vexpand(true)
        .build();
    let (weak, key) = (Rc::downgrade(ctx), id.to_string());
    area.set_draw_func(move |a, cr, w, h| {
        let Some(ctx) = weak.upgrade() else { return };
        let s = ctx.store.borrow();
        let Some(t) = s.tracks.get(&key) else { return };
        let (w, h) = (w as f64, h as f64);
        let (left, right, top, bottom) = (8.0, 78.0, 10.0, 24.0);
        let (pw, ph) = (w - left - right, h - top - bottom);
        let points = t.hist.len().clamp(60, super::store::HISTORY);
        let fg = a.parent().map(|p| p.color()).unwrap_or_else(|| a.color());
        let grid = |cr: &cairo::Context, al: f64| {
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, al)
        };
        grid(cr, 0.12);
        cr.set_line_width(1.0);
        for i in 0..=4 {
            let y = (top + ph * i as f64 / 4.0).round() + 0.5;
            cr.move_to(left, y);
            cr.line_to(left + pw, y);
        }
        let _ = cr.stroke();
        let rect = (left, top, pw, ph);
        let Some((lo, hi)) = plot(
            cr,
            &t.hist,
            points,
            Scale::for_kind(kind),
            rect,
            a.color(),
            2.0,
        ) else {
            return;
        };
        let text = |s: &str, x: f64, y: f64, right: bool| {
            let l = a.create_pango_layout(Some(s));
            let attrs = pango::AttrList::new();
            attrs.insert(pango::AttrFloat::new_scale(0.85));
            l.set_attributes(Some(&attrs));
            let (tw, th) = l.pixel_size();
            cr.move_to(if right { x - tw as f64 } else { x }, y - th as f64 / 2.0);
            pangocairo_show(cr, &l);
        };
        grid(cr, 0.65);
        for i in 0..=4 {
            let v = hi - (hi - lo) * i as f64 / 4.0;
            text(
                &fmt::value(kind, v),
                left + pw + 8.0,
                top + ph * i as f64 / 4.0,
                false,
            );
        }
        let secs = points as u64 * ctx.interval() / 1000;
        let ago = if secs >= 120 {
            format!("{} min temu", secs / 60)
        } else {
            format!("{secs} s temu")
        };
        text(&ago, left, h - 9.0, false);
        text("teraz", left + pw, h - 9.0, true);
    });
    let stats = layout::grid(110, 4, 12);
    let mut values = Vec::new();
    for t in ["Teraz", "Minimum", "Maksimum", "Średnia"] {
        let b = vbox(2);
        b.append(&label(t, &["dim-label", "caption-heading"]));
        let v = label("—", &["title-3", "num"]);
        b.append(&v);
        stats.append(&b);
        values.push(v);
    }
    let refresh = {
        let (area, id, weak) = (area.clone(), id.to_string(), Rc::downgrade(ctx));
        move || {
            let Some(ctx) = weak.upgrade() else { return };
            if let Some(t) = ctx.store.borrow().tracks.get(&id) {
                for (l, v) in values.iter().zip([t.last, t.min, t.max, t.avg()]) {
                    l.set_label(&fmt::value(t.kind, v));
                }
            }
            area.queue_draw();
        }
    };
    refresh();
    let timer = glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        refresh();
        glib::ControlFlow::Continue
    });

    let body = vbox(18);
    body.set_margin_top(6);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.append(&area);
    body.append(&stats);
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    hb.set_title_widget(Some(&adw::WindowTitle::new(&label_text, &group)));
    tv.add_top_bar(&hb);
    tv.set_content(Some(&body));
    let d = adw::Dialog::builder()
        .title(&label_text)
        .content_width(720)
        .content_height(460)
        .child(&tv)
        .build();
    let timer = std::cell::Cell::new(Some(timer));
    d.connect_closed(move |_| {
        if let Some(t) = timer.take() {
            t.remove();
        }
    });
    use adw::prelude::AdwDialogExt;
    d.present(Some(&ctx.window));
}

fn pangocairo_show(cr: &cairo::Context, l: &pango::Layout) {
    pangocairo::functions::show_layout(cr, l);
}

/// Klasa koloru dla rodzaju wielkości.
pub fn kind_class(k: Kind) -> &'static str {
    match k {
        Kind::Temp => "c-temp",
        Kind::Bytes => "c-mem",
        Kind::Rate => "c-io",
        Kind::Power | Kind::Current | Kind::Volt => "c-pow",
        _ => "c-load",
    }
}
