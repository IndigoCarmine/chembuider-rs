//! Cutting a convex shape out of a polygon: what one bond leaves of another it passes over; and
//! what two polygons share.

use super::P;

pub(crate) fn area(p: &[P]) -> f64 {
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

/// `p` anticlockwise (on y-up axes).
fn ccw(p: &[P]) -> Vec<P> {
    let mut p = p.to_vec();
    if area(&p) < 0.0 {
        p.reverse();
    }
    p
}

/// The crossings of two outlines, both anticlockwise, in the order of the subject's `s`.
fn crossings(s: &[P], c: &[P]) -> Vec<Crossing> {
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
    crossings.sort_by(|a, b| a.i.cmp(&b.i).then(a.t.total_cmp(&b.t)));
    crossings
}

/// The crossings in the cutter's order, and the place of each in that.
fn along_cutter(crossings: &[Crossing]) -> (Vec<usize>, Vec<usize>) {
    let k = crossings.len();
    let mut along_c: Vec<usize> = (0..k).collect();
    along_c.sort_by(|&a, &b| crossings[a].j.cmp(&crossings[b].j).then(crossings[a].s.total_cmp(&crossings[b].s)));
    let mut place_c = vec![0; k];
    for (place, &x) in along_c.iter().enumerate() {
        place_c[x] = place;
    }
    (along_c, place_c)
}

/// Whether `p` is inside `points` (even-odd).
fn inside(points: &[P], p: P) -> bool {
    let mut odd = false;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) {
            odd = !odd;
        }
    }
    odd
}

/// What two simple polygons share; nothing where they touch so that it cannot be told.
pub(crate) fn intersect(a: &[P], b: &[P]) -> Vec<Vec<P>> {
    if a.len() < 3 || b.len() < 3 {
        return Vec::new();
    }
    let outlines = [ccw(a), ccw(b)];
    let crossings = crossings(&outlines[0], &outlines[1]);
    if crossings.is_empty() {
        return match () {
            () if inside(&outlines[1], a[0]) => vec![a.to_vec()],
            () if inside(&outlines[0], b[0]) => vec![b.to_vec()],
            () => Vec::new(),
        };
    }
    let k = crossings.len();
    let (along_b, place_b) = along_cutter(&crossings);
    let most = 2 * (a.len() + b.len() + 2 * k);
    let mut used = vec![false; k];
    let mut out = Vec::new();
    for start in 0..k {
        if crossings[start].leaves || used[start] {
            continue;
        }
        let mut poly: Vec<P> = Vec::new();
        let mut x = start;
        loop {
            used[x] = true;
            // Along `a` from where it enters `b` to where it leaves, then along `b` to where `a`
            // enters again.
            for (outline, on_a) in [(&outlines[0], true), (&outlines[1], false)] {
                let y = if on_a { (x + 1) % k } else { along_b[(place_b[x] + 1) % k] };
                let place = |c: &Crossing| if on_a { (c.i, c.t) } else { (c.j, c.s) };
                let (from, to) = (place(&crossings[x]), place(&crossings[y]));
                poly.push(crossings[x].p);
                if !(to.0 == from.0 && to.1 > from.1) {
                    let mut i = from.0;
                    loop {
                        i = (i + 1) % outline.len();
                        poly.push(outline[i]);
                        if i == to.0 {
                            break;
                        }
                    }
                }
                x = y;
            }
            if x == start {
                break;
            }
            if poly.len() > most || crossings[x].leaves {
                return Vec::new();
            }
        }
        out.push(poly);
    }
    out
}

/// The simple polygon `subject` without the convex polygon `cutter` (Weiler–Atherton). A cutter
/// wholly inside the subject leaves it whole, as that would be a hole.
pub(crate) fn subtract(subject: &[P], cutter: &[P]) -> Vec<Vec<P>> {
    if subject.len() < 3 || cutter.len() < 3 {
        return vec![subject.to_vec()];
    }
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
    let crossings = crossings(&s, &c);
    if crossings.is_empty() {
        let inside = (0..m).all(|j| {
            let (a, b, p) = (c[j], c[(j + 1) % m], s[0]);
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 1e-6
        });
        return if inside { Vec::new() } else { vec![subject.to_vec()] };
    }
    let k = crossings.len();
    let (along_c, place_c) = along_cutter(&crossings);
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

    #[test]
    fn what_two_shapes_share_and_what_is_left_are_the_whole() {
        let shapes: [&[P]; 5] = [
            &[[40.0, -20.0], [60.0, -20.0], [60.0, 30.0], [40.0, 30.0]],
            &[[90.0, 5.0], [130.0, 3.0], [110.0, 40.0]],
            &[[20.0, 2.0], [30.0, 3.0], [25.0, 8.0]],
            &[[-10.0, -10.0], [110.0, -11.0], [111.0, 20.0], [-10.0, 21.0]],
            &[[200.0, 0.0], [210.0, 0.0], [210.0, 10.0]],
        ];
        let sum = |p: Vec<Vec<P>>| p.iter().map(|p| area(p).abs()).sum::<f64>();
        for (b, shared) in
            shapes.into_iter().zip([Some(200.0), None, Some(area(shapes[2]).abs()), Some(1000.0), Some(0.0)])
        {
            let (both, left) = (sum(intersect(&BAR, b)), sum(subtract(&BAR, b)));
            assert!((both - sum(intersect(b, &BAR))).abs() < 1e-6, "either way round: {b:?}");
            if shared != Some(area(b).abs()) {
                assert!((both + left - 1000.0).abs() < 1e-6, "{both} and {left}: {b:?}");
            }
            assert!(shared.is_none_or(|s| (both - s).abs() < 1e-6), "{both}: {b:?}");
        }
    }
}
