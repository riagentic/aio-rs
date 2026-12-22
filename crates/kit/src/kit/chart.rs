//! `Chart`: lines, areas, bands, bars and dots on linear, log or time axes,
//! with reference lines, as SVG: crisp at
//! any size, themed by the kit's tokens (`--aio-series-1` … `-8`,
//! `--aio-border`, `--aio-muted`), its text selectable. Ticks fall on round
//! numbers; a line of more points than its width has pixels is thinned to
//! what those pixels show (each column's first, lowest, highest and last).
use aio_core::fmt::short;
use aio_ui::ui::prelude::*;

/// How a series is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    /// A line through its points, in order.
    #[default]
    Line,
    /// A bar from the axis to each point; bar series side by side.
    Bar,
    /// A dot at each point.
    Scatter,
    /// A line, filled down to 0 (or to the axis's end, when 0 is off it).
    Area,
    /// A filled shape through its points, closed: a range between two
    /// lines ([`Series::band`]). It has no hover point.
    Band,
}

/// One named series of `(x, y)` points. Non-finite points are left out (a
/// line breaks there), and so are points ≤ 0 on a log axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub points: Vec<(f64, f64)>,
    pub mark: Mark,
    /// A CSS colour; unset: the next of the theme's `--aio-series-N`.
    pub color: Option<String>,
}

impl Series {
    fn of(mark: Mark, name: impl Into<String>, points: impl Into<Vec<(f64, f64)>>) -> Self {
        Self { name: name.into(), points: points.into(), mark, color: None }
    }

    /// A line through `points`.
    pub fn line(name: impl Into<String>, points: impl Into<Vec<(f64, f64)>>) -> Self {
        Self::of(Mark::Line, name, points)
    }

    /// Bars at `points`.
    pub fn bar(name: impl Into<String>, points: impl Into<Vec<(f64, f64)>>) -> Self {
        Self::of(Mark::Bar, name, points)
    }

    /// Dots at `points`.
    pub fn scatter(name: impl Into<String>, points: impl Into<Vec<(f64, f64)>>) -> Self {
        Self::of(Mark::Scatter, name, points)
    }

    /// A line through `points`, filled down to the axis.
    pub fn area(name: impl Into<String>, points: impl Into<Vec<(f64, f64)>>) -> Self {
        Self::of(Mark::Area, name, points)
    }

    /// The range from `low` to `high` at each x, as `(x, low, high)`: a
    /// min-max envelope, a confidence interval, a comfort zone. Give it
    /// before the line it surrounds, so the line draws over it.
    pub fn band(name: impl Into<String>, ranges: impl IntoIterator<Item = (f64, f64, f64)>) -> Self {
        let r: Vec<(f64, f64, f64)> = ranges.into_iter().collect();
        let points: Vec<(f64, f64)> = r.iter().map(|p| (p.0, p.2)).chain(r.iter().rev().map(|p| (p.0, p.1))).collect();
        Self::of(Mark::Band, name, points)
    }

    /// Drawn in `css` (`"var(--aio-accent)"`, `"#e34948"`).
    pub fn color(self, css: impl Into<String>) -> Self {
        Self { color: Some(css.into()), ..self }
    }
}

/// An axis's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Linear,
    /// Base 10: ticks at powers of ten (and 2 and 5 between them when it
    /// spans one).
    Log,
    /// Values are instants (ms since the epoch): ticks at round times of
    /// this machine's zone, named by their step (`14:30`, `03-09`,
    /// `2026-03`, `2026`).
    Time,
}

/// An axis: its label, scale and range. Unset ends follow the data (a
/// linear y axis out to round ticks, and to 0 under bars; a log axis to
/// whole powers of ten).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    pub label: String,
    pub scale: Scale,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Names for x = 0, 1, 2 …, shown in place of numbers (bars by category).
    pub names: Vec<String>,
}

impl Axis {
    /// A linear axis labelled `label`.
    pub fn linear(label: impl Into<String>) -> Self {
        Self { label: label.into(), ..Self::default() }
    }

    /// A log axis labelled `label`.
    pub fn log(label: impl Into<String>) -> Self {
        Self { label: label.into(), scale: Scale::Log, ..Self::default() }
    }

    /// A time axis labelled `label`: values in ms since the epoch.
    pub fn time(label: impl Into<String>) -> Self {
        Self { label: label.into(), scale: Scale::Time, ..Self::default() }
    }

    /// Categories: x = 0, 1, 2 … shown as `names`.
    pub fn names(label: impl Into<String>, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self { label: label.into(), names: names.into_iter().map(Into::into).collect(), ..Self::default() }
    }

    /// From `min` to `max`, whatever the data.
    pub fn range(self, min: f64, max: f64) -> Self {
        Self { min: Some(min), max: Some(max), ..self }
    }
}

/// A line across the plot at one value: a limit, a target, "now".
#[derive(Clone, Debug, PartialEq)]
pub struct RefLine {
    pub at: f64,
    /// At an x value (a vertical line); else at a y value.
    pub vertical: bool,
    pub label: String,
    /// A CSS colour; unset: the theme's muted ink.
    pub color: Option<String>,
}

impl RefLine {
    /// A vertical line at x = `at`.
    pub fn x(at: f64, label: impl Into<String>) -> Self {
        Self { at, vertical: true, label: label.into(), color: None }
    }

    /// A horizontal line at y = `at`. The y axis reaches out to it.
    pub fn y(at: f64, label: impl Into<String>) -> Self {
        Self { at, vertical: false, label: label.into(), color: None }
    }

    /// Drawn in `css`.
    pub fn color(self, css: impl Into<String>) -> Self {
        Self { color: Some(css.into()), ..self }
    }
}

/// The point under the pointer, for [`Chart`]'s `onhover`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartHover {
    /// The series' index and name.
    pub series: usize,
    pub name: String,
    /// The point's values.
    pub x: f64,
    pub y: f64,
}

const DAY: i64 = 86_400_000;

