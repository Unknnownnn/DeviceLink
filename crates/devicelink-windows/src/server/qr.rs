use std::path::PathBuf;

use devicelink_core::paths::qr_path;
use devicelink_core::PairingPayload;

pub fn generate(fingerprint: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let payload = PairingPayload::build_default(fingerprint);
    let code = qrcode::QrCode::new(payload.to_compact_json().as_bytes())?;
    let colors = code.to_colors();
    let modules = code.width() as u32;
    let scale = 8u32;
    let margin = 4 * scale;
    let dimension = modules * scale + margin * 2;
    let mut image = image::GrayImage::from_pixel(dimension, dimension, image::Luma([255u8]));
    for y in 0..modules {
        for x in 0..modules {
            if colors[(y * modules + x) as usize] == qrcode::Color::Dark {
                for py in 0..scale {
                    for px in 0..scale {
                        let ix = margin + x * scale + px;
                        let iy = margin + y * scale + py;
                        image.put_pixel(ix, iy, image::Luma([0u8]));
                    }
                }
            }
        }
    }
    let path = qr_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image.save(&path)?;
    log::info!("[QR] Pairing code written to {}", path.display());
    Ok(path)
}
