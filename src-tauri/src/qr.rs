use base64::Engine;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, GrayImage, ImageEncoder, Luma};
use qrcode::{Color, EcLevel, QrCode};
use serde::Serialize;
use url::Url;

use crate::security::is_allowed_content_navigation;

const QUIET_ZONE_MODULES: usize = 4;
const TARGET_IMAGE_PX: usize = 384;
const MAX_QR_URL_BYTES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrDialogState {
    pub url: String,
    pub png_data_url: String,
    pub originating_tab_id: u64,
}

#[derive(Debug, Clone)]
pub struct GeneratedQr {
    pub url: String,
    pub png_bytes: Vec<u8>,
    pub png_data_url: String,
}

pub fn generate_qr_for_url(url: &Url) -> Result<GeneratedQr, String> {
    if !is_allowed_content_navigation(url) {
        return Err("QR code generation is only supported for HTTP and HTTPS links.".to_string());
    }
    let url_str = url.as_str();
    if url_str.is_empty() || url_str.len() > MAX_QR_URL_BYTES {
        return Err("Link URL is too long to encode as a QR code.".to_string());
    }

    let code = QrCode::with_error_correction_level(url_str.as_bytes(), EcLevel::M)
        .or_else(|_| QrCode::with_error_correction_level(url_str.as_bytes(), EcLevel::L))
        .map_err(|err| format!("failed to generate QR code: {err}"))?;

    let modules = code.width();
    let total_modules = modules + QUIET_ZONE_MODULES * 2;
    let scale = (TARGET_IMAGE_PX / total_modules).clamp(4, 12);
    let img_size = (total_modules * scale) as u32;

    let mut image = GrayImage::from_pixel(img_size, img_size, Luma([255u8]));
    let colors = code.to_colors();

    for row in 0..modules {
        for col in 0..modules {
            if colors[row * modules + col] == Color::Dark {
                let x0 = ((col + QUIET_ZONE_MODULES) * scale) as u32;
                let y0 = ((row + QUIET_ZONE_MODULES) * scale) as u32;
                for dy in 0..scale as u32 {
                    for dx in 0..scale as u32 {
                        image.put_pixel(x0 + dx, y0 + dy, Luma([0u8]));
                    }
                }
            }
        }
    }

    let mut png_bytes = Vec::new();
    PngEncoder::new(&mut png_bytes)
        .write_image(&image, img_size, img_size, ExtendedColorType::L8)
        .map_err(|err| format!("failed to encode QR PNG: {err}"))?;

    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    let png_data_url = format!("data:image/png;base64,{b64}");

    Ok(GeneratedQr {
        url: url_str.to_string(),
        png_bytes,
        png_data_url,
    })
}

pub fn suggested_qr_filename(url: &str) -> String {
    let host_slug: String = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    let trimmed = host_slug.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "nimble-qr.png".to_string()
    } else {
        format!("nimble-qr-{trimmed}.png")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;

    #[test]
    fn generates_valid_local_png_and_data_url_for_http_and_https() {
        let url = Url::parse("https://example.com/docs?item=42#top").unwrap();
        let qr = generate_qr_for_url(&url).expect("qr should generate");
        assert_eq!(qr.url, "https://example.com/docs?item=42#top");
        assert!(qr.png_data_url.starts_with("data:image/png;base64,"));
        assert_eq!(
            image::guess_format(&qr.png_bytes).ok(),
            Some(ImageFormat::Png)
        );
        let decoded = image::load_from_memory_with_format(&qr.png_bytes, ImageFormat::Png)
            .expect("qr png decodes cleanly");
        assert_eq!(decoded.width(), decoded.height());
        assert!(decoded.width() >= 140);
    }

    #[test]
    fn rejects_disallowed_or_oversized_urls() {
        assert!(generate_qr_for_url(&Url::parse("file:///etc/passwd").unwrap()).is_err());
        assert!(generate_qr_for_url(&Url::parse("tauri://localhost/index.html").unwrap()).is_err());
        let huge = format!("https://example.com/{}", "a".repeat(MAX_QR_URL_BYTES + 10));
        assert!(generate_qr_for_url(&Url::parse(&huge).unwrap()).is_err());
    }

    #[test]
    fn produces_safe_suggested_filenames() {
        assert_eq!(
            suggested_qr_filename("https://Example.COM:8443/path"),
            "nimble-qr-example.com.png"
        );
        assert_eq!(
            suggested_qr_filename("http://127.0.0.1:5173/dev"),
            "nimble-qr-127.0.0.1.png"
        );
        assert_eq!(suggested_qr_filename("not a url"), "nimble-qr.png");
    }
}
