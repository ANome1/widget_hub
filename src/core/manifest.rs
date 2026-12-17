//! `widget.json`, joint à chaque release : ce que le hub doit savoir pour piloter un
//! widget. Le fichier vient d'Internet : chaque champ qui finit dans un chemin, une clé
//! de registre ou une ligne de commande est vérifié avant usage.

use serde::Deserialize;

pub const FILE_NAME: &str = "widget.json";
const SCHEMA: u32 = 1;
const MAX_TEXT: usize = 160;

type Check = fn(&str) -> bool;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub summary: String,
    pub exe: String,
    /// GUID Inno Setup avec ses accolades : l'installation se lit sous
    /// `HKCU\…\Uninstall\{app_id}_is1`.
    pub app_id: String,
    pub run_value: String,
    pub config_dir: String,
    /// Nom de l'asset installeur, `{version}` remplacé par la version du tag.
    pub installer: String,
    /// Logo PNG carré, fond transparent, chemin dans le dépôt lu au tag de la release.
    /// Sans lui, le hub montre le logo qu'il embarque pour les widgets connus.
    pub logo: Option<String>,
    /// Réglages propres au widget, en plus du rendu (`look`, `theme`) que tous partagent.
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// Un interrupteur du hub, lu et écrit à `key` dans la config du widget.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Setting {
    /// Clé pointée dans `config.json`, comme `sections.today`.
    pub key: String,
    pub label: String,
    /// Valeur quand la config du widget n'a pas encore la clé.
    pub default: bool,
}

const MAX_SETTINGS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Json(String),
    Schema(u32),
    Field { field: &'static str, value: String },
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Json(detail) => write!(f, "{} illisible : {detail}", FILE_NAME),
            ManifestError::Schema(found) => {
                write!(
                    f,
                    "{} version {found}, le hub lit la version {SCHEMA}",
                    FILE_NAME
                )
            }
            ManifestError::Field { field, value } => {
                write!(f, "{} : champ {field} refusé ({value:?})", FILE_NAME)
            }
        }
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let manifest: Manifest =
            serde_json::from_str(text).map_err(|error| ManifestError::Json(error.to_string()))?;
        manifest.validated()
    }

    pub fn validated(self) -> Result<Self, ManifestError> {
        if self.schema != SCHEMA {
            return Err(ManifestError::Schema(self.schema));
        }
        let refuse = |field: &'static str, value: &str| ManifestError::Field {
            field,
            value: value.chars().take(MAX_TEXT).collect(),
        };
        let checks: [(&'static str, &str, Check); 8] = [
            ("id", &self.id, is_slug),
            ("name", &self.name, is_display_text),
            ("summary", &self.summary, is_display_text),
            ("exe", &self.exe, |v| is_file_name(v) && v.ends_with(".exe")),
            ("app_id", &self.app_id, is_braced_guid),
            ("run_value", &self.run_value, is_slug),
            ("config_dir", &self.config_dir, is_file_name),
            ("installer", &self.installer, |v| {
                is_file_name(v) && v.ends_with(".exe")
            }),
        ];
        for (field, value, valid) in checks {
            if !valid(value) {
                return Err(refuse(field, value));
            }
        }
        if self.settings.len() > MAX_SETTINGS {
            return Err(refuse(
                "settings",
                &format!("{} réglages", self.settings.len()),
            ));
        }
        for setting in &self.settings {
            // `look` et `theme` sont gérés par le hub pour tous les widgets.
            if !is_setting_key(&setting.key) || matches!(setting.key.as_str(), "look" | "theme") {
                return Err(refuse("settings.key", &setting.key));
            }
            if !is_display_text(&setting.label) {
                return Err(refuse("settings.label", &setting.label));
            }
        }
        if let Some(path) = &self.logo
            && (!is_repo_path(path) || !path.ends_with(".png"))
        {
            return Err(refuse("logo", path));
        }
        Ok(self)
    }

    pub fn installer_for(&self, version: &str) -> String {
        self.installer.replace("{version}", version)
    }
}

fn is_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn is_display_text(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= MAX_TEXT
        && !value.contains(char::is_control)
}

