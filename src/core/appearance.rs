//! Thème partagé : le hub écrit `look` et `theme` dans la config d'un widget sans toucher
//! au reste (position, taille, blocs affichés).

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeError {
    /// La config existe mais n'est pas un objet JSON : la réécrire perdrait les réglages.
    Unreadable(String),
}

impl std::fmt::Display for MergeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeError::Unreadable(detail) => write!(
                f,
                "config du widget illisible, laissée telle quelle : {detail}"
            ),
        }
    }
}

/// `existing` : contenu actuel du fichier, `None` s'il n'existe pas encore.
/// `look` et `theme` : noms tels que les widgets les lisent (`glass`, `violet`…).
pub fn merge(existing: Option<&str>, look: &str, theme: &str) -> Result<String, MergeError> {
    let mut config = match existing {
        None => Map::new(),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            Ok(other) => {
                return Err(MergeError::Unreadable(format!(
                    "{} au lieu d'un objet",
                    kind(&other)
                )));
            }
            Err(error) => return Err(MergeError::Unreadable(error.to_string())),
        },
    };
    config.insert("look".into(), Value::String(look.into()));
    config.insert("theme".into(), Value::String(theme.into()));
    serde_json::to_string_pretty(&Value::Object(config))
        .map_err(|error| MergeError::Unreadable(error.to_string()))
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "booléen",
        Value::Number(_) => "nombre",
        Value::String(_) => "texte",
        Value::Array(_) => "liste",
        Value::Object(_) => "objet",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_settings_survive() {
        let before = r#"{ "x": -1200.0, "y": 300.0, "locked": true, "theme": "violet", "sections": { "today": false } }"#;
        let after: Value =
            serde_json::from_str(&merge(Some(before), "classic", "amber").unwrap()).unwrap();
        assert_eq!(after["x"], -1200.0);
        assert_eq!(after["locked"], true);
        assert_eq!(after["sections"]["today"], false);
        assert_eq!(after["look"], "classic");
        assert_eq!(after["theme"], "amber");
    }

    #[test]
    fn missing_config_gets_only_the_appearance() {
        let after: Value = serde_json::from_str(&merge(None, "glass", "green").unwrap()).unwrap();
        assert_eq!(
            after,
            serde_json::json!({ "look": "glass", "theme": "green" })
        );
    }

    #[test]
    fn broken_config_is_not_overwritten() {
        assert!(merge(Some("{ \"x\": "), "glass", "green").is_err());
        assert!(merge(Some("[1, 2]"), "glass", "green").is_err());
    }
}
