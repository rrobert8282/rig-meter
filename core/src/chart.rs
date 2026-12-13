//! SVG path strings for Slint's `Path` element. Charts use a `slots` × `HEIGHT` viewbox, newest value on the right.
//! A `NaN` value is a gap (no data, e.g. the PC was off): lines break there and areas are drawn in pieces.
//! Paths are built every second and Slint parses them on every repaint, so they hold whole numbers only.

use std::fmt::Write;

/// Steps of 0.1 % of a chart's height. `ui/widgets.slint` uses the same viewbox.
pub const HEIGHT: u32 = 1000;

pub fn line_path(values: &[f64], slots: usize, max: f64) -> String {
    spaced_line_path(values, 1, slots, max)
}

/// A line for values that come every `step` slots (a ping every 5 seconds on a 1-second chart).
pub fn spaced_line_path(values: &[f64], step: usize, slots: usize, max: f64) -> String {
    let mut path = String::new();
    for run in runs(values, step, slots) {
        push_run(&mut path, &run, max);
    }
    path
}

/// The line closed down to the bottom edge, for a filled area under it.
pub fn area_path(values: &[f64], slots: usize, max: f64) -> String {
    let mut path = String::new();
    for run in runs(values, 1, slots) {
        push_run(&mut path, &run, max);
        let (first_x, last_x) = (run[0].0, run[run.len() - 1].0);
        let _ = write!(path, " L{last_x} {HEIGHT} L{first_x} {HEIGHT} Z");
    }
    path
}

fn push_run(path: &mut String, run: &[(usize, f64)], max: f64) {
    path.reserve(run.len() * 9);
    for (i, &(x, value)) in run.iter().enumerate() {
        if !path.is_empty() {
            path.push(' ');
        }
        path.push(if i == 0 { 'M' } else { 'L' });
        push_number(path, x as u32);
        path.push(' ');
        push_number(path, y(value, max));
    }
}

/// `write!` without the formatting machinery, for the ~1,200 numbers of a chart: half the time.
fn push_number(path: &mut String, mut number: u32) {
    let mut digits = [0u8; 10];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            break;
        }
    }
    path.push_str(std::str::from_utf8(&digits[start..]).expect("ASCII digits"));
}

/// The values that fit, as (x, value) points placed from the right edge, split where a value is `NaN`.
fn runs(values: &[f64], step: usize, slots: usize) -> Vec<Vec<(usize, f64)>> {
    let fit = (slots.saturating_sub(1) / step + 1).min(slots);
    let shown = &values[values.len().saturating_sub(fit)..];
    let mut runs: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut in_gap = true;
    for (i, &value) in shown.iter().enumerate() {
        if value.is_nan() {
            in_gap = true;
            continue;
        }
        let x = slots - 1 - (shown.len() - 1 - i) * step;
        if in_gap {
            runs.push(Vec::new());
            in_gap = false;
        }
        if let Some(run) = runs.last_mut() {
            run.push((x, value));
        }
    }
    // A lone point between gaps has no length to draw: widen it to a dash one slot long.
    for run in runs.iter_mut().filter(|run| run.len() == 1 && slots > 1) {
        let (x, value) = run[0];
        if x + 1 < slots {
            run.push((x + 1, value));
        } else {
            run.insert(0, (x - 1, value));
        }
    }
    runs
}

/// The largest value, but at least `floor`, so a quiet chart doesn't blow noise up to full height.
pub fn scale(values: &[f64], floor: f64) -> f64 {
    values.iter().copied().fold(floor, f64::max)
}

fn y(value: f64, max: f64) -> u32 {
    if max <= 0.0 {
        return HEIGHT;
    }
    HEIGHT - ((value / max).clamp(0.0, 1.0) * f64::from(HEIGHT)).round() as u32
}

/// Averages `(ts, value)` points into `slots` equal slices of `from..to`, oldest first. A slice without points
/// (the PC was off) is `NaN`, a gap.
pub fn resample(points: &[(i64, f64)], from: i64, to: i64, slots: usize) -> Vec<f64> {
    if slots == 0 {
        return Vec::new();
    }
    let mut sums = vec![(0.0, 0u32); slots];
    let span = (to - from).max(1) as f64;
    for &(ts, value) in points.iter().filter(|&&(ts, _)| ts >= from && ts < to) {
        let slot = (((ts - from) as f64 / span) * slots as f64) as usize;
        let (sum, count) = &mut sums[slot.min(slots - 1)];
        *sum += value;
        *count += 1;
    }
    sums.into_iter()
        .map(|(sum, count)| {
            if count > 0 {
                sum / f64::from(count)
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// How much of each of `slots` equal slices of `from..to` the spans cover, 0 to 1, oldest first. Overlapping spans
/// add up to 1 at most.
pub fn coverage(spans: &[(i64, i64)], from: i64, to: i64, slots: usize) -> Vec<f64> {
    let mut covered = vec![0.0; slots];
    let slots_per_second = slots as f64 / (to - from).max(1) as f64;
    for &(start, end) in spans {
        let [start, end] =
            [start, end].map(|ts| ((ts - from) as f64 * slots_per_second).clamp(0.0, slots as f64));
        let (first, last) = (start as usize, end.ceil() as usize);
        for (slot, total) in covered.iter_mut().enumerate().take(last).skip(first) {
            let share = end.min(slot as f64 + 1.0) - start.max(slot as f64);
            *total = f64::min(*total + share, 1.0);
        }
    }
    covered
}

/// Values from 0 to 1 as bands behind a chart; nothing when they're all 0.
pub fn marks_path(values: &[f64], slots: usize) -> String {
    if values.iter().any(|&value| value > 0.0) {
        area_path(values, slots, 1.0)
    } else {
        String::new()
    }
}

/// A full-height band, 3 slots wide, marking a moment.
pub fn marker_path(slot: usize) -> String {
    let right = slot + 3;
    format!("M{slot} 0 L{right} 0 L{right} {HEIGHT} L{slot} {HEIGHT} Z")
}
