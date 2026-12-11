//! Renders one page offscreen with made-up readings and saves a few frames, a second apart, as BMP files: for
//! checking a layout at any window size without a screen.
//!
//! cargo run --example snapshot -- <page number> <width> <height> <output folder> [start second] [look]
//! e.g. `-- 4 1920 1040 C:\shots` writes power-0.bmp, power-1.bmp and power-2.bmp. The made-up readings follow
//! waves; another start second shows other values. The look is `default`, `terminal` or `scanlines`.

mod common;

use common::Rig;
use rig_meter::ui_bridge::PAGES;
use slint::Rgb8Pixel;
use slint::platform::software_renderer::RepaintBufferType;
use std::path::{Path, PathBuf};

const FRAMES: i64 = 3;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (page, width, height, folder) = match args.as_slice() {
        [page, width, height, folder, ..] if args.len() <= 6 => (page, width, height, folder),
        _ => {
            return Err(
                "usage: snapshot <page> <width> <height> <output folder> [start second] [look]"
                    .into(),
            );
        }
    };
    let start = args.get(4).map_or("0", String::as_str);
    let look = args.get(5).map_or("default", String::as_str);
    let start: i64 = start.parse()?;
    let (page, width, height): (i32, u32, u32) = (page.parse()?, width.parse()?, height.parse()?);
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder)?;

    let mut rig = Rig::new(page, width, height, start, RepaintBufferType::NewBuffer);
    rig.set_look(look);
    let name = PAGES[page as usize].to_lowercase().replace([' ', '&'], "");
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    for frame in 0..FRAMES {
        rig.tick();
        rig.window.request_redraw();
        rig.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
        let path = folder.join(format!("{name}-{frame}.bmp"));
        save_bmp(&path, &buffer, width, height)?;
        println!("{}", path.display());
    }
    Ok(())
}

/// 24-bit BMP: rows bottom-up, BGR, each row padded to 4 bytes.
fn save_bmp(path: &Path, pixels: &[Rgb8Pixel], width: u32, height: u32) -> std::io::Result<()> {
    let row_size = (width * 3).div_ceil(4) * 4;
    let image_size = row_size * height;
    let mut bytes = Vec::with_capacity(54 + image_size as usize);
    bytes.extend(b"BM");
    bytes.extend((54 + image_size).to_le_bytes());
    bytes.extend([0u8; 4]);
    bytes.extend(54u32.to_le_bytes());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(24u16.to_le_bytes());
    bytes.extend([0u8; 24]);
    for row in pixels.chunks(width as usize).rev() {
        for pixel in row {
            bytes.extend([pixel.b, pixel.g, pixel.r]);
        }
        bytes.resize(bytes.len() + (row_size - width * 3) as usize, 0);
    }
    std::fs::write(path, bytes)
}