/// `ms` (wall clock, as if UTC) as `(year, month, day, ms of the day)`.
fn wall(ms: i64) -> (i64, u32, u32, i64) {
    let (y, m, d) = aio_core::date::date(ms.div_euclid(DAY));
    (y, m, d, ms.rem_euclid(DAY))
}

/// A time axis's ticks from `lo` to `hi` (ms since the epoch), about
/// `room` of them (pure): round times on the wall clock that is `east(ms)`
/// seconds ahead of UTC, each with its text.
fn time_ticks(lo: f64, hi: f64, room: f64, east: &dyn Fn(i64) -> i64) -> Vec<(f64, String)> {
    const STEPS: [i64; 15] = [
        1000,
        5000,
        15_000,
        30_000,
        60_000,
        300_000,
        900_000,
        1_800_000,
        3_600_000,
        3 * 3_600_000,
        6 * 3_600_000,
        12 * 3_600_000,
        DAY,
        2 * DAY,
        7 * DAY,
    ];
    let raw = (hi - lo) / room.max(1.0);
    if !(raw.is_finite() && raw > 0.0 && lo.abs() < 1e17 && hi.abs() < 1e17) {
        return vec![];
    }
    // A wall-clock instant back on the real clock (the offset there, found in two steps).
    let real = |w: i64| w - east(w - east(w) * 1000) * 1000;
    let (wlo, whi) = (lo as i64 + east(lo as i64) * 1000, hi as i64 + east(hi as i64) * 1000);
    let hms = |t: i64| format!("{:02}:{:02}", t / 3_600_000, t / 60_000 % 60);
    let inside = |(t, _): &(f64, String)| *t >= lo && *t <= hi;
    let months = |n: i64, text: &dyn Fn(i64, u32) -> String| {
        let (y0, m0, ..) = wall(wlo);
        let (y1, m1, ..) = wall(whi);
        let first = (y0 * 12 + i64::from(m0) - 1).div_euclid(n) * n;
        (0..)
            .map(|k| first + k * n)
            .take_while(|&i| i <= y1 * 12 + i64::from(m1))
            .map(|i| (i.div_euclid(12), i.rem_euclid(12) as u32 + 1))
            .map(|(y, m)| (real(aio_core::date::days(y, m, 1) * DAY) as f64, text(y, m)))
            .filter(inside)
            .collect::<Vec<_>>()
    };
    // The step in months: years past 8.5 of them (between 6 and 12), months past two weeks.
    let in_months = raw / (30.44 * DAY as f64);
    if in_months > 8.5 {
        let years = (nice(in_months / 12.0).round() as i64).max(1);
        return months(12 * years, &|y, _| format!("{y}"));
    }
    if in_months > 0.48 {
        let n = if in_months > 4.24 {
            6
        } else if in_months > 1.73 {
            3
        } else {
            1
        };
        return months(n, &|y, m| format!("{y}-{m:02}"));
    }
    let step = match raw < 1000.0 {
        true => (nice(raw) as i64).max(1),
        false => STEPS.into_iter().find(|s| *s as f64 >= raw).unwrap_or(7 * DAY),
    };
    // Weeks start on a Monday (day 0 was a Thursday).
    let phase = if step == 7 * DAY { 4 * DAY } else { 0 };
    let first = (wlo - phase).div_euclid(step) * step + phase;
    (0..)
        .map(|k| first + k * step)
        .take_while(|&w| w <= whi + step)
        .map(|w| {
            let (_, m, d, t) = wall(w);
            let text = match step {
                s if s < 1000 => format!("{}:{:02}.{:03}", hms(t), t / 1000 % 60, t % 1000),
                s if s < 60_000 => format!("{}:{:02}", hms(t), t / 1000 % 60),
                s if s < DAY && t != 0 => hms(t),
                _ => format!("{m:02}-{d:02}"),
            };
            (real(w) as f64, text)
        })
        .filter(inside)
        .collect()
}

/// An instant in full, for the hover: `2026-03-09 14:30` (pure given `east`).
fn time_text(ms: f64, east: i64) -> String {
    let (y, m, d, t) = wall(ms as i64 + east * 1000);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}", t / 3_600_000, t / 60_000 % 60)
}

/// This machine's offset at `ms`, seconds east.
fn east(ms: i64) -> i64 {
    aio_core::date::offset_s(ms).unwrap_or(0)
}

/// The round step nearest `raw`: 1, 2 or 5 × 10ⁿ (pure).
fn nice(raw: f64) -> f64 {
    let m = 10f64.powf(raw.log10().floor());
    let e = raw / m;
    m * if e >= 50f64.sqrt() {
        10.0
    } else if e >= 10f64.sqrt() {
        5.0
    } else if e >= 2f64.sqrt() {
        2.0
    } else {
        1.0
    }
}

/// An axis's ends and ticks, about `room` of them.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    lo: f64,
    hi: f64,
    log: bool,
    ticks: Vec<f64>,
}

impl Span {
    /// Where `v` falls, 0 at `lo` to 1 at `hi`.
    fn at(&self, v: f64) -> f64 {
        let f = |v: f64| if self.log { v.log10() } else { v };
        (f(v) - f(self.lo)) / (f(self.hi) - f(self.lo))
    }
}

