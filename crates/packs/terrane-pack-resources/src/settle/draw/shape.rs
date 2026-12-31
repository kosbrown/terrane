//! Small flat shapes: convex polygons of a few corners, and what the plan of a place does with
//! them. All positions are in metres from the middle of the place.

use glam::DVec2;

/// Corners of a convex polygon, against the clock.
pub type Poly = Vec<DVec2>;

/// The left side of `d`.
pub fn left(d: DVec2) -> DVec2 {
    DVec2::new(-d.y, d.x)
}

/// A rectangle with the half sides `half`, the first one along `along`.
pub fn rect(at: DVec2, half: DVec2, along: DVec2) -> Poly {
    let (a, b) = (along * half.x, left(along) * half.y);
    vec![at - a - b, at + a - b, at + a + b, at - a + b]
}

pub fn area(p: &[DVec2]) -> f64 {
    let mut sum = 0.0;
    for (k, a) in p.iter().enumerate() {
        sum += a.perp_dot(p[(k + 1) % p.len()]);
    }
    0.5 * sum
}

/// The mean of the corners.
pub fn middle(p: &[DVec2]) -> DVec2 {
    p.iter().copied().sum::<DVec2>() / p.len().max(1) as f64
}

/// The part of `p` on the left side of the line through `at` with the direction `d`.
pub fn cut(p: &[DVec2], at: DVec2, d: DVec2) -> Poly {
    let side = |q: DVec2| d.perp_dot(q - at);
    let mut out = Vec::with_capacity(p.len() + 1);
    for (k, a) in p.iter().enumerate() {
        let b = p[(k + 1) % p.len()];
        let (sa, sb) = (side(*a), side(b));
        if sa >= 0.0 {
            out.push(*a);
        }
        if (sa > 0.0 && sb < 0.0) || (sa < 0.0 && sb > 0.0) {
            out.push(*a + (b - *a) * (sa / (sa - sb)));
        }
    }
    if out.len() < 3 { Vec::new() } else { out }
}

/// `p` with each side moved `by` metres to the inside.
pub fn inset(p: &[DVec2], by: f64) -> Poly {
    let mut out = p.to_vec();
    for (k, a) in p.iter().enumerate() {
        let d = (p[(k + 1) % p.len()] - *a).normalize_or_zero();
        if d != DVec2::ZERO {
            out = cut(&out, *a + left(d) * by, d);
        }
    }
    out
}

/// The direction and the length of the long side of the smallest rectangle around `p`, and the
/// length of its short side.
pub fn long_side(p: &[DVec2]) -> (DVec2, f64, f64) {
    let mut best = (DVec2::X, 0.0, 0.0);
    let mut least = f64::MAX;
    for (k, a) in p.iter().enumerate() {
        let d = (p[(k + 1) % p.len()] - *a).normalize_or_zero();
        if d == DVec2::ZERO {
            continue;
        }
        let span = |v: DVec2| {
            let (low, high) = p.iter().fold((f64::MAX, f64::MIN), |(l, h), q| {
                (l.min(q.dot(v)), h.max(q.dot(v)))
            });
            high - low
        };
        let (u, v) = (span(d), span(left(d)));
        if u * v < least {
            least = u * v;
            best = if u >= v { (d, u, v) } else { (left(d), v, u) };
        }
    }
    best
}

/// True when the convex polygons are nearer than `gap` along each of their sides.
pub fn touch(a: &[DVec2], b: &[DVec2], gap: f64) -> bool {
    let apart = |a: &[DVec2], b: &[DVec2]| {
        a.iter().enumerate().any(|(k, p)| {
            let d = (a[(k + 1) % a.len()] - *p).normalize_or_zero();
            d != DVec2::ZERO && b.iter().all(|q| d.perp_dot(*q - *p) < -gap)
        })
    };
    !apart(a, b) && !apart(b, a)
}

/// True when `q` is inside of the closed line, also when the line is not convex.
pub fn inside(line: &[DVec2], q: DVec2) -> bool {
    let mut on = false;
    for (k, a) in line.iter().enumerate() {
        let b = line[(k + 1) % line.len()];
        if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (b.x - a.x) * (q.y - a.y) / (b.y - a.y) {
            on = !on;
        }
    }
    on
}

/// The cell of the point `i`: all ground that is nearer to it than to the other points.
pub fn cell(points: &[DVec2], i: usize, spacing: f64) -> Poly {
    let at = points[i];
    let mut out = rect(at, DVec2::splat(1.6 * spacing), DVec2::X);
    for (k, q) in points.iter().enumerate() {
        let d = *q - at;
        if k != i && d.length_squared() < 16.0 * spacing * spacing && d != DVec2::ZERO {
            out = cut(&out, at + d * 0.5, left(d.normalize()));
        }
    }
    out
}

/// Fewer points on the closed line; no left-out point is more than `error` from it.
pub fn simpler(line: &[DVec2], error: f64) -> Vec<DVec2> {
    let n = line.len();
    if n < 5 {
        return line.to_vec();
    }
    let far = (0..n)
        .max_by(|a, b| {
            let d = |k: usize| line[k].distance_squared(line[0]);
            d(*a).total_cmp(&d(*b)).then(b.cmp(a))
        })
        .unwrap_or(n / 2);
    let mut keep = vec![false; n + 1];
    (keep[0], keep[far], keep[n]) = (true, true, true);
    let at = |k: usize| line[k % n];
    let mut open = vec![(0, far), (far, n)];
    while let Some((a, b)) = open.pop() {
        let worst = (a + 1..b)
            .map(|k| (super::paint::distance(at(k), at(a), at(b)), k))
            .max_by(|x, y| x.0.total_cmp(&y.0).then(y.1.cmp(&x.1)));
        if let Some((d, k)) = worst
            && d > error
        {
            keep[k] = true;
            open.extend([(a, k), (k, b)]);
        }
    }
    (0..n).filter(|k| keep[*k]).map(at).collect()
}
