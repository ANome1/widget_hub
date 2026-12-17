//! Logos des widgets. Ceux des widgets connus sont dans l'exe, pour s'afficher hors
//! ligne et avant la première réponse de GitHub.

use eframe::egui::ColorImage;

use crate::style;

const CONTRIB: &[u8] = include_bytes!("../assets/logos/contrib-widget.png");
const CLAUDE_USAGE: &[u8] = include_bytes!("../assets/logos/claude-usage.png");

pub fn embedded(id: &str) -> Option<ColorImage> {
    let bytes = match id {
        "contrib-widget" => CONTRIB,
        "claude-usage" => CLAUDE_USAGE,
        _ => return None,
    };
    // Fichiers embarqués, vérifiés par le test ci-dessous.
    decode(bytes).ok()
}

/// PNG carré réduit à `LOGO_PIXELS` de côté.
pub fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    if image.width() != image.height() {
        return Err(format!(
            "{}×{} px, carré attendu",
            image.width(),
            image.height()
        ));
    }
    let side = style::LOGO_PIXELS.min(image.width()).max(1);
    let logo = image
        .resize_exact(side, side, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [side as usize, side as usize],
        logo.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_logos_decode() {
        for id in ["contrib-widget", "claude-usage"] {
            let logo = embedded(id).unwrap();
            assert_eq!(logo.resolution(), [style::LOGO_PIXELS as usize; 2]);
        }
    }
}