/// The span of `vals` on `axis` (pure): `round` takes the ends out to
/// ticks, `zero` takes in 0, `pad` widens each side (half a bar's slot).
fn span(axis: &Axis, vals: impl Iterator<Item = f64>, room: f64, round: bool, zero: bool, pad: f64) -> Span {
    let log = axis.scale == Scale::Log;
    let ok = |v: &f64| v.is_finite() && (!log || *v > 0.0);
    let (mut lo, mut hi) =
        vals.filter(ok).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if lo > hi {
        (lo, hi) = if log { (1.0, 10.0) } else { (0.0, 1.0) };
    }
    if zero && !log {
        (lo, hi) = (lo.min(0.0), hi.max(0.0));
    }
    if !axis.names.is_empty() {
        (lo, hi) = (lo.min(0.0), hi.max(axis.names.len() as f64 - 1.0));
    }
    (lo, hi) = (lo - pad, hi + pad);
    let (lo, hi) = (axis.min.filter(ok).unwrap_or(lo), axis.max.filter(ok).unwrap_or(hi));
    // A range given backwards (or a set end past the data's other one) is the same range.
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let room = room.max(2.0);
    if log {
        let (a, b) = (lo.log10().floor(), hi.log10().ceil().max(lo.log10().floor() + 1.0));
        let a = if axis.min.is_some() { lo.log10() } else { a };
        let b = if axis.max.is_some() { hi.log10() } else { b };
        // A set range from and to one value still needs a span (one decade).
        let b = if b > a { b } else { a + 1.0 };
        let decades = (b - a).ceil() as i32;
        let each: &[f64] = if decades < 2 { &[1.0, 2.0, 5.0] } else { &[1.0] };
        // Powers of ten are short and evenly spaced: twice as many fit.
        let stride = ((decades as f64 / (room * 2.0)).ceil() as i32).max(1);
        let ticks = (a.floor() as i32..=b.ceil() as i32)
            .filter(|d| d.rem_euclid(stride) == 0)
            .flat_map(|d| each.iter().map(move |m| m * 10f64.powi(d)))
            .filter(|t| t.log10() >= a - 1e-9 && t.log10() <= b + 1e-9)
            .collect();
        return Span { lo: 10f64.powf(a), hi: 10f64.powf(b), log, ticks };
    }
    // One value: a span around it, one an `f64` that large still tells apart.
    let around = (lo.abs() * 1e-12).max(1.0);
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo - around, hi + around) };
    let step = if axis.names.is_empty() { nice((hi - lo) / room) } else { nice((hi - lo) / room).max(1.0) };
    let (lo, hi) = match round {
        true => (
            if axis.min.is_some() { lo } else { (lo / step).floor() * step },
            if axis.max.is_some() { hi } else { (hi / step).ceil() * step },
        ),
        false => (lo, hi),
    };
    let ticks =
        ((lo / step - 1e-9).ceil() as i64..=(hi / step + 1e-9).floor() as i64).map(|k| k as f64 * step).collect();
    Span { lo, hi, log, ticks }
}

/// An axis's ticks and their texts: round times on a time axis, else the
/// span's own, named or numbered.
fn ticks(axis: &Axis, sp: &Span, room: f64) -> Vec<(f64, String)> {
    match axis.scale {
        Scale::Time => time_ticks(sp.lo, sp.hi, room, &east),
        _ => sp.ticks.iter().map(|&v| (v, tick_text(axis, v))).collect(),
    }
}

/// A tick's text: its name on a category axis, else its number.
fn tick_text(axis: &Axis, v: f64) -> String {
    match axis.names.get(v.round() as usize) {
        Some(n) if !axis.names.is_empty() && (v - v.round()).abs() < 1e-9 && v >= 0.0 => n.clone(),
        _ if !axis.names.is_empty() => String::new(),
        _ => short(v),
    }
}

