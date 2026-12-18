use std::fs;
use std::io;
use std::path::PathBuf;

use eframe::egui::Pos2;
use serde::{Deserialize, Serialize};

use hub_core::catalog;

use crate::journal;
use crate::style::{Look, Theme};

/// Réglages du hub. `look` et `theme` sont aussi ceux qu'il applique aux widgets.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub look: Look,
    pub theme: Theme,
}

impl Config {
    /// Au premier lancement, le rendu est repris d'un widget installé : le hub affiche
    /// ce que les widgets montrent déjà, pas une valeur par défaut.
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        let config = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                journal::error("config illisible, valeurs par défaut", error);
                Self::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::from_widgets(),
            Err(error) => {
                journal::error("config non lue, valeurs par défaut", error);
                Self::default()
            }
        };
        config.sanitized()
    }

    fn from_widgets() -> Self {
        #[derive(Deserialize)]
        struct Appearance {
            look: Look,
            theme: Theme,
        }
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let found = catalog::builtin().into_iter().find_map(|entry| {
            let path = appdata
                .as_ref()?
                .join(entry.manifest.config_dir)
                .join("config.json");
            serde_json::from_str::<Appearance>(&fs::read_to_string(path).ok()?).ok()
        });
        match found {
            Some(appearance) => Self {
                look: appearance.look,
                theme: appearance.theme,
                ..Self::default()
            },
            None => Self::default(),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = path() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "APPDATA absent"));
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let staging = path.with_extension("json.tmp");
        fs::write(&staging, serde_json::to_string_pretty(self)?)?;
        fs::rename(staging, path)
    }

    pub fn position(&self) -> Option<Pos2> {
        Some(Pos2::new(self.x?, self.y?))
    }

    fn sanitized(mut self) -> Self {
        let on_screen =
            |v: Option<f32>| v.filter(|v| v.is_finite() && (-10_000.0..=20_000.0).contains(v));
        self.x = on_screen(self.x);
        self.y = on_screen(self.y);
        if self.x.is_none() || self.y.is_none() {
            self.x = None;
            self.y = None;
        }
        self
    }
}

fn path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("widget-hub")
            .join("config.json"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_known_position_is_dropped() {
        let config = Config {
            x: Some(120.0),
            y: None,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(config.position(), None);
    }

    #[test]
    fn appearance_is_read_by_name() {
        let config: Config =
            serde_json::from_str(r#"{ "look": "classic", "theme": "pink" }"#).unwrap();
        assert_eq!((config.look, config.theme), (Look::Classic, Theme::Pink));
    }
}
