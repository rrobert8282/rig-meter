//! Numbers as the UI shows them.

/// 999 → "999", 1000 → "1.0k", 1_200_000 → "1.2M".
pub fn short(value: f64) -> String {
    const UNITS: [&str; 4] = ["", "k", "M", "B"];
    let (value, unit) = scaled(value, 1000.0, UNITS.len());
    if unit == 0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}{}", UNITS[unit])
    }
}

/// 1023 → "1023 B", 1024 → "1.0 KB", 3 GiB → "3.0 GB". Binary units, as Windows shows them.
pub fn bytes(value: f64) -> String {
    let value = without_negative_zero(value);
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (value, unit) = scaled(value, 1024.0, UNITS.len());
    if unit == 0 {
        format!("{value:.0} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn percent(value: f64) -> String {
    format!("{value:.0}%")
}

/// Megabits per second; below 1 Mbit/s in kbit/s so an idle line still says something.
pub fn mbit(value: f64) -> String {
    if value < 1.0 {
        format!("{:.0} kbit/s", value * 1000.0)
    } else {
        format!("{value:.1} Mbit/s")
    }
}

/// Milliseconds: one decimal below 10 ms, where a LAN ping lives.
pub fn ms(value: f64) -> String {
    if value < 10.0 {
        format!("{value:.1} ms")
    } else {
        format!("{value:.0} ms")
    }
}

pub fn megabytes_per_s(value: f64) -> String {
    format!("{value:.1} MB/s")
}

pub fn celsius(value: f64) -> String {
    format!("{value:.0} °C")
}

pub fn watts(value: f64) -> String {
    format!("{value:.0} W")
}

/// 855 → "855 MHz", 4406 → "4.41 GHz".
pub fn clock(mhz: f64) -> String {
    if mhz >= 1000.0 {
        format!("{:.2} GHz", mhz / 1000.0)
    } else {
        format!("{mhz:.0} MHz")
    }
}

pub fn rpm(value: f64) -> String {
    format!("{value:.0} RPM")
}

/// Small amounts get more decimals: 0.042 → "0.042 kWh", 1.5 → "1.50 kWh", 31.2 → "31.2 kWh".
pub fn kwh(value: f64) -> String {
    let value = without_negative_zero(value);
    if value < 1.0 {
        format!("{value:.3} kWh")
    } else if value < 10.0 {
        format!("{value:.2} kWh")
    } else {
        format!("{value:.1} kWh")
    }
}

/// The currency is only a label: 1.5 and "EUR" → "1.50 EUR".
pub fn money(value: f64, currency: &str) -> String {
    let value = without_negative_zero(value);
    format!("{value:.2} {currency}")
}

/// 59 → "0m", 3_660 → "1h 1m", 90_000 → "1d 1h".
pub fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3_600,
        seconds % 3_600 / 60,
    );
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// Divides by `base` until the value, as it will be displayed, is below `base`: 999,960 shows as "1.0M",
/// not "1000.0k".
fn scaled(mut value: f64, base: f64, units: usize) -> (f64, usize) {
    let mut unit = 0;
    while unit + 1 < units && displayed(value, unit) >= base {
        value /= base;
        unit += 1;
    }
    (value, unit)
}

/// Unit 0 shows whole numbers, the others one decimal.
fn displayed(value: f64, unit: usize) -> f64 {
    if unit == 0 {
        value.round()
    } else {
        (value * 10.0).round() / 10.0
    }
}

/// Summing no floats gives -0.0, which would print as "-0.000".
fn without_negative_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}
