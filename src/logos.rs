//! Logos des widgets, lus depuis le champ `logo` de leur `widget.json`. Aucun logo n'est
//! intégré au hub tant que les nouveaux logos ne sont pas validés.

use eframe::egui::ColorImage;

use crate::style;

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