/// A line's points, thinned to the first, lowest, highest and last of each
/// pixel column when there are many more points than columns and x only
/// grows (pure): what it draws is the same.
fn thin(pts: &[(f64, f64)], px: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
    let sorted = pts.windows(2).all(|w| w[0].0 <= w[1].0 || !(w[0].0.is_finite() && w[1].0.is_finite()));
    if pts.len() < 4096 || !sorted {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    let mut col: Vec<(f64, f64)> = Vec::new();
    let flush = |col: &mut Vec<(f64, f64)>, out: &mut Vec<(f64, f64)>| {
        if let (Some(&first), Some(&last)) = (col.first(), col.last()) {
            let lo = col.iter().copied().fold(first, |a, p| if p.1 < a.1 { p } else { a });
            let hi = col.iter().copied().fold(first, |a, p| if p.1 > a.1 { p } else { a });
            let mut four = [first, lo, hi, last];
            four.sort_by(|a, b| a.0.total_cmp(&b.0));
            for p in four {
                if out.last() != Some(&p) {
                    out.push(p);
                }
            }
        }
        col.clear();
    };
    let mut at = f64::NAN;
    for &p in pts {
        if !(p.0.is_finite() && p.1.is_finite()) {
            flush(&mut col, &mut out);
            out.push(p);
            continue;
        }
        let c = px(p.0).floor();
        if c != at {
            flush(&mut col, &mut out);
            at = c;
        }
        col.push(p);
    }
    flush(&mut col, &mut out);
    out
}

/// A series' colour.
fn color(s: &Series, i: usize) -> String {
    const FALLBACK: [&str; 8] =
        ["#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#e87ba4", "#008300", "#6250d6", "#e34948"];
    s.color.clone().unwrap_or_else(|| format!("var(--aio-series-{}, {})", i % 8 + 1, FALLBACK[i % 8]))
}

/// A legend swatch's style: a stroke for a line, a square for the rest.
fn swatch(s: &Series, i: usize) -> String {
    let c = color(s, i);
    match s.mark {
        Mark::Line => format!("width: 14px; height: 2px; background: {c}"),
        Mark::Band => format!("width: 10px; height: 10px; border-radius: 2px; background: {c}; opacity: .35"),
        _ => format!("width: 10px; height: 10px; border-radius: 2px; background: {c}"),
    }
}

/// A reference line as drawn: its ends (x1, y1, x2, y2), colour, its
/// label's place (x, y, anchor) and text.
type RefDrawn = ((f64, f64, f64, f64), String, (f64, f64, &'static str), String);

/// Everything drawn, in pixels of a `w` × `h` box (pure).
#[derive(Clone, Debug, PartialEq)]
struct Plot {
    w: f64,
    h: f64,
    /// Along y: (y, left, right, text); along x: (x, bottom, text).
    yt: Vec<(f64, f64, f64, String)>,
    xt: Vec<(f64, f64, String)>,
    /// The axes' labels: (transform, text).
    labels: Vec<(String, String)>,
    /// Each path and its style, in drawing order (an area is two: fill, line).
    paths: Vec<(String, String)>,
    refs: Vec<RefDrawn>,
    /// What the series may cover (the plot area and half a dot more): x, y, w, h.
    clip: (f64, f64, f64, f64),
    /// Per series: its points in pixels, as drawn (for the hover).
    at: Vec<Vec<(f64, f64, f64, f64)>>,
}

fn plot(series: &[Series], refs: &[RefLine], x: &Axis, y: &Axis, w: f64, h: f64) -> Plot {
    let bars = series.iter().filter(|s| s.mark == Mark::Bar).count();
    let xs = || series.iter().flat_map(|s| s.points.iter().map(|p| p.0));
    // A horizontal reference line is in the picture; a vertical one only when the data reaches it.
    let ys = || {
        series
            .iter()
            .flat_map(|s| s.points.iter().map(|p| p.1))
            .chain(refs.iter().filter(|r| !r.vertical).map(|r| r.at))
    };
    let yroom = (h - 40.0) / 50.0;
    let ysp = span(y, ys(), yroom, true, bars > 0, 0.0);
    let yticks = ticks(y, &ysp, yroom);
    let widest = yticks.iter().map(|t| t.1.chars().count()).max().unwrap_or(1) as f64;
    // Margins: left, right, top, bottom.
    let m = (
        10.0 + widest * 6.5 + if y.label.is_empty() { 0.0 } else { 18.0 },
        16.0,
        10.0,
        24.0 + if x.label.is_empty() { 0.0 } else { 18.0 },
    );
    let (pw, ph) = ((w - m.0 - m.1).max(1.0), (h - m.2 - m.3).max(1.0));
    // Bars: half the closest two x's apart on each side.
    let pad = match bars > 0 && x.scale == Scale::Linear {
        true => {
            let mut v: Vec<f64> = series
                .iter()
                .filter(|s| s.mark == Mark::Bar)
                .flat_map(|s| s.points.iter().map(|p| p.0))
                .filter(|v| v.is_finite())
                .collect();
            aio_core::__kit::sort_by(&mut v, f64::total_cmp);
            v.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.0).reduce(f64::min).unwrap_or(1.0) / 2.0
        }
        false => 0.0,
    };
    let xsp = span(x, xs(), pw / 100.0, false, false, pad);
    let px = |v: f64| m.0 + xsp.at(v) * pw;
    let py = |v: f64| m.2 + (1.0 - ysp.at(v)) * ph;
    let usable = |(a, b): (f64, f64)| {
        a.is_finite() && b.is_finite() && (x.scale != Scale::Log || a > 0.0) && (y.scale != Scale::Log || b > 0.0)
    };
    // Bars: each x's slot, shared by the bar series side by side.
    let gap = series
        .iter()
        .filter(|s| s.mark == Mark::Bar)
        .flat_map(|s| {
            let mut v: Vec<f64> = s.points.iter().map(|p| px(p.0)).filter(|v| v.is_finite()).collect();
            aio_core::__kit::sort_by(&mut v, f64::total_cmp);
            v.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.5).collect::<Vec<_>>()
        })
        .fold(pw / 2.0, f64::min);
    let slot = gap * 0.8 / bars.max(1) as f64;
    let base = py(if y.scale == Scale::Log { ysp.lo } else { 0f64.clamp(ysp.lo, ysp.hi) });
    let mut nbar = 0;
    let mut paths = Vec::new();
    let mut at = Vec::new();
    for (i, s) in series.iter().enumerate() {
        let pts: Vec<(f64, f64)> = match s.mark {
            Mark::Line | Mark::Area => thin(&s.points, px),
            _ => s.points.clone(),
        };
        let mut d = String::with_capacity(pts.len() * 14);
        let mut hits = Vec::new();
        let mut pen = false;
        let k = nbar as f64;
        // An area's fill: each unbroken run, closed along the base.
        let (mut fill, mut last) = (String::new(), 0.0);
        use std::fmt::Write;
        for p in pts {
            if !usable(p) {
                if pen && s.mark == Mark::Area {
                    _ = write!(fill, "L{last:.1} {base:.1}Z");
                }
                pen = s.mark == Mark::Band && pen;
                continue;
            }
            let (a, b) = (px(p.0), py(p.1));
            if s.mark == Mark::Area {
                _ = match pen {
                    true => write!(fill, "L{a:.1} {b:.1}"),
                    false => write!(fill, "M{a:.1} {base:.1}L{a:.1} {b:.1}"),
                };
                last = a;
            }
            match s.mark {
                Mark::Band => {
                    _ = write!(d, "{}{a:.1} {b:.1}", if pen { "L" } else { "M" });
                    pen = true;
                    continue;
                }
                Mark::Line | Mark::Area => _ = write!(d, "{}{a:.1} {b:.1}", if pen { "L" } else { "M" }),
                Mark::Scatter => _ = write!(d, "M{a:.1} {b:.1}h0"),
                Mark::Bar => {
                    let x0 = a - gap * 0.4 + k * slot + 1.0;
                    _ = write!(d, "M{x0:.1} {base:.1}V{b:.1}h{:.1}V{base:.1}Z", (slot - 2.0).max(1.0));
                    hits.push((x0 + (slot - 2.0).max(1.0) / 2.0, b, p.0, p.1));
                    continue;
                }
            }
            pen = true;
            hits.push((a, b, p.0, p.1));
        }
        if s.mark == Mark::Bar {
            nbar += 1;
        }
        let c = color(s, i);
        if s.mark == Mark::Area {
            if pen {
                _ = write!(fill, "L{last:.1} {base:.1}Z");
            }
            paths.push((fill, format!("fill: {c}; fill-opacity: .2")));
        }
        if s.mark == Mark::Band && pen {
            d.push('Z');
        }
        let style = match s.mark {
            Mark::Line | Mark::Area => {
                format!("fill: none; stroke: {c}; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round")
            }
            Mark::Band => format!("fill: {c}; fill-opacity: .2"),
            Mark::Scatter => format!("fill: none; stroke: {c}; stroke-width: 8; stroke-linecap: round"),
            Mark::Bar => format!("fill: {c}"),
        };
        paths.push((d, style));
        at.push(hits);
    }
    let bottom = h - m.3;
    let xt =
        ticks(x, &xsp, pw / 100.0).into_iter().map(|(v, t)| (px(v), bottom, t)).filter(|t| !t.2.is_empty()).collect();
    let yt = yticks.into_iter().map(|(v, t)| (py(v), m.0, w - m.1, t)).collect();
    let refs = refs
        .iter()
        .filter(|r| {
            let sp = if r.vertical { &xsp } else { &ysp };
            r.at.is_finite() && (!sp.log || r.at > 0.0) && (-1e-9..=1.0 + 1e-9).contains(&sp.at(r.at))
        })
        .map(|r| {
            let c = r.color.clone().unwrap_or_else(|| "var(--aio-muted, currentColor)".into());
            match r.vertical {
                true => ((px(r.at), m.2, px(r.at), bottom), c, (px(r.at) + 4.0, m.2 + 8.0, "start"), r.label.clone()),
                false => ((m.0, py(r.at), w - m.1, py(r.at)), c, (w - m.1, py(r.at) - 5.0, "end"), r.label.clone()),
            }
        })
        .collect();
    let mut labels = vec![];
    if !x.label.is_empty() {
        labels.push((format!("translate({:.1} {:.1})", m.0 + pw / 2.0, h - 8.0), x.label.clone()));
    }
    if !y.label.is_empty() {
        labels.push((format!("translate(10 {:.1}) rotate(-90)", m.2 + ph / 2.0), y.label.clone()));
    }
    Plot { w, h, xt, yt, labels, paths, refs, at, clip: (m.0 - 6.0, m.2 - 6.0, pw + 12.0, ph + 12.0) }
}

/// The point nearest `(x, y)` within 32 px: its series and point.
fn nearest(p: &Plot, x: f64, y: f64) -> Option<(usize, (f64, f64, f64, f64))> {
    p.at.iter()
        .enumerate()
        .flat_map(|(i, s)| s.iter().map(move |q| (i, *q)))
        .map(|(i, q)| ((q.0 - x).powi(2) + (q.1 - y).powi(2), i, q))
        .filter(|(d, ..)| *d <= 32.0 * 32.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i, q)| (i, q))
}

