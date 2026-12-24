//! Dwa responsywne układy, których GTK nie ma w standardzie.

use gtk::{glib, gsk, prelude::*, subclass::prelude::*};
use std::cell::Cell;

mod imp {
    use super::*;

    /// Kolumny o równej szerokości; liczba kolumn wynika z dostępnego miejsca.
    #[derive(Default)]
    pub struct Columns {
        pub min_width: Cell<i32>,
        pub max_cols: Cell<i32>,
        pub spacing: Cell<i32>,
        /// `true`: równe wiersze, `false`: dokładanie do najkrótszej kolumny.
        pub grid: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Columns {
        const NAME: &'static str = "SprzeciorColumns";
        type Type = super::Columns;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Columns {}

    pub fn children(w: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut v = Vec::new();
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            if x.should_layout() {
                v.push(x);
            }
        }
        v
    }

    impl Columns {
        /// Prostokąty dzieci i łączna wysokość.
        fn place(&self, kids: &[gtk::Widget], width: i32) -> (Vec<(i32, i32, i32, i32)>, i32) {
            let sp = self.spacing.get();
            let n = kids.len().max(1) as i32;
            let fit = ((width + sp) / (self.min_width.get() + sp))
                .clamp(1, self.max_cols.get())
                .min(n);
            // Lepiej 4 + 4 niż 6 + 2: szukamy podziału bez dziurawego wiersza.
            let cols = if self.grid.get() {
                (fit / 2 + 1..=fit)
                    .rev()
                    .find(|c| n % c == 0)
                    .unwrap_or(fit)
            } else {
                fit
            };
            let cw = (width - sp * (cols - 1)) / cols;
            let height = |k: &gtk::Widget| k.measure(gtk::Orientation::Vertical, cw).1;
            let mut out = Vec::with_capacity(kids.len());
            if self.grid.get() {
                let mut y = 0;
                for row in kids.chunks(cols as usize) {
                    let h = row.iter().map(height).max().unwrap_or(0);
                    out.extend((0..row.len() as i32).map(|c| (c * (cw + sp), y, cw, h)));
                    y += h + sp;
                }
                (out, (y - sp).max(0))
            } else {
                let mut ys = vec![0; cols as usize];
                for k in kids {
                    let c = (0..ys.len()).min_by_key(|c| ys[*c]).unwrap_or(0);
                    let h = height(k);
                    out.push((c as i32 * (cw + sp), ys[c], cw, h));
                    ys[c] += h + sp;
                }
                let h = ys.into_iter().max().unwrap_or(0) - sp;
                (out, h.max(0))
            }
        }
    }

    impl LayoutManagerImpl for Columns {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, w: &gtk::Widget, o: gtk::Orientation, size: i32) -> (i32, i32, i32, i32) {
            let kids = children(w);
            if o == gtk::Orientation::Horizontal {
                let min = kids
                    .iter()
                    .map(|k| k.measure(gtk::Orientation::Horizontal, -1).0)
                    .max()
                    .unwrap_or(0);
                let n = self.max_cols.get().min(kids.len().max(1) as i32);
                let nat = n * self.min_width.get() + (n - 1) * self.spacing.get();
                (min, nat.max(min), -1, -1)
            } else {
                let width = if size < 0 {
                    self.measure(w, gtk::Orientation::Horizontal, -1).1
                } else {
                    size
                };
                let h = self.place(&kids, width).1;
                (h, h, -1, -1)
            }
        }

        fn allocate(&self, w: &gtk::Widget, width: i32, _: i32, _: i32) {
            let kids = children(w);
            let (rects, _) = self.place(&kids, width);
            for (k, (x, y, cw, h)) in kids.iter().zip(rects) {
                let x = if w.direction() == gtk::TextDirection::Rtl {
                    width - x - cw
                } else {
                    x
                };
                let t =
                    gsk::Transform::new().translate(&gtk::graphene::Point::new(x as f32, y as f32));
                k.allocate(cw, h, -1, Some(t));
            }
        }
    }

    /// Zawijanie elementów o naturalnej szerokości, jak słów w akapicie.
    #[derive(Default)]
    pub struct Wrap {
        pub spacing: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "SprzeciorWrap";
        type Type = super::Wrap;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Wrap {}

    impl Wrap {
        fn place(&self, kids: &[gtk::Widget], width: i32) -> (Vec<(i32, i32, i32, i32)>, i32) {
            let sp = self.spacing.get();
            let (mut x, mut y, mut line) = (0, 0, 0);
            let mut out = Vec::with_capacity(kids.len());
            for k in kids {
                let w = k
                    .measure(gtk::Orientation::Horizontal, -1)
                    .1
                    .min(width.max(1));
                let h = k.measure(gtk::Orientation::Vertical, w).1;
                if x > 0 && x + w > width {
                    x = 0;
                    y += line + sp;
                    line = 0;
                }
                out.push((x, y, w, h));
                x += w + sp;
                line = line.max(h);
            }
            (out, y + line)
        }
    }

    impl LayoutManagerImpl for Wrap {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, w: &gtk::Widget, o: gtk::Orientation, size: i32) -> (i32, i32, i32, i32) {
            let kids = children(w);
            if o == gtk::Orientation::Horizontal {
                let sizes: Vec<_> = kids
                    .iter()
                    .map(|k| k.measure(gtk::Orientation::Horizontal, -1))
                    .collect();
                let min = sizes.iter().map(|s| s.0).max().unwrap_or(0);
                let nat = sizes.iter().map(|s| s.1 + self.spacing.get()).sum::<i32>();
                (min, nat.max(min), -1, -1)
            } else {
                let h = self
                    .place(&kids, if size < 0 { i32::MAX / 2 } else { size })
                    .1;
                (h, h, -1, -1)
            }
        }

        fn allocate(&self, w: &gtk::Widget, width: i32, _: i32, _: i32) {
            let kids = children(w);
            let (rects, _) = self.place(&kids, width);
            for (k, (x, y, kw, h)) in kids.iter().zip(rects) {
                let t =
                    gsk::Transform::new().translate(&gtk::graphene::Point::new(x as f32, y as f32));
                k.allocate(kw, h, -1, Some(t));
            }
        }
    }
}

glib::wrapper! {
    pub struct Columns(ObjectSubclass<imp::Columns>) @extends gtk::LayoutManager;
}

glib::wrapper! {
    pub struct Wrap(ObjectSubclass<imp::Wrap>) @extends gtk::LayoutManager;
}

fn columns_box(min_width: i32, max_cols: i32, spacing: i32, grid: bool) -> gtk::Box {
    let l: Columns = glib::Object::new();
    let i = l.imp();
    i.min_width.set(min_width);
    i.max_cols.set(max_cols);
    i.spacing.set(spacing);
    i.grid.set(grid);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_layout_manager(Some(l));
    b
}

/// Siatka kafli o równych wierszach.
pub fn grid(min_width: i32, max_cols: i32, spacing: i32) -> gtk::Box {
    columns_box(min_width, max_cols, spacing, true)
}

/// Dwie kolumny kart o różnej wysokości.
pub fn masonry() -> gtk::Box {
    columns_box(330, 2, 24, false)
}

pub fn wrap(spacing: i32) -> gtk::Box {
    let l: Wrap = glib::Object::new();
    l.imp().spacing.set(spacing);
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_layout_manager(Some(l));
    b
}
