//! Catalogue des widgets. En ligne, il se découvre : chaque dépôt public de `OWNER` qui
//! porte le sujet GitHub `TOPIC` est un widget, décrit par le `widget.json` de sa branche
//! par défaut. `catalogue.json`, à la racine du dépôt du hub, n'est plus que la liste
//! intégrée à l'exe pour le premier lancement et le hors-ligne. Le `widget.json` d'une
//! release prend le pas sur ces deux manifestes.

use serde::Deserialize;

use crate::manifest::Manifest;

pub const OWNER: &str = "ANome1";
pub const FILE_NAME: &str = "catalogue.json";
/// Sujet GitHub qui fait d'un dépôt un widget du catalogue.
pub const TOPIC: &str = "nome-widget";
const BUILTIN: &str = include_str!("../../catalogue.json");
const MAX_WIDGETS: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Dépôt de `OWNER` qui publie le widget : public, ou privé lu avec le jeton.
    pub repo: String,
    pub manifest: Manifest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema: u32,
    widgets: Vec<RawEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    repo: String,
    manifest: serde_json::Value,
}

pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let file: File =
        serde_json::from_str(text).map_err(|error| format!("{FILE_NAME} : {error}"))?;
    if file.schema != 1 {
        return Err(format!("{FILE_NAME} : schéma {} inconnu", file.schema));
    }
    if file.widgets.len() > MAX_WIDGETS {
        return Err(format!("{FILE_NAME} : plus de {MAX_WIDGETS} widgets"));
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(file.widgets.len());
    for raw in file.widgets {
        if !is_repo_name(&raw.repo) {
            return Err(format!("{FILE_NAME} : dépôt « {} » refusé", raw.repo));
        }
        let manifest = Manifest::parse(&raw.manifest.to_string())
            .map_err(|error| format!("{FILE_NAME}, {} : {error}", raw.repo))?;
        let entry = Entry {
            repo: raw.repo,
            manifest,
        };
        if let Some(other) = entries.iter().find(|e| collides(e, &entry)) {
            return Err(format!(
                "{FILE_NAME} : {} et {} se recouvrent",
                other.repo, entry.repo
            ));
        }
        entries.push(entry);
    }
    Ok(entries)
}

/// Ce que l'API GitHub dit d'un dépôt, dans la liste des dépôts de `OWNER`.
#[derive(Deserialize)]
struct Repo {
    name: String,
    owner: Owner,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    fork: bool,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    private: bool,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

/// Noms des dépôts de widgets de `OWNER` dans une liste de dépôts de l'API GitHub : ni
/// forks ni archivés, avec le sujet `TOPIC`. Les privés seulement si `private` : la liste
/// vient alors de `GET /user/repos`, lue avec le jeton.
pub fn widget_repos(text: &str, private: bool) -> Result<Vec<String>, String> {
    let repos: Vec<Repo> =
        serde_json::from_str(text).map_err(|error| format!("liste des dépôts : {error}"))?;
    Ok(repos
        .into_iter()
        .filter(|r| r.owner.login.eq_ignore_ascii_case(OWNER))
        .filter(|r| !r.fork && !r.archived && (private || !r.private))
        .filter(|r| r.topics.iter().any(|t| t == TOPIC))
        .filter(|r| is_repo_name(&r.name))
        .map(|r| r.name)
        .take(MAX_WIDGETS)
        .collect())
}

/// Ligne du catalogue pour un dépôt découvert, d'après son `widget.json`.
pub fn discovered(repo: &str, manifest: &str) -> Result<Entry, String> {
    if !is_repo_name(repo) {
        return Err(format!("dépôt « {repo} » refusé"));
    }
    let manifest = Manifest::parse(manifest).map_err(|error| format!("{repo} : {error}"))?;
    Ok(Entry {
        repo: repo.to_owned(),
        manifest,
    })
}

/// Le catalogue livré avec l'exe.
pub fn builtin() -> Vec<Entry> {
    parse(BUILTIN).expect("catalogue intégré vérifié par les tests")
}

/// Widgets de `fetched` à ajouter à `current`. Rien n'est retiré ni remplacé en cours de
/// route : les lignes du hub gardent leur indice, et un widget retiré de la liste mais
/// installé reste gérable.
pub fn additions(current: &[Entry], fetched: Vec<Entry>) -> Vec<Entry> {
    let mut added: Vec<Entry> = Vec::new();
    for entry in fetched {
        let known = current.iter().chain(&added).any(|e| collides(e, &entry));
        if !known {
            added.push(entry);
        }
    }
    added
}

/// Même dépôt, ou deux widgets que Windows confondrait.
fn collides(a: &Entry, b: &Entry) -> bool {
    a.repo.eq_ignore_ascii_case(&b.repo)
        || a.manifest.id == b.manifest.id
        || a.manifest.app_id.eq_ignore_ascii_case(&b.manifest.app_id)
        || a.manifest.run_value == b.manifest.run_value
}

/// Nom de dépôt GitHub : il finit dans une URL, rien d'autre que ce que GitHub accepte.
fn is_repo_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue(widgets: &[(&str, &str, &str)]) -> String {
        let widgets: Vec<serde_json::Value> = widgets
            .iter()
            .map(|(repo, id, app_id)| {
                serde_json::json!({
                    "repo": repo,
                    "manifest": {
                        "schema": 1, "id": id, "name": id, "summary": "Widget",
                        "exe": format!("{id}.exe"), "app_id": app_id, "run_value": id,
                        "config_dir": id, "installer": "Setup-{version}.exe"
                    }
                })
            })
            .collect();
        serde_json::json!({ "schema": 1, "widgets": widgets }).to_string()
    }

