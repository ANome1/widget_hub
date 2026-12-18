//! Palette et mesures, reprises des widgets (Contributions, Claude Usage) pour que le
//! hub se lise comme un membre de la même famille.

use egui::{Color32, Vec2};
use serde::{Deserialize, Serialize};

pub const WINDOW_SIZE: Vec2 = Vec2::new(520.0, 640.0);
pub const MIN_WINDOW_SIZE: Vec2 = Vec2::new(420.0, 320.0);

pub const PADDING: Vec2 = Vec2::new(24.0, 22.0);

/// Progression d'un téléchargement : 10 cases de 10 %, comme les barres de Claude Usage.
pub const CELLS: usize = 10;
pub const CELL: f32 = 10.0;
pub const CELL_GAP: f32 = 3.0;
pub const CELL_RADIUS: f32 = 3.0;

/// Logo d'un widget dans sa ligne, en points.
pub const LOGO_SIZE: f32 = 56.0;
/// Cartes du catalogue : deux colonnes dès que chacune a cette largeur.
pub const CARD_MIN_WIDTH: f32 = 190.0;
pub const CARD_HEIGHT: f32 = 214.0;
pub const CARD_RADIUS: u8 = 14;
pub const CARD_LOGO: f32 = 44.0;
/// Les logos sont réduits à ce côté en pixels (2× pour les écrans à 200 %).
pub const LOGO_PIXELS: u32 = 112;

/// Liseré des pastilles et interrupteurs.
pub const RIM: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);
/// Corail des erreurs : reste le même quel que soit le thème.
pub const ALERT: Color32 = Color32::from_rgb(255, 122, 122);

const PANEL_ALPHA: u8 = 107;
const WINDOW_BASE: u8 = 12;
const CELL_EMPTY_ALPHA: u8 = 20;
const CELL_HOVER_ALPHA: u8 = 44;
const CELL_FULL_ALPHA: u8 = 200;

/// Rendu du panneau, comme dans contrib-widget (branche sandbox/liquid-glass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Classic,
    #[default]
    Glass,
}

impl Look {
    pub const ALL: [Look; 2] = [Look::Classic, Look::Glass];

    pub fn key(self) -> &'static str {
        match self {
            Look::Classic => "classic",
            Look::Glass => "glass",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Look::Classic => "Classique",
            Look::Glass => "Verre liquide",
        }
    }
}

/// Mêmes six thèmes que contrib-widget, pour que les deux widgets s'accordent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Violet,
    Blue,
    Green,
    Pink,
    Amber,
    Graphite,
}

struct Palette {
    panel: [u8; 3],
    cell: [u8; 3],
    accent: [u8; 3],
}

