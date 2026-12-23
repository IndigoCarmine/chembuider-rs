//! Cutting a convex shape out of a polygon: what one bond leaves of another it passes over.

use super::P;

pub(super) fn area(p: &[P]) -> f64 {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0
}

/// One crossing of the two outlines: on edge `i` of the subject at `t`, on edge `j` of the
/// cutter at `s`.
struct Crossing {
    i: usize,
    t: f64,
    j: usize,
    s: f64,
    p: P,
    /// The subject leaves the cutter here (else it enters it).
    leaves: bool,
}

/// The simple polygon `subject` without the convex polygon `cutter` (Weiler–Atherton). A cutter
/// wholly inside the subject leaves it whole, as that would be a hole.
pub(super) fn subtract(subject: &[P], cutter: &[P]) -> Vec<Vec<P>> {
    if subject.len() < 3 || cutter.len() < 3 {
        return vec![subject.to_vec()];
    }
    let ccw = |p: &[P]| {
        let mut p = p.to_vec();
        if area(&p) < 0.0 {
            p.reverse();
        }
        p
    };
    let bounds = |p: &[P]| {
        p.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, q| {
            [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]
        })
    };
    let (sb, cb) = (bounds(subject), bounds(cutter));
    if sb[0] > cb[2] || cb[0] > sb[2] || sb[1] > cb[3] || cb[1] > sb[3] {
        return vec![subject.to_vec()];
    }
    let (s, c) = (ccw(subject), ccw(cutter));
    let (n, m) = (s.len(), c.len());
    let mut crossings = Vec::new();
    for i in 0..n {
        let (a, b) = (s[i], s[(i + 1) % n]);
        let d = [b[0] - a[0], b[1] - a[1]];
        for j in 0..m {
            let (q, e) = (c[j], c[(j + 1) % m]);
            let f = [e[0] - q[0], e[1] - q[1]];
            let det = d[0] * f[1] - d[1] * f[0];
            if det.abs() < 1e-9 {
                continue;
            }
            let g = [q[0] - a[0], q[1] - a[1]];
            let (t, u) = ((g[0] * f[1] - g[1] * f[0]) / det, (g[0] * d[1] - g[1] * d[0]) / det);
            if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
                crossings.push(Crossing { i, t, j, s: u, p: [a[0] + d[0] * t, a[1] + d[1] * t], leaves: det > 0.0 });
            }
        }
    }
    if crossings.is_empty() {
        let inside = (0..m).all(|j| {
            let (a, b, p) = (c[j], c[(j + 1) % m], s[0]);
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 1e-6
        });
        return if inside { Vec::new() } else { vec![subject.to_vec()] };
    }
    // The crossings in the order of each outline; `along_c[k]` indexes the first list.
    crossings.sort_by(|a, b| a.i.cmp(&b.i).then(a.t.total_cmp(&b.t)));
    let k = crossings.len();
    let mut along_c: Vec<usize> = (0..k).collect();
    along_c.sort_by(|&a, &b| crossings[a].j.cmp(&crossings[b].j).then(crossings[a].s.total_cmp(&crossings[b].s)));
    let mut place_c = vec![0; k];
    for (place, &x) in along_c.iter().enumerate() {
        place_c[x] = place;
    }
    let mut used = vec![false; k];
    let mut out = Vec::new();
    for start in 0..k {
        if !crossings[start].leaves || used[start] {
            continue;
        }
        let mut poly: Vec<P> = Vec::new();
        let mut x = start;
        loop {
            used[x] = true;
            poly.push(crossings[x].p);
            // Along the subject to where it enters the cutter …
            let y = (x + 1) % k;
            let (from, to) = (&crossings[x], &crossings[y]);
            if !(to.i == from.i && to.t > from.t) {
                let mut i = from.i;
                loop {
                    i = (i + 1) % n;
                    poly.push(s[i]);
                    if i == to.i {
                        break;
                    }
                }
            }
            poly.push(to.p);
            // … then back along the cutter to the crossing before.
            let w = along_c[(place_c[y] + k - 1) % k];
            let back = &crossings[w];
            if !(back.j == to.j && back.s < to.s) {
                let mut j = to.j;
                loop {
                    poly.push(c[j]);
                    j = (j + m - 1) % m;
                    if j == back.j {
                        break;
                    }
                }
            }
            x = w;
            if x == start {
                break;
            }
            // Outlines that touch rather than cross can lead round for ever.
            if poly.len() > 200 {
                return vec![subject.to_vec()];
            }
        }
        let far = |a: P, b: P| (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-3;
        let mut clean: Vec<P> = Vec::with_capacity(poly.len());
        for p in poly {
            if clean.last().is_none_or(|&q| far(p, q)) {
                clean.push(p);
            }
        }
        if clean.len() > 1 && !far(clean[0], clean[clean.len() - 1]) {
            clean.pop();
        }
        if clean.len() > 2 && area(&clean).abs() > 0.5 {
            out.push(clean);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: [P; 4] = [[0.0, 0.0], [100.0, 0.0], [100.0, 10.0], [0.0, 10.0]];

    #[test]
    fn a_bar_across_leaves_two_ends() {
        let across = [[40.0, -20.0], [60.0, -20.0], [60.0, 30.0], [40.0, 30.0]];
        let left = subtract(&BAR, &across);
        assert_eq!(left.len(), 2);
        assert!((left.iter().map(|p| area(p).abs()).sum::<f64>() - 800.0).abs() < 1e-6);
    }

    #[test]
    fn a_cutter_at_the_end_shortens_it_and_one_over_all_leaves_nothing() {
        let end = [[90.0, -20.0], [200.0, -20.0], [200.0, 30.0], [90.0, 30.0]];
        let left = subtract(&BAR, &end);
        assert_eq!(left.len(), 1);
        assert!((area(&left[0]).abs() - 900.0).abs() < 1e-6);
        let all = [[-10.0, -20.0], [200.0, -20.0], [200.0, 30.0], [-10.0, 30.0]];
        assert!(subtract(&BAR, &all).is_empty());
        let beside = [[0.0, 20.0], [100.0, 20.0], [100.0, 30.0], [0.0, 30.0]];
        assert_eq!(subtract(&BAR, &beside), vec![BAR.to_vec()]);
    }
}
