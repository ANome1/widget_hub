//! Barre de titre Windows aux couleurs du thème : sombre, puis teinte du fond sous
//! Windows 11. Sous Windows 10 l'attribut de couleur est ignoré, la barre reste sombre.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};

use crate::journal;

pub fn paint(window: &impl HasWindowHandle, background: egui::Color32) {
    let hwnd = match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as HWND,
        Ok(_) => return,
        Err(error) => {
            journal::error("fenêtre introuvable pour la barre de titre", error);
            return;
        }
    };
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, 1);
    set(hwnd, DWMWA_CAPTION_COLOR as u32, colorref(background));
    set(
        hwnd,
        DWMWA_TEXT_COLOR as u32,
        colorref(crate::style::TEXT.to_opaque()),
    );
}

/// COLORREF : 0x00BBGGRR.
fn colorref(color: egui::Color32) -> u32 {
    let [r, g, b, _] = color.to_array();
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
}

fn set(hwnd: HWND, attribute: u32, value: u32) {
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    // Windows 10 refuse la couleur de légende : pas une erreur à journaliser.
    if result < 0 && attribute != DWMWA_CAPTION_COLOR as u32 && attribute != DWMWA_TEXT_COLOR as u32
    {
        journal::error("attribut DWM refusé", format!("{attribute} -> {result:#x}"));
    }
}