/// What a screen reader hears of it (pure).
fn describe(series: &[Series], refs: &[RefLine], x: &Axis, y: &Axis) -> String {
    let say = |a: &Axis, v: f64| if a.scale == Scale::Time { time_text(v, east(v as i64)) } else { short(v) };
    let range = |a: &Axis, v: &mut dyn Iterator<Item = f64>| {
        let (lo, hi) =
            v.filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        if lo <= hi { format!("{} to {}", say(a, lo), say(a, hi)) } else { "none".into() }
    };
    let name = |a: &Axis, s: &str| if a.label.is_empty() { s.to_string() } else { a.label.clone() };
    series
        .iter()
        .map(|s| {
            let kind = ["line", "bars", "dots", "area", "band"][s.mark as usize];
            format!(
                "{} ({kind}): {} points, {} {}, {} {}.",
                s.name,
                s.points.len(),
                name(x, "x"),
                range(x, &mut s.points.iter().map(|p| p.0)),
                name(y, "y"),
                range(y, &mut s.points.iter().map(|p| p.1))
            )
        })
        .chain(refs.iter().map(|r| {
            let (a, axis) = if r.vertical { (x, "x") } else { (y, "y") };
            format!("{} (reference): {} {}.", r.label, name(a, axis), say(a, r.at))
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A chart of `series` (each a line, an area, a band, bars or dots, drawn
/// in the order given, so marks mix) on axes `x` and `y` (linear, log,
/// time, or categories), with ticks at round numbers, a legend for two
/// series or more, and the nearest point's values on hover. `refs` are
/// lines across it at one value. `onhover` hears the point under the
/// pointer (`None` when it leaves), for a readout of the app's own.
/// `label` is its accessible name (show a heading of your own); a screen
/// reader also hears each series' range. As wide as its box, `height`
/// px tall (240).
///
/// `Chart { series: vec![Series::line("load", points)] }` is a whole chart.
#[component]
pub fn Chart(
    series: Prop<Vec<Series>>,
    #[props(default)] x: Prop<Axis>,
    #[props(default)] y: Prop<Axis>,
    #[props(default)] refs: Prop<Vec<RefLine>>,
    onhover: Option<EventHandler<Option<ChartHover>>>,
    #[props(default, into)] label: Prop<String>,
    #[props(default = 240.0)] height: Prop<f64>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let id = super::use_id("chart");
    let width = signal(|| 640.0);
    let drawn = memo(move || {
        series.with(|s| refs.with(|r| x.with(|x| y.with(|y| plot(s, r, x, y, width.get(), height.get())))))
    });
    let hover = signal(|| None::<(f64, f64)>);
    let near = memo(move || hover.get().and_then(|(a, b)| drawn.with(|p| nearest(p, a, b))));
    let desc = memo(move || series.with(|s| refs.with(|r| x.with(|x| y.with(|y| describe(s, r, x, y))))));
    // The app's readout hears each change of the point under the pointer.
    let point = move |at: Option<(f64, f64)>| {
        let before = near.get_untracked();
        hover.set(at);
        let now = near.get_untracked();
        if let Some(f) = onhover.filter(|_| before != now) {
            f.call(now.map(|(i, (_, _, x, y))| ChartHover {
                series: i,
                name: series.with_untracked(|s| s.get(i).map(|s| s.name.clone()).unwrap_or_default()),
                x,
                y,
            }))
        }
    };
    let legend = memo(move || {
        series.with(|s| match s.len() {
            0 | 1 => vec![],
            _ => s.iter().enumerate().map(|(i, s)| (s.name.clone(), swatch(s, i))).collect(),
        })
    });
    let tip = memo(move || {
        near.get().map(|(i, (a, b, vx, vy))| {
            let (name, xs) = series.with(|s| (s.get(i).map(|s| s.name.clone()).unwrap_or_default(), s.len()));
            let xv = x.with(|x| match tick_text(x, vx) {
                _ if x.scale == Scale::Time => time_text(vx, east(vx as i64)),
                t if t.is_empty() => short(vx),
                t => t,
            });
            let lead = if xs > 1 { format!("{name} · ") } else { String::new() };
            (a, drawn.with(|p| a / p.w * 100.0), b, format!("{lead}{xv}: {}", short(vy)))
        })
    });
    let (did, cid) = (format!("{id}-d"), format!("{id}-c"));
    let name = memo(move || if label.get().is_empty() { "Chart".to_string() } else { label.get() });
    let ink = "fill: var(--aio-muted, currentColor); font-size: 11px";
    let rule = "stroke: var(--aio-border, #8884); stroke-width: 1";
    rsx! {
        div {
            class: super::join("aio-chart", &class.get()),
            onresize: move |e: ResizeEvent| {
                if let Ok(s) = e.get_border_box_size() && s.width > 0.0 {
                    width.set(s.width)
                }
            },
            ..attributes,
            if !legend.get().is_empty() {
                div { class: "aio-chart__legend", style: "display: flex; flex-wrap: wrap; gap: 4px 14px; font-size: .8em; margin-bottom: 4px",
                    for (i, (name, swatch)) in legend.get().into_iter().enumerate() {
                        span { key: "{i}", style: "display: inline-flex; align-items: center; gap: 6px",
                            span { "aria-hidden": "true", style: "{swatch}" }
                            "{name}"
                        }
                    }
                }
            }
            div { style: "position: relative",
                svg {
                    // Named by `aria-label`, not a `<title>`: the browser shows one as a tooltip.
                    role: "img",
                    "aria-label": "{name}",
                    "aria-describedby": "{did}",
                    width: "100%",
                    height: height.get(),
                    view_box: drawn.with(|p| format!("0 0 {} {}", p.w, p.h)),
                    style: "display: block; overflow: visible",
                    onpointermove: move |e: PointerEvent| {
                        let p = e.element_coordinates();
                        point(Some((p.x, p.y)))
                    },
                    onpointerleave: move |_| point(None),
                    clipPath { id: "{cid}",
                        rect { x: drawn.with(|p| p.clip.0), y: drawn.with(|p| p.clip.1), width: drawn.with(|p| p.clip.2), height: drawn.with(|p| p.clip.3) }
                    }
                    desc { id: "{did}", "{desc}" }
                    g { style: "pointer-events: none",
                        for (i, (at, x0, x1, text)) in drawn.with(|p| p.yt.clone()).into_iter().enumerate() {
                            g { key: "{i}",
                                line { x1: "{x0}", x2: "{x1}", y1: "{at:.1}", y2: "{at:.1}", style: rule }
                                text { x: "{x0 - 6.0}", y: "{at:.1}", "text-anchor": "end", "dominant-baseline": "middle", style: ink, "{text}" }
                            }
                        }
                        for (i, (at, y0, text)) in drawn.with(|p| p.xt.clone()).into_iter().enumerate() {
                            g { key: "{i}",
                                line { x1: "{at:.1}", x2: "{at:.1}", y1: "{y0}", y2: "{y0 + 4.0}", style: rule }
                                text { x: "{at:.1}", y: "{y0 + 16.0}", "text-anchor": "middle", style: ink, "{text}" }
                            }
                        }
                        for (i, (transform, text)) in drawn.with(|p| p.labels.clone()).into_iter().enumerate() {
                            text { key: "{i}", transform: "{transform}", "text-anchor": "middle", "dominant-baseline": "middle", style: ink, "{text}" }
                        }
                        g { "clip-path": "url(#{cid})",
                            for (i, (d, style)) in drawn.with(|p| p.paths.clone()).into_iter().enumerate() {
                                path { key: "{i}", d: "{d}", style: "{style}" }
                            }
                        }
                        for (i, ((x1, y1, x2, y2), color, (tx, ty, anchor), text)) in drawn.with(|p| p.refs.clone()).into_iter().enumerate() {
                            g { key: "{i}", class: "aio-chart__ref",
                                line { x1: "{x1:.1}", x2: "{x2:.1}", y1: "{y1:.1}", y2: "{y2:.1}", style: "stroke: {color}; stroke-width: 1; stroke-dasharray: 4 3" }
                                text { x: "{tx:.1}", y: "{ty:.1}", "text-anchor": anchor, style: "fill: {color}; font-size: 11px", "{text}" }
                            }
                        }
                        if let Some((a, _, b, _)) = tip.get() {
                            circle { cx: "{a:.1}", cy: "{b:.1}", r: "5", style: "fill: none; stroke: var(--aio-text, CanvasText); stroke-width: 2" }
                        }
                    }
                }
                if let Some((_, a, b, text)) = tip.get() {
                    div { class: "aio-chart__tip", "data-t": "chartTip",
                        style: "position: absolute; pointer-events: none; left: {a}%; top: {b}px; transform: translate(-50%, calc(-100% - 10px)); padding: 2px 6px; border-radius: 4px; white-space: nowrap; font-size: .8em; background: var(--aio-text, CanvasText); color: var(--aio-bg, Canvas)",
                        "{text}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(a: &Axis, v: &[f64], room: f64, round: bool) -> (f64, f64, Vec<f64>) {
        let s = span(a, v.iter().copied(), room, round, false, 0.0);
        (s.lo, s.hi, s.ticks)
    }

    #[test]
    fn steps_are_the_nearest_round_numbers() {
        let got: Vec<f64> = [0.9, 1.2, 1.5, 3.0, 4.0, 7.0, 7.2, 0.023].into_iter().map(nice).collect();
        assert_eq!(got, [1.0, 1.0, 2.0, 2.0, 5.0, 5.0, 10.0, 0.02]);
    }

    #[test]
    fn a_linear_axis_ends_on_ticks_when_asked_and_a_log_axis_on_decades() {
        let lin = Axis::default();
        assert_eq!(ticks(&lin, &[0.3, 9.2], 5.0, true), (0.0, 10.0, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]));
        assert_eq!(ticks(&lin, &[0.3, 9.2], 5.0, false).2, [2.0, 4.0, 6.0, 8.0], "x stays on the data");
        assert_eq!(ticks(&lin, &[5.0, 5.0], 2.0, true).0, 4.0, "one value: a span around it");
        let (lo, hi, t) = ticks(&lin, &[1e16, 1e16], 4.0, true);
        assert!(lo < 1e16 && 1e16 < hi && (2..10).contains(&t.len()), "{lo} {hi} {t:?}");
        assert_eq!(
            ticks(&lin.clone().range(-1.0, 1.0), &[0.0, 50.0], 4.0, true),
            (-1.0, 1.0, vec![-1.0, -0.5, 0.0, 0.5, 1.0])
        );
        let log = Axis::log("");
        assert_eq!(
            ticks(&log, &[0.5, 900.0, -3.0, 0.0], 4.0, true),
            (0.1, 1000.0, vec![0.1, 1.0, 10.0, 100.0, 1000.0]),
            "≤ 0 left out"
        );
        assert_eq!(ticks(&log, &[2.0, 8.0], 4.0, true).2, [1.0, 2.0, 5.0, 10.0], "one decade: 2 and 5 too");
        assert_eq!(
            ticks(&log, &[1e-6, 1e6], 3.0, true).2,
            [1e-6, 1e-4, 0.01, 1.0, 100.0, 1e4, 1e6],
            "many: every few decades"
        );
        assert_eq!(ticks(&log, &[], 3.0, true), (1.0, 10.0, vec![1.0, 2.0, 5.0, 10.0]), "no data: one decade");
        // A range fixed to one value still has a span: no point maps to NaN.
        let fixed = log.clone().range(5.0, 5.0);
        let (lo, hi, t) = ticks(&fixed, &[5.0], 4.0, true);
        assert!((lo - 5.0).abs() < 1e-9 && (hi - 50.0).abs() < 1e-9 && t == [5.0, 10.0, 20.0, 50.0], "{lo} {hi} {t:?}");
        // A span of one decade on a set range keeps its 2 and 5 ticks too.
        assert_eq!(ticks(&log.clone().range(5.0, 50.0), &[5.0, 50.0], 4.0, true).2, [5.0, 10.0, 20.0, 50.0]);
        let s = [Series::line("a", vec![(5.0, 5.0), (5.0, 5.0)])];
        let p = plot(&s, &[], &fixed, &fixed, 300.0, 200.0);
        assert!(!p.paths[0].0.contains("NaN"), "{}", p.paths[0].0);
    }

    #[test]
    fn a_range_given_backwards_is_the_same_range() {
        let back = Axis::default().range(10.0, 0.0);
        assert_eq!(ticks(&back, &[1.0, 5.0], 5.0, true), (0.0, 10.0, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]));
        let s = [Series::line("a", vec![(0.0, 1.0), (1.0, 5.0)])];
        let p = plot(&s, &[], &Axis::default(), &back, 300.0, 200.0);
        assert!(!p.paths[0].0.contains("NaN"), "{}", p.paths[0].0);
        let min_past_data = Axis { min: Some(10.0), ..Axis::default() };
        assert!(ticks(&min_past_data, &[1.0, 5.0], 5.0, true).2.iter().all(|t| t.is_finite()));
    }

    #[test]
    fn a_category_axis_names_its_whole_ticks() {
        let a = Axis::names("", ["a", "b", "c"]);
        let s = span(&a, [0.0, 2.0].into_iter(), 10.0, false, false, 0.5);
        assert_eq!((s.lo, s.hi), (-0.5, 2.5), "half a slot each side");
        let t: Vec<String> = s.ticks.iter().map(|&v| tick_text(&a, v)).filter(|t| !t.is_empty()).collect();
        assert_eq!(t, ["a", "b", "c"]);
        assert_eq!(tick_text(&Axis::default(), 1500.0), "1.5k");
    }

    #[test]
    fn a_long_line_keeps_each_pixel_columns_ends_and_extremes() {
        let pts: Vec<(f64, f64)> =
            (0..10_000).map(|i| (i as f64, if i == 5_003 { 99.0 } else { (i % 10) as f64 })).collect();
        let t = thin(&pts, |x| x / 100.0);
        assert!(t.len() <= 4 * 100, "{}", t.len());
        assert!(t.contains(&(5_003.0, 99.0)), "a spike stays");
        assert_eq!((t[0], *t.last().unwrap()), (pts[0], pts[9_999]));
        assert!(t.windows(2).all(|w| w[0].0 <= w[1].0), "still in order");
        let unsorted: Vec<(f64, f64)> = (0..5_000).map(|i| ((i % 3) as f64, 0.0)).collect();
        assert_eq!(thin(&unsorted, |x| x).len(), 5_000, "x that doesn't only grow: as it is");
    }

    #[test]
    fn a_plot_puts_points_in_its_box_and_skips_what_it_cannot_draw() {
        let s = [Series::line("a", vec![(0.0, 0.0), (f64::NAN, 1.0), (1.0, 1.0), (2.0, 2.0)])];
        let p = plot(&s, &[], &Axis::default(), &Axis::default(), 300.0, 200.0);
        assert!(
            p.paths[0].0.starts_with('M') && p.paths[0].0.matches('M').count() == 2,
            "a gap breaks the line: {}",
            p.paths[0].0
        );
        assert!(p.at[0].iter().all(|q| q.0 >= 0.0 && q.0 <= 300.0 && q.1 >= 0.0 && q.1 <= 200.0));
        assert_eq!(nearest(&p, p.at[0][1].0 + 3.0, p.at[0][1].1).map(|n| (n.1.2, n.1.3)), Some((1.0, 1.0)));
        assert_eq!(nearest(&p, -100.0, -100.0), None);
        let b = [Series::bar("a", vec![(0.0, 3.0)]), Series::bar("b", vec![(0.0, 5.0)])];
        let p = plot(&b, &[], &Axis::names("", ["x"]), &Axis::default(), 300.0, 200.0);
        assert!(p.at[0][0].0 < p.at[1][0].0, "bar series side by side");
        assert_eq!(p.yt[0].3, "0", "bars stand on 0");
    }

    #[test]
    fn a_screen_reader_hears_each_series_range() {
        let s = [Series::scatter("k", vec![(1.0, 2.0), (3.0, 4000.0)])];
        assert_eq!(
            describe(&s, &[RefLine::y(3000.0, "limit")], &Axis::log("intensity"), &Axis::default()),
            "k (dots): 2 points, intensity 1 to 3, y 2 to 4k. limit (reference): y 3k."
        );
    }

    #[test]
    fn an_area_closes_each_run_on_the_base_and_a_band_runs_out_and_back() {
        let s = [
            Series::band("range", [(0.0, 1.0, 3.0), (1.0, 2.0, 4.0)]),
            Series::area("a", vec![(0.0, 2.0), (1.0, 3.0), (f64::NAN, 2.0), (2.0, 1.0)]),
        ];
        assert_eq!(s[0].points, [(0.0, 3.0), (1.0, 4.0), (1.0, 2.0), (0.0, 1.0)]);
        let p = plot(&s, &[], &Axis::default(), &Axis::default(), 300.0, 200.0);
        let [(band, band_style), (fill, fill_style), (line, line_style)] = &p.paths[..] else {
            panic!("{:?}", p.paths)
        };
        assert!(band.matches('L').count() == 3 && band.ends_with('Z') && band_style.contains("fill-opacity"), "{band}");
        assert_eq!(fill.matches('Z').count(), 2, "one closed shape per unbroken run: {fill}");
        assert!(fill_style.starts_with("fill: var(--aio-series-2") && line_style.starts_with("fill: none"));
        assert_eq!(line.matches('M').count(), 2);
        assert!(p.at[0].is_empty(), "a band has no hover point");
        assert_eq!(p.at[1].len(), 3);
        assert_eq!(p.yt[0].3, "1", "an area does not pull the axis to 0");
    }

    #[test]
    fn a_reference_line_is_in_the_picture_and_one_off_the_axis_is_left_out() {
        let s = [Series::line("a", vec![(0.0, 1.0), (10.0, 5.0)])];
        let refs =
            [RefLine::y(9.0, "limit"), RefLine::x(5.0, "now"), RefLine::x(50.0, "later"), RefLine::y(f64::NAN, "")];
        let p = plot(&s, &refs, &Axis::default(), &Axis::default(), 300.0, 200.0);
        assert_eq!(p.yt.last().unwrap().3, "10", "the y axis reaches out to the limit");
        let [(limit, _, (.., end), text), (now, ..)] = &p.refs[..] else { panic!("{:?}", p.refs) };
        assert!(limit.1 == limit.3 && limit.0 < limit.2 && *end == "end" && text == "limit", "across: {limit:?}");
        assert!(now.0 == now.2 && now.1 < now.3, "up and down: {now:?}");
    }

    #[test]
    fn a_time_axis_ticks_on_round_wall_clock_times() {
        let h = 3_600_000.0;
        let texts = |lo: f64, hi: f64, room: f64, east: i64| -> Vec<String> {
            time_ticks(lo, hi, room, &move |_| east).into_iter().map(|t| t.1).collect()
        };
        // 2026-03-09 00:00 UTC, a Monday.
        let t0 = aio_core::date::days(2026, 3, 9) as f64 * 24.0 * h;
        assert_eq!(texts(t0 + 0.5 * h, t0 + 3.6 * h, 4.0, 0), ["01:00", "02:00", "03:00"]);
        assert_eq!(
            texts(t0 + 0.5 * h, t0 + 3.6 * h, 4.0, 1800),
            ["01:00", "02:00", "03:00", "04:00"],
            "on the zone's clock"
        );
        assert_eq!(time_ticks(t0, t0 + 3.0 * h, 3.0, &|_| 1800)[0].0, t0 + 0.5 * h, "01:00 there is 00:30 UTC");
        assert_eq!(
            texts(t0 - 6.0 * h, t0 + 12.0 * h, 3.0, 0),
            ["18:00", "03-09", "06:00", "12:00"],
            "midnight is its date"
        );
        assert_eq!(texts(t0, t0 + 90.0 * 1000.0, 3.0, 0), ["00:00:00", "00:00:30", "00:01:00", "00:01:30"]);
        assert_eq!(texts(t0, t0 + 21.0 * 24.0 * h, 3.0, 0), ["03-09", "03-16", "03-23", "03-30"], "weeks from Monday");
        assert_eq!(texts(t0, t0 + 100.0 * 24.0 * h, 3.0, 0), ["2026-04", "2026-05", "2026-06"]);
        assert_eq!(texts(t0, t0 + 1500.0 * 24.0 * h, 4.0, 0), ["2027", "2028", "2029", "2030"]);
        assert_eq!(texts(t0, t0, 4.0, 0), [] as [&str; 0]);
        assert!(texts(-1e300, 1e300, 4.0, 0).is_empty() && texts(0.0, 4e16, 4.0, 0).len() < 12);
        assert_eq!(time_text(t0 + 14.5 * h, 3600), "2026-03-09 15:30");
        let far = [Series::line("a", vec![(-1e300, 1.0), (f64::MAX, 2.0)])];
        plot(&far, &[], &Axis::time(""), &Axis::time(""), 300.0, 200.0);
    }
}
