//! SVG path strings for Slint's `Path` element. Charts use a `slots` × 100 viewbox, newest value on the right.

use std::fmt::Write;

pub fn line_path(values: &[f64], slots: usize, max: f64) -> String {
    spaced_line_path(values, 1, slots, max)
}

/// A line for values that come every `step` slots (a ping every 5 seconds on a 1-second chart).
pub fn spaced_line_path(values: &[f64], step: usize, slots: usize, max: f64) -> String {
    let fit = (slots.saturating_sub(1) / step + 1).min(slots);
    let shown = &values[values.len().saturating_sub(fit)..];
    let mut path = String::with_capacity(shown.len() * 12);
    for (i, &value) in shown.iter().enumerate() {
        if i > 0 {
            path.push(' ');
        }
        let command = if i == 0 { 'M' } else { 'L' };
        let x = slots - 1 - (shown.len() - 1 - i) * step;
        let _ = write!(path, "{command}{x} {:.1}", y(value, max));
    }
    path
}

/// The line closed down to the bottom edge, for a filled area under it.
pub fn area_path(values: &[f64], slots: usize, max: f64) -> String {
    let line = line_path(values, slots, max);
    if line.is_empty() {
        return line;
    }
    let first_x = slots - values.len().min(slots);
    format!("{line} L{} 100 L{first_x} 100 Z", slots - 1)
}

/// The largest value, but at least `floor`, so a quiet chart doesn't blow noise up to full height.
pub fn scale(values: &[f64], floor: f64) -> f64 {
    values.iter().copied().fold(floor, f64::max)
}

fn y(value: f64, max: f64) -> f64 {
    if max <= 0.0 {
        return 100.0;
    }
    100.0 - (value / max).clamp(0.0, 1.0) * 100.0
}