/// Un nom de fichier seul : ni dossier, ni `..`, ni caractère interdit par Windows.
fn is_file_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value != "."
        && value != ".."
        && !value.ends_with('.')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '{' | '}'))
}

fn is_braced_guid(value: &str) -> bool {
    let Some(inner) = value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|g| g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `locked`, `sections.today` : trois niveaux au plus, minuscules et `_`.
fn is_setting_key(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() <= 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 32
                && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        })
}

/// Chemin relatif dans le dépôt, sans remontée.
fn is_repo_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && !value.starts_with('/')
        && value.split('/').all(|part| {
            !part.is_empty()
                && part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_USAGE: &str = r#"{
        "schema": 1,
        "id": "claude-usage",
        "name": "Claude Usage",
        "summary": "Limites 5 h et 7 j, sessions et tâches planifiées de Claude",
        "exe": "claude-usage.exe",
        "app_id": "{F1848318-EB9E-49D9-99B2-AE197B03EA03}",
        "run_value": "claude-usage",
        "config_dir": "claude-usage",
        "installer": "Claude-Usage-Setup-{version}.exe",
        "logo": "assets/logo.png"
    }"#;

    fn with(field: &str, value: &str) -> String {
        let mut json: serde_json::Value = serde_json::from_str(CLAUDE_USAGE).unwrap();
        json[field] = serde_json::Value::String(value.into());
        json.to_string()
    }

    #[test]
    fn real_manifest_is_accepted() {
        let manifest = Manifest::parse(CLAUDE_USAGE).unwrap();
        assert_eq!(manifest.exe, "claude-usage.exe");
        assert_eq!(
            manifest.installer_for("0.2.0"),
            "Claude-Usage-Setup-0.2.0.exe"
        );
    }

    #[test]
    fn paths_that_leave_their_folder_are_refused() {
        for (field, value) in [
            ("exe", r"..\..\Windows\System32\cmd.exe"),
            ("exe", "sub/claude-usage.exe"),
            ("config_dir", ".."),
            ("config_dir", r"claude-usage\..\Microsoft"),
            ("installer", "Setup.exe /SP- & calc.exe"),
            ("logo", "../secret.png"),
            ("logo", "/etc/passwd"),
            ("logo", "assets/logo.exe"),
        ] {
            let error = Manifest::parse(&with(field, value)).unwrap_err();
            assert!(
                matches!(error, ManifestError::Field { field: f, .. } if f == field),
                "{field} = {value:?} accepté"
            );
        }
    }

    #[test]
    fn run_value_and_app_id_keep_their_registry_shape() {
        assert!(Manifest::parse(&with("run_value", r"x\..\RunOnce")).is_err());
        assert!(Manifest::parse(&with("app_id", "F1848318-EB9E-49D9-99B2-AE197B03EA03")).is_err());
        assert!(Manifest::parse(&with("app_id", "{F1848318-EB9E-49D9-99B2-AE197B03EA0}")).is_err());
    }

    #[test]
    fn settings_keys_stay_simple() {
        let with_setting = |key: &str| {
            let mut json: serde_json::Value = serde_json::from_str(CLAUDE_USAGE).unwrap();
            json["settings"] =
                serde_json::json!([{ "key": key, "label": "Bloc", "default": true }]);
            Manifest::parse(&json.to_string())
        };
        assert_eq!(
            with_setting("sections.today").unwrap().settings[0].key,
            "sections.today"
        );
        for key in [
            "theme",
            "look",
            "",
            "a..b",
            "Sections.Today",
            "a.b.c.d",
            "x\\y",
        ] {
            assert!(with_setting(key).is_err(), "{key:?} accepté");
        }
    }

    #[test]
    fn unknown_schema_is_refused() {
        let text = CLAUDE_USAGE.replace("\"schema\": 1", "\"schema\": 2");
        assert_eq!(Manifest::parse(&text), Err(ManifestError::Schema(2)));
    }

    #[test]
    fn missing_logo_is_allowed() {
        let mut json: serde_json::Value = serde_json::from_str(CLAUDE_USAGE).unwrap();
        json.as_object_mut().unwrap().remove("logo");
        assert_eq!(Manifest::parse(&json.to_string()).unwrap().logo, None);
    }
}