impl Theme {
    pub const ALL: [Theme; 6] = [
        Theme::Violet,
        Theme::Blue,
        Theme::Green,
        Theme::Pink,
        Theme::Amber,
        Theme::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Violet => "Violet",
            Theme::Blue => "Bleu nuit",
            Theme::Green => "Vert",
            Theme::Pink => "Rose",
            Theme::Amber => "Ambre",
            Theme::Graphite => "Graphite",
        }
    }

    fn palette(self) -> Palette {
        let (panel, cell, accent) = match self {
            Theme::Violet => ([19, 12, 69], [255, 255, 255], [255, 122, 122]),
            Theme::Blue => ([8, 24, 70], [175, 212, 255], [255, 196, 102]),
            Theme::Green => ([6, 40, 24], [110, 230, 150], [255, 122, 122]),
            Theme::Pink => ([62, 12, 42], [255, 178, 214], [255, 228, 140]),
            Theme::Amber => ([56, 32, 6], [255, 204, 120], [130, 200, 255]),
            Theme::Graphite => ([22, 22, 26], [235, 235, 240], [255, 122, 122]),
        };
        Palette {
            panel,
            cell,
            accent,
        }
    }

    /// Fond opaque de la fenêtre : le panneau translucide des widgets tel qu'il rend
    /// posé sur un fond sombre.
    pub fn window(self) -> Color32 {
        let [r, g, b] = self.palette().panel;
        let over = |c: u8| {
            ((c as u16 * PANEL_ALPHA as u16 + WINDOW_BASE as u16 * (255 - PANEL_ALPHA as u16))
                / 255) as u8
        };
        Color32::from_rgb(over(r), over(g), over(b))
    }

    pub fn panel(self) -> Color32 {
        let [r, g, b] = self.palette().panel;
        Color32::from_rgba_unmultiplied(r, g, b, PANEL_ALPHA)
    }

    fn cell_alpha(self, alpha: u8) -> Color32 {
        let [r, g, b] = self.palette().cell;
        Color32::from_rgba_unmultiplied(r, g, b, alpha)
    }

    pub fn cell_empty(self) -> Color32 {
        self.cell_alpha(CELL_EMPTY_ALPHA)
    }

    /// Survol d'un bouton secondaire et choix courant d'un sélecteur.
    pub fn cell_hover(self) -> Color32 {
        self.cell_alpha(CELL_HOVER_ALPHA)
    }

    pub fn cell_full(self) -> Color32 {
        self.cell_alpha(CELL_FULL_ALPHA)
    }

    /// Couleur de la case « aujourd'hui » dans Contributions : ici, ce qui attend une
    /// action (mise à jour disponible) et l'élément choisi.
    pub fn accent(self) -> Color32 {
        let [r, g, b] = self.palette().accent;
        Color32::from_rgb(r, g, b)
    }

    /// Case de progression selon la part de ses 10 % déjà faite (0 à 1).
    pub fn meter_cell(self, fill: f32) -> Color32 {
        if fill <= 0.0 {
            return self.cell_empty();
        }
        lerp(self.cell_empty(), self.cell_full(), fill.min(1.0))
    }

    /// Nom tel que les widgets l'écrivent dans leur config.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Violet => "violet",
            Theme::Blue => "blue",
            Theme::Green => "green",
            Theme::Pink => "pink",
            Theme::Amber => "amber",
            Theme::Graphite => "graphite",
        }
    }

    /// Pastille du thème dans le sélecteur : la teinte du panneau, éclaircie pour rester
    /// lisible à 18 px sur un panneau de la même couleur.
    pub fn swatch(self) -> Color32 {
        let [r, g, b] = self.palette().panel.map(|c| (c as u16 * 3).min(255) as u8);
        Color32::from_rgb(r, g, b)
    }
}

pub const TEXT: Color32 = Color32::from_rgba_premultiplied(230, 230, 230, 230);
pub const TEXT_DIM: Color32 = Color32::from_rgba_premultiplied(150, 150, 150, 150);
pub const TEXT_FAINT: Color32 = Color32::from_rgba_premultiplied(95, 95, 95, 95);
pub const RULE: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);

/// Tailles de police, en points.
pub const LABEL_SIZE: f32 = 10.5;
pub const LABEL_SPACING: f32 = 2.6;
pub const BODY_SIZE: f32 = 13.0;
pub const SMALL_SIZE: f32 = 11.0;
pub const NAME_SIZE: f32 = 16.0;

fn lerp(from: Color32, to: Color32, t: f32) -> Color32 {
    let [r0, g0, b0, a0] = from.to_array();
    let [r1, g1, b1, a1] = to.to_array();
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(r0, r1), mix(g0, g1), mix(b0, b1), mix(a0, a1))
}

/// Part (0 à 1) de la case `index` remplie pour un taux `percent`.
pub fn cell_fill(percent: f32, index: usize) -> f32 {
    let per_cell = 100.0 / CELLS as f32;
    ((percent - index as f32 * per_cell) / per_cell).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_fill_in_tenths() {
        assert_eq!(cell_fill(42.0, 0), 1.0);
        assert!((cell_fill(42.0, 4) - 0.2).abs() < 1e-5);
        assert_eq!(cell_fill(42.0, 5), 0.0);
        assert_eq!(cell_fill(100.0, 9), 1.0);
    }

    #[test]
    fn keys_match_what_the_widgets_read() {
        for theme in Theme::ALL {
            let json = serde_json::to_string(&theme).unwrap();
            assert_eq!(json, format!("\"{}\"", theme.key()));
        }
        for look in Look::ALL {
            let json = serde_json::to_string(&look).unwrap();
            assert_eq!(json, format!("\"{}\"", look.key()));
        }
    }
}
