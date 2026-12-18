//! PointSet: scattered instances as parallel columns (plan 2.2).
//!
//! Owner: E0b.

use serde::{Deserialize, Serialize};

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

/// Points as columns of equal length.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointSet {
    pub pos: Vec<[f64; 2]>,
    pub z: Vec<f32>,
    pub scale: Vec<f32>,
    pub yaw: Vec<f32>,
    pub class: Vec<u16>,
    pub color: Vec<[u8; 4]>,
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
    }

    /// Append a point.
    pub fn push(&mut self, p: Point) {
        self.pos.push(p.pos);
        self.z.push(p.z);
        self.scale.push(p.scale);
        self.yaw.push(p.yaw);
        self.class.push(p.class);
        self.color.push(p.color);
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
}
