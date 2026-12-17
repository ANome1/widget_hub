//! Widgets connus du hub. Le `widget.json` d'une release prend le pas sur ces valeurs ;
//! elles servent aux releases publiées avant la convention.

use crate::manifest::Manifest;

pub const OWNER: &str = "ANome1";

#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub repo: &'static str,
    manifest: &'static str,
}

pub const KNOWN: [Known; 2] = [
    Known {
        repo: "Github_widget",
        manifest: r#"{
            "schema": 1,
            "id": "contrib-widget",
            "name": "Contributions",
            "summary": "Calendrier des contributions GitHub de l'année",
            "exe": "contrib-widget.exe",
            "app_id": "{1D470D7F-B699-43F1-85B9-504A2175C05E}",
            "run_value": "contrib-widget",
            "config_dir": "contrib-widget",
            "installer": "Contributions-Setup-{version}.exe",
            "screenshot": "docs/styles.png",
            "settings": [
                { "key": "locked", "label": "Position verrouillée", "default": false }
            ]
        }"#,
    },
    Known {
        repo: "claude_usage",
        manifest: r#"{
            "schema": 1,
            "id": "claude-usage",
            "name": "Claude Usage",
            "summary": "Limites 5 h et 7 j, sessions et tâches planifiées de Claude",
            "exe": "claude-usage.exe",
            "app_id": "{F1848318-EB9E-49D9-99B2-AE197B03EA03}",
            "run_value": "claude-usage",
            "config_dir": "claude-usage",
            "installer": "Claude-Usage-Setup-{version}.exe",
            "screenshot": "docs/styles.png",
            "settings": [
                { "key": "locked", "label": "Position verrouillée", "default": false },
                { "key": "sections.limits", "label": "Limites 5 h et semaine", "default": true },
                { "key": "sections.today", "label": "Tokens du jour", "default": true },
                { "key": "sections.sessions", "label": "Sessions en cours", "default": true },
                { "key": "sections.scheduled", "label": "Tâches planifiées", "default": true }
            ]
        }"#,
    },
];

impl Known {
    pub fn manifest(&self) -> Manifest {
        Manifest::parse(self.manifest).expect("catalogue intégré vérifié par les tests")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_manifest_is_valid_and_unique() {
        let manifests: Vec<Manifest> = KNOWN.iter().map(Known::manifest).collect();
        for (i, a) in manifests.iter().enumerate() {
            for b in &manifests[i + 1..] {
                assert_ne!(a.id, b.id);
                assert_ne!(a.app_id, b.app_id);
                assert_ne!(a.run_value, b.run_value);
            }
        }
    }
}
