//! Measures what the window costs: for each page, the frame after opening it, then one-second ticks (the app's
//! update, then the repaint of what changed), as on Windows, where the last frame is kept and only changed pixels
//! are drawn again. Each page runs a few rounds and keeps the fastest, so other programs on the PC count less.
//!
//! cargo run --release --example bench -- [look] [width] [height] [ticks per round]
//! The look is `default`, `terminal` or `scanlines`.

mod common;

use common::Rig;
use rig_meter::ui_bridge::PAGES;
use slint::platform::software_renderer::{PremultipliedRgbaColor, RepaintBufferType};
use std::time::{Duration, Instant};

const ROUNDS: u32 = 5;

#[derive(Default)]
struct Round {
    update: Duration,
    repaint: Duration,
    pixels: u64,
}

fn main() {
    let mut args = std::env::args().skip(1);
    let look = args.next().unwrap_or("default".into());
    let args: Vec<u32> = args.map(|arg| arg.parse().expect("numbers")).collect();
    let width = args.first().copied().unwrap_or(1280);
    let height = args.get(1).copied().unwrap_or(800);
    let ticks = args.get(2).copied().unwrap_or(60);

    // Start on the last page, so opening the first is measured too.
    let mut rig = Rig::new(
        PAGES.len() as i32 - 1,
        width,
        height,
        0,
        RepaintBufferType::ReusedBuffer,
    );
    rig.set_look(&look);
    // The window's own format on Windows is 32-bit.
    let mut buffer = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
    let mut draw = |rig: &Rig| {
        let start = Instant::now();
        let mut pixels = 0;
        rig.window.draw_if_needed(|renderer| {
            let region = renderer.render(&mut buffer, width as usize);
            pixels = region
                .iter()
                .map(|(_, size)| u64::from(size.width * size.height))
                .sum();
        });
        (start.elapsed(), pixels)
    };

    rig.tick();
    let (first, _) = draw(&rig);
    println!(
        "{look}, {width} × {height}, best of {ROUNDS} × {ticks} ticks; first frame {}",
        ms(first)
    );
    println!(
        "{:<18} {:>9} {:>9} {:>9} {:>8} {:>9}",
        "page", "open", "update", "repaint", "changed", "per tick"
    );
    for page in 0..PAGES.len() as i32 {
        rig.app.set_current_page(page);
        rig.app.invoke_page_changed();
        let (open, _) = draw(&rig);
        let rounds: Vec<Round> = (0..ROUNDS)
            .map(|_| {
                let mut round = Round::default();
                for _ in 0..ticks {
                    let start = Instant::now();
                    rig.tick();
                    round.update += start.elapsed();
                    let (time, pixels) = draw(&rig);
                    round.repaint += time;
                    round.pixels += pixels;
                }
                round
            })
            .collect();
        let best = rounds
            .iter()
            .min_by_key(|round| round.update + round.repaint)
            .unwrap();
        println!(
            "{:<18} {:>9} {:>9} {:>9} {:>7.1}% {:>9}",
            PAGES[page as usize],
            ms(open),
            ms(best.update / ticks),
            ms(best.repaint / ticks),
            best.pixels as f64 / f64::from(ticks) / f64::from(width * height) * 100.0,
            ms((best.update + best.repaint) / ticks)
        );
    }
}

fn ms(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1000.0)
}
