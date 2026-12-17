//! Config d'un widget (`%APPDATA%\<config_dir>\config.json`) lue et modifiée par le hub.
//! Le hub ne réécrit que les clés qu'il change : position, taille et le reste restent.

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeError {
    /// La config existe mais n'est pas un objet JSON : la réécrire perdrait les réglages.
    Unreadable(String),
}

impl std::fmt::Display for MergeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeError::Unreadable(detail) => {
                write!(
                    f,
                    "config du widget illisible, laissée telle quelle : {detail}"
                )
            }
        }
    }
}

/// Valeur à une clé pointée (`sections.today`), `None` si absente.
pub fn get<'a>(config: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(config, |node, part| node.get(part))
}

/// `existing` : contenu actuel du fichier, `None` s'il n'existe pas encore. Les clés
/// pointées créent les objets intermédiaires qui manquent.
pub fn merge(existing: Option<&str>, updates: &[(String, Value)]) -> Result<String, MergeError> {
    let mut config = match existing {
        None => Value::Object(Map::new()),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(value @ Value::Object(_)) => value,
            Ok(_) => return Err(MergeError::Unreadable("pas un objet JSON".into())),
            Err(error) => return Err(MergeError::Unreadable(error.to_string())),
        },
    };
    for (key, value) in updates {
        set(&mut config, key, value.clone())?;
    }
    serde_json::to_string_pretty(&config).map_err(|error| MergeError::Unreadable(error.to_string()))
}

fn set(config: &mut Value, key: &str, value: Value) -> Result<(), MergeError> {
    let mut parts = key.split('.').peekable();
    let mut node = config;
    while let Some(part) = parts.next() {
        let Value::Object(map) = node else {
            return Err(MergeError::Unreadable(format!(
                "{key} traverse une valeur qui n'est pas un objet"
            )));
        };
        if parts.peek().is_none() {
            map.insert(part.to_owned(), value);
            return Ok(());
        }
        node = map
            .entry(part.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn updates(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn other_settings_survive() {
        let before = r#"{ "x": -1200.0, "locked": true, "theme": "violet", "sections": { "today": false, "limits": true } }"#;
        let text = merge(
            Some(before),
            &updates(&[
                ("look", json!("classic")),
                ("theme", json!("amber")),
                ("sections.today", json!(true)),
            ]),
        )
        .unwrap();
        let after: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(after["x"], -1200.0);
        assert_eq!(after["locked"], true);
        assert_eq!(after["sections"], json!({ "today": true, "limits": true }));
        assert_eq!(after["look"], "classic");
        assert_eq!(after["theme"], "amber");
    }

    #[test]
    fn missing_config_gets_only_the_changed_keys() {
        let text = merge(
            None,
            &updates(&[
                ("look", json!("glass")),
                ("sections.sessions", json!(false)),
            ]),
        )
        .unwrap();
        let after: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            after,
            json!({ "look": "glass", "sections": { "sessions": false } })
        );
    }

    #[test]
    fn broken_config_is_not_overwritten() {
        let change = updates(&[("look", json!("glass"))]);
        assert!(merge(Some("{ \"x\": "), &change).is_err());
        assert!(merge(Some("[1, 2]"), &change).is_err());
        assert!(
            merge(
                Some(r#"{ "sections": 3 }"#),
                &updates(&[("sections.today", json!(true))])
            )
            .is_err()
        );
    }

    #[test]
    fn dotted_keys_read_nested_values() {
        let config = json!({ "sections": { "today": false }, "locked": true });
        assert_eq!(get(&config, "sections.today"), Some(&json!(false)));
        assert_eq!(get(&config, "locked"), Some(&json!(true)));
        assert_eq!(get(&config, "sections.missing"), None);
    }
}
