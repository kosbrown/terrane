//! PointSet: scattered instances as parallel columns (plan 2.2).
//!
//! Owner: E0b.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// One point, the row view of a [`PointSet`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub pos: [f64; 2],
    pub z: f32,
    pub scale: f32,
    pub yaw: f32,
    pub class: u16,
    pub color: [u8; 4],
}

impl Point {
    /// A point at `pos` with z 0, scale 1, yaw 0, class 0, white.
    pub fn at(pos: [f64; 2]) -> Self {
        Self {
            pos,
            z: 0.0,
            scale: 1.0,
            yaw: 0.0,
            class: 0,
            color: [255; 4],
        }
    }
}

/// The value of an extra column where it is not known.
pub const NOT_KNOWN: f32 = -1.0;

/// Named extra number columns of a [`PointSet`], for example the people of a town. Most sets have
/// none. They are written to CSV and PLY files; the row view [`Point`] does not have them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointExtra {
    names: Vec<Cow<'static, str>>,
    /// One vector for each name.
    values: Vec<Vec<f32>>,
}

impl PointExtra {
    /// True without extra columns.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Number of extra columns.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// The column `name`.
    pub fn column(&self, name: &str) -> Option<&[f32]> {
        let i = self.names.iter().position(|n| n == name)?;
        self.values.get(i).map(Vec::as_slice)
    }

    /// Add the column `name`, or replace it. The set stays consistent only when `values` has one
    /// value for each point.
    pub fn set(&mut self, name: impl Into<Cow<'static, str>>, values: Vec<f32>) {
        let name = name.into();
        match self.names.iter().position(|n| *n == name) {
            Some(i) => self.values[i] = values,
            None => {
                self.names.push(name);
                self.values.push(values);
            }
        }
    }

    /// The names in column order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(AsRef::as_ref)
    }

    /// The values of point `i`, in column order.
    pub fn row(&self, i: usize) -> impl Iterator<Item = f32> {
        self.values
            .iter()
            .map(move |c| c.get(i).copied().unwrap_or(NOT_KNOWN))
    }

    /// Keep only the points of `rows`, in that order.
    pub fn select(&self, rows: &[usize]) -> Self {
        Self {
            names: self.names.clone(),
            values: self
                .values
                .iter()
                .map(|c| {
                    rows.iter()
                        .map(|&i| c.get(i).copied().unwrap_or(NOT_KNOWN))
                        .collect()
                })
                .collect(),
        }
    }

    fn fits(&self, points: usize) -> bool {
        self.names.len() == self.values.len() && self.values.iter().all(|c| c.len() == points)
    }
}

/// Points as columns of equal length.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointSet {
    pub pos: Vec<[f64; 2]>,
    pub z: Vec<f32>,
    pub scale: Vec<f32>,
    pub yaw: Vec<f32>,
    pub class: Vec<u16>,
    pub color: Vec<[u8; 4]>,
    /// Extra number columns; none in most sets.
    #[serde(default, skip_serializing_if = "PointExtra::is_empty")]
    pub extra: PointExtra,
}

impl PointSet {
    /// Number of points (length of `pos`).
    pub fn len(&self) -> usize {
        self.pos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }

    /// True if all columns have the same length.
    pub fn is_consistent(&self) -> bool {
        let n = self.pos.len();
        self.z.len() == n
            && self.scale.len() == n
            && self.yaw.len() == n
            && self.class.len() == n
            && self.color.len() == n
            && self.extra.fits(n)
    }

    /// Append a point. Its extra columns get [`NOT_KNOWN`].
    pub fn push(&mut self, p: Point) {
        self.pos.push(p.pos);
        self.z.push(p.z);
        self.scale.push(p.scale);
        self.yaw.push(p.yaw);
        self.class.push(p.class);
        self.color.push(p.color);
        for column in &mut self.extra.values {
            column.push(NOT_KNOWN);
        }
    }

    /// Point `i`, `None` outside or if the columns are inconsistent there.
    pub fn get(&self, i: usize) -> Option<Point> {
        Some(Point {
            pos: *self.pos.get(i)?,
            z: *self.z.get(i)?,
            scale: *self.scale.get(i)?,
            yaw: *self.yaw.get(i)?,
            class: *self.class.get(i)?,
            color: *self.color.get(i)?,
        })
    }
}

impl FromIterator<Point> for PointSet {
    fn from_iter<I: IntoIterator<Item = Point>>(it: I) -> Self {
        let mut s = PointSet::default();
        for p in it {
            s.push(p);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_get_consistent() {
        let mut s: PointSet = (0..3).map(|i| Point::at([i as f64, -(i as f64)])).collect();
        assert_eq!(s.len(), 3);
        assert!(!s.is_empty());
        assert!(s.is_consistent());
        assert_eq!(s.get(2).unwrap().pos, [2.0, -2.0]);
        assert!(s.get(3).is_none());
        s.z.pop();
        assert!(!s.is_consistent());
        assert!(s.get(2).is_none());
        assert!(PointSet::default().is_empty());
    }

    #[test]
    fn extra_columns_stay_in_step() {
        let mut s: PointSet = (0..3).map(|i| Point::at([i as f64, 0.0])).collect();
        let plain = serde_json::to_string(&s).unwrap();
        assert!(!plain.contains("extra"), "old files stay the same");
        s.extra.set("people", vec![10.0, 20.0, 30.0]);
        assert!(s.is_consistent());
        s.push(Point::at([3.0, 0.0]));
        assert!(s.is_consistent());
        assert_eq!(
            s.extra.column("people"),
            Some(&[10.0, 20.0, 30.0, -1.0][..])
        );
        assert_eq!(s.extra.column("founded"), None);
        assert_eq!(s.extra.names().collect::<Vec<_>>(), ["people"]);
        assert_eq!(s.extra.row(1).collect::<Vec<_>>(), [20.0]);
        assert_eq!(
            s.extra.select(&[2, 0]).column("people"),
            Some(&[30.0, 10.0][..])
        );
        let back: PointSet = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(serde_json::from_str::<PointSet>(&plain).unwrap().len(), 3);
        s.extra.set("people", vec![1.0]);
        assert!(!s.is_consistent());
    }
}
