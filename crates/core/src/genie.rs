//! Pure strip geometry for the window-to-icon genie movement.
use crate::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub from: Rect,
    pub middle: Rect,
    pub to: Rect,
}

/// Split a window picture into horizontal strips. `count` is clamped to a useful range.
pub fn strips(from: Rect, to: Rect, count: usize) -> Vec<Strip> {
    let count = count.clamp(8, 160);
    (0..count)
        .map(|i| {
            let y0 = from.h * i as f32 / count as f32;
            let y1 = from.h * (i + 1) as f32 / count as f32;
            let d0 = to.h * i as f32 / count as f32;
            let d1 = to.h * (i + 1) as f32 / count as f32;
            let u = (i as f32 + 0.5) / count as f32;
            let a = rect(from.x, from.y + y0, from.w, y1 - y0);
            let z = rect(to.x, to.y + d0, to.w, (d1 - d0).max(0.5));
            let bend = (u - 0.5) * from.w.min(240.0) * 0.36;
            Strip { from: a, middle: rect((a.x + z.x) * 0.5 + bend, (a.y + z.y) * 0.5, (a.w + z.w) * 0.5, (a.h + z.h) * 0.5), to: z }
        })
        .collect()
}

/// Where a strip sits at a point in its journey. The sideways bow makes the group curl.
pub fn at(strip: Strip, progress: f32) -> Rect {
    let t = progress.clamp(0.0, 1.0);
    if t == 0.0 {
        return strip.from;
    }
    if t == 1.0 {
        return strip.to;
    }
    let e = t * t * (3.0 - 2.0 * t);
    let (a, b, t) = if e < 0.5 { (strip.from, strip.middle, e * 2.0) } else { (strip.middle, strip.to, (e - 0.5) * 2.0) };
    rect(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, (a.w + (b.w - a.w) * t).max(0.1), (a.h + (b.h - a.h) * t).max(0.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cover_both_end_rectangles() {
        let a = rect(10.0, 20.0, 500.0, 300.0);
        let b = rect(900.0, 700.0, 40.0, 40.0);
        let s = strips(a, b, 60);
        assert_eq!(s.len(), 60);
        assert_eq!(at(s[0], 0.0), s[0].from);
        assert_eq!(at(s[59], 1.0), s[59].to);
        assert_eq!(s.first().unwrap().from.y, a.y);
        assert!((s.last().unwrap().from.bottom() - a.bottom()).abs() < 0.001);
        assert_eq!(s.first().unwrap().to.y, b.y);
        assert!((s.last().unwrap().to.bottom() - b.bottom()).abs() < 0.001);
    }

    #[test]
    fn the_curl_is_lateral_and_goes_away_at_both_ends() {
        let s = strips(rect(20.0, 30.0, 600.0, 400.0), rect(700.0, 800.0, 48.0, 48.0), 40);
        let middle = at(s[0], 0.5);
        assert!(middle.x != s[0].from.x);
        assert_eq!(at(s[0], 0.0), s[0].from);
        assert_eq!(at(s[0], 1.0), s[0].to);
    }

    #[test]
    fn count_is_bounded() {
        assert_eq!(strips(rect(0.0, 0.0, 10.0, 10.0), rect(0.0, 0.0, 1.0, 1.0), 0).len(), 8);
        assert_eq!(strips(rect(0.0, 0.0, 10.0, 10.0), rect(0.0, 0.0, 1.0, 1.0), 999).len(), 160);
    }
}