    const A: &str = "{1D470D7F-B699-43F1-85B9-504A2175C05E}";
    const B: &str = "{F1848318-EB9E-49D9-99B2-AE197B03EA03}";
    const C: &str = "{89DD7804-F100-4A10-B1D9-24821B8538F0}";

    #[test]
    fn builtin_catalogue_is_valid() {
        assert!(builtin().len() >= 2);
    }

    #[test]
    fn overlapping_widgets_are_refused() {
        // Le cas valide passe : les refus ci-dessous viennent bien du recouvrement.
        assert!(parse(&catalogue(&[("a", "a", A), ("b", "b", B)])).is_ok());
        assert!(parse(&catalogue(&[("a", "a", A), ("b", "a", B)])).is_err());
        assert!(parse(&catalogue(&[("a", "a", A), ("b", "b", A)])).is_err());
        assert!(parse(&catalogue(&[("a", "a", A), ("A", "b", B)])).is_err());
    }

    #[test]
    fn unsafe_repo_names_are_refused() {
        assert!(parse(&catalogue(&[("Github_widget.v2", "a", A)])).is_ok());
        for repo in ["..", "a/b", "a b", "", "a?x=1"] {
            assert!(parse(&catalogue(&[(repo, "a", A)])).is_err(), "{repo}");
        }
    }

    #[test]
    fn unknown_schema_is_refused() {
        let text = catalogue(&[("a", "a", A)]).replacen("\"schema\":1", "\"schema\":2", 1);
        assert!(parse(&text).is_err());
    }

    #[test]
    fn only_public_tagged_repos_are_widgets() {
        let me = serde_json::json!({ "login": "ANome1" });
        let text = serde_json::json!([
            { "name": "claude_usage", "owner": me, "topics": ["nome-widget", "rust"] },
            { "name": "widget_hub", "owner": me, "topics": ["rust"] },
            { "name": "fourche", "owner": me, "topics": ["nome-widget"], "fork": true },
            { "name": "vieux", "owner": me, "topics": ["nome-widget"], "archived": true },
            { "name": "sans_sujet", "owner": me },
            { "name": "autrui", "owner": { "login": "quelquun" }, "topics": ["nome-widget"] },
            { "name": "island", "owner": me, "topics": ["nome-widget"], "private": true },
            { "name": "lanceur", "owner": me, "topics": ["nome-widget"] }
        ])
        .to_string();
        assert_eq!(
            widget_repos(&text, false).unwrap(),
            ["claude_usage", "lanceur"]
        );
        assert_eq!(
            widget_repos(&text, true).unwrap(),
            ["claude_usage", "island", "lanceur"]
        );
    }

    #[test]
    fn discovered_entries_check_name_and_manifest() {
        let manifest = serde_json::json!({
            "schema": 1, "id": "a", "name": "A", "summary": "Widget", "exe": "a.exe",
            "app_id": A, "run_value": "a", "config_dir": "a", "installer": "Setup-{version}.exe"
        })
        .to_string();
        assert_eq!(discovered("a", &manifest).unwrap().manifest.id, "a");
        assert!(discovered("a/b", &manifest).is_err());
        assert!(discovered("a", "{}").is_err());
    }

    #[test]
    fn additions_keep_current_widgets_and_skip_collisions() {
        let current = parse(&catalogue(&[("a", "a", A)])).unwrap();
        let fetched = parse(&catalogue(&[("a", "a", A), ("b", "b", B), ("c", "c", C)])).unwrap();
        let added = additions(&current, fetched);
        let repos: Vec<&str> = added.iter().map(|e| e.repo.as_str()).collect();
        assert_eq!(repos, ["b", "c"]);

        // Même AppId qu'un widget déjà là : ignoré, pas remplacé.
        let fetched = parse(&catalogue(&[("z", "z", A)])).unwrap();
        assert!(additions(&current, fetched).is_empty());
    }
}
