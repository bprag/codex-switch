//! Run `cargo xtask icons` after editing assets/icons/*.svg. Run on macOS to also package the ICNS.
use anyhow::{Context, Result};
use resvg::{tiny_skia::*, usvg};
use std::{fs, path::Path};

const APP: &[u32] = &[
    16, 20, 24, 28, 30, 32, 36, 40, 42, 44, 48, 56, 60, 64, 72, 80, 96, 128, 256,
];
const TRAY: &[u32] = &[16, 20, 24, 28, 32, 36, 40, 48, 64];

fn source(name: &str, css: &str) -> Result<usvg::Tree> {
    let options = usvg::Options {
        style_sheet: Some(css.into()),
        ..Default::default()
    };
    Ok(usvg::Tree::from_data(&fs::read(name)?, &options)?)
}

fn png(size: u32, layers: &[(&usvg::Tree, f32)]) -> Result<Vec<u8>> {
    // Supersample small curves and average premultiplied pixels, avoiding dark fringes.
    let n = if size <= 256 { size * 4 } else { size };
    let mut bitmap = Pixmap::new(n, n).context("invalid image size")?;
    for &(tree, zoom) in layers {
        let scale = n as f32 * zoom / tree.size().width();
        let inset = n as f32 * (1. - zoom) / 2.;
        resvg::render(
            tree,
            Transform::from_row(scale, 0., 0., scale, inset, inset),
            &mut bitmap.as_mut(),
        );
    }
    while bitmap.width() > size {
        let half = bitmap.width() / 2;
        let mut smaller = Pixmap::new(half, half).unwrap();
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        smaller.draw_pixmap(
            0,
            0,
            bitmap.as_ref(),
            &paint,
            Transform::from_scale(0.5, 0.5),
            None,
        );
        bitmap = smaller;
    }
    Ok(bitmap.encode_png()?)
}

// Each directory entry points to one independent 32-bit PNG. Width 0 denotes 256.
fn ico(path: &str, sizes: &[u32], frame: impl Fn(u32) -> Result<Vec<u8>>) -> Result<()> {
    let mut dir = vec![0, 0, 1, 0];
    dir.extend((sizes.len() as u16).to_le_bytes());
    let mut data = Vec::new();
    for &size in sizes {
        let offset = 6 + 16 * sizes.len() + data.len();
        let bytes = frame(size)?;
        dir.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        dir.extend((bytes.len() as u32).to_le_bytes());
        dir.extend((offset as u32).to_le_bytes());
        data.extend(bytes);
    }
    dir.extend(data);
    Ok(fs::write(path, dir)?)
}

fn mac(tree: &usvg::Tree, small: &[(&usvg::Tree, f32)], compact: &usvg::Tree) -> Result<()> {
    let set = Path::new("../../target/AppIcon.iconset");
    fs::create_dir_all(set)?;
    for pt in [16, 32, 128, 256, 512] {
        for (factor, suffix) in [(1, ""), (2, "@2x")] {
            let size = pt * factor;
            let bytes = if pt == 16 {
                png(size, small)?
            } else {
                png(size, &[(tree, 1.)])?
            };
            fs::write(set.join(format!("icon_{pt}x{pt}{suffix}.png")), &bytes)?;
            if size == 1024 {
                fs::write("macos/AppIcon.png", bytes)?;
            }
        }
    }
    #[cfg(target_os = "macos")]
    super::run(
        std::process::Command::new("/usr/bin/iconutil")
            .args(["-c", "icns", "-o", "macos/AppIcon.icns"])
            .arg(set),
    )?;
    #[cfg(not(target_os = "macos"))]
    eprintln!("Generated target/AppIcon.iconset. Run on macOS to update AppIcon.icns.");
    fs::write(
        "macos/StatusTemplate.png",
        png(18, &[(compact, 16. / 18.)])?,
    )?;
    fs::write(
        "macos/StatusTemplate@2x.png",
        png(36, &[(compact, 16. / 18.)])?,
    )?;
    Ok(())
}

pub fn generate() -> Result<()> {
    std::env::set_current_dir(Path::new("assets/icons"))?;
    fs::create_dir_all("macos")?;
    fs::create_dir_all("windows")?;
    let app = source("orbit.svg", "")?;
    let ink = source("status.svg", "")?;
    let paper = source("status.svg", "#mark { fill: white; stroke: white }")?;
    // At 16 pt, widen the breaks around the two dots using the compact glyph.
    let tile = source("orbit.svg", "#mark { display: none }")?;
    let small = [(&tile, 1.09375), (&paper, 0.80)];
    mac(&app, &small, &ink)?;

    // Keep the white mark on its solid tile on both Windows shell themes.
    // Fill more of the square than on the macOS Dock grid.
    fs::write("windows/AppIcon.png", png(1024, &[(&app, 1.15)])?)?;
    ico("windows/AppIcon.ico", APP, |size| {
        if size <= 20 {
            png(size, &small)
        } else {
            png(size, &[(&app, 1.15)])
        }
    })?;
    ico("windows/TrayLight.ico", TRAY, |size| {
        png(size, &[(&ink, 1.)])
    })?;
    ico("windows/TrayDark.ico", TRAY, |size| {
        png(size, &[(&paper, 1.)])
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(path: &str) -> Vec<u8> {
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/icons")
                .join(path),
        )
        .unwrap()
    }

    fn image(data: &[u8], size: u32) -> Pixmap {
        let bitmap = Pixmap::decode_png(data).unwrap();
        assert_eq!((bitmap.width(), bitmap.height()), (size, size));
        assert_eq!(bitmap.pixel(0, 0).unwrap().alpha(), 0);
        assert!(bitmap.pixels().iter().any(|p| p.alpha() == 255));
        assert!(
            bitmap
                .pixels()
                .iter()
                .all(|p| p.red() == p.green() && p.green() == p.blue())
        );
        bitmap
    }

    #[test]
    fn status_templates_have_black_ink_and_a_clear_center() {
        for (file, n) in [
            ("macos/StatusTemplate.png", 18),
            ("macos/StatusTemplate@2x.png", 36),
        ] {
            let bitmap = image(&asset(file), n);
            assert!(
                bitmap
                    .pixels()
                    .iter()
                    .all(|p| (p.red(), p.green(), p.blue()) == (0, 0, 0))
            );
            assert_eq!(bitmap.pixel(n / 2, n / 2).unwrap().alpha(), 255);
        }
    }

    #[test]
    fn all_windows_frames_decode_at_the_declared_sizes() {
        for (file, sizes) in [
            ("windows/AppIcon.ico", APP),
            ("windows/TrayLight.ico", TRAY),
            ("windows/TrayDark.ico", TRAY),
        ] {
            let data = asset(file);
            assert_eq!(&data[..6], &[0, 0, 1, 0, sizes.len() as u8, 0]);
            for (entry, &size) in data[6..].chunks_exact(16).zip(sizes) {
                assert_eq!(&entry[..8], &[size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
                let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
                let at = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
                let frame = image(&data[at..at + len], size);
                if file.contains("Tray") {
                    let dot = frame.pixel(size * 127 / 160, size * 17 / 64).unwrap();
                    assert_eq!(dot.alpha(), 255);
                    assert_eq!(dot.red() > 128, file.contains("Dark"));
                    assert_eq!(frame.pixel(size / 2, size / 2).unwrap().alpha(), 255);
                }
            }
        }
    }
}
