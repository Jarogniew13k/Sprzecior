//! Historia i statystyki wszystkich odczytów.

use crate::{
    fmt::Kind,
    sys::sampler::{Reading, Sample},
};
use std::collections::{HashMap, VecDeque};

pub const HISTORY: usize = 600;

#[derive(Clone, Debug)]
pub struct Track {
    pub kind: Kind,
    pub label: String,
    pub group: String,
    pub limit: Option<f64>,
    pub last: f64,
    pub min: f64,
    pub max: f64,
    sum: f64,
    n: u64,
    pub hist: VecDeque<f32>,
}

impl Track {
    fn new(r: &Reading, group: &str) -> Self {
        Self {
            kind: r.kind,
            label: r.label.clone(),
            group: group.to_string(),
            limit: r.limit,
            last: r.value,
            min: r.value,
            max: r.value,
            sum: 0.0,
            n: 0,
            hist: VecDeque::with_capacity(64),
        }
    }

    fn push(&mut self, v: f64) {
        self.last = v;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.sum += v;
        self.n += 1;
        if self.hist.len() == HISTORY {
            self.hist.pop_front();
        }
        self.hist.push_back(v as f32);
    }

    pub fn avg(&self) -> f64 {
        if self.n == 0 {
            self.last
        } else {
            self.sum / self.n as f64
        }
    }

    pub fn over_limit(&self) -> bool {
        self.limit.is_some_and(|l| self.last >= l)
    }
}

#[derive(Default)]
pub struct Store {
    pub tracks: HashMap<String, Track>,
    pub sample: Sample,
}

impl Store {
    pub fn push(&mut self, s: Sample) {
        for g in &s.groups {
            for r in &g.readings {
                self.tracks
                    .entry(r.id.clone())
                    .or_insert_with(|| Track::new(r, &g.name))
                    .push(r.value);
            }
        }
        // Sumy liczone z wielu urządzeń nie należą do żadnej grupy.
        for (id, label) in [("disk.total", "Dyski"), ("net.total", "Sieć")] {
            if let Some(v) = s.get(id) {
                let r = Reading {
                    id: id.into(),
                    label: label.into(),
                    kind: Kind::Rate,
                    value: v,
                    limit: None,
                };
                self.tracks
                    .entry(id.into())
                    .or_insert_with(|| Track::new(&r, ""))
                    .push(v);
            }
        }
        self.sample = s;
    }

    pub fn reset(&mut self) {
        for t in self.tracks.values_mut() {
            (t.min, t.max, t.sum, t.n) = (t.last, t.last, t.last, 1);
        }
    }

    pub fn get(&self, id: &str) -> Option<f64> {
        self.sample.get(id)
    }

    pub fn text(&self, id: &str) -> Option<String> {
        let v = self.get(id)?;
        Some(crate::fmt::value(self.tracks.get(id)?.kind, v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::sampler::Group;

    fn sample(v: f64) -> Sample {
        Sample {
            groups: vec![Group {
                id: "g".into(),
                name: "G".into(),
                icon: "",
                readings: vec![Reading {
                    id: "x".into(),
                    label: "X".into(),
                    kind: Kind::Temp,
                    value: v,
                    limit: Some(90.0),
                }],
            }],
            values: [("x".to_string(), v)].into(),
        }
    }

    #[test]
    fn statistics() {
        let mut s = Store::default();
        for v in [50.0, 40.0, 90.0] {
            s.push(sample(v));
        }
        let t = &s.tracks["x"];
        assert_eq!((t.min, t.max, t.avg(), t.last), (40.0, 90.0, 60.0, 90.0));
        assert!(t.over_limit());
        assert_eq!(s.text("x").as_deref(), Some("90 °C"));
        s.reset();
        let t = &s.tracks["x"];
        assert_eq!((t.min, t.max, t.avg()), (90.0, 90.0, 90.0));
        for _ in 0..HISTORY + 5 {
            s.push(sample(1.0));
        }
        assert_eq!(s.tracks["x"].hist.len(), HISTORY);
    }
}
