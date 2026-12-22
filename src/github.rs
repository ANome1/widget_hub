//! Lectures GitHub : dernière release, `widget.json`, capture, installeur. Toujours en
//! HTTPS, depuis le worker, avec des tailles maximales pour tout ce qui est lu.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::ColorImage;
use hub_core::catalog::{self, Entry, OWNER};
use hub_core::digest::Sha256Writer;
use hub_core::manifest::{self, Manifest};
use hub_core::release::{self, Asset, Release};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::journal;
use crate::logos;

const API: &str = "https://api.github.com/repos";
const USERS: &str = "https://api.github.com/users";
/// Dépôts du propriétaire du jeton, privés compris.
const MY_REPOS: &str = "https://api.github.com/user/repos";
/// Seuls hôtes qui reçoivent le jeton : jamais une adresse venue d'ailleurs.
const TOKEN_HOSTS: [&str; 2] = [
    "https://api.github.com/",
    "https://raw.githubusercontent.com/",
];
const RAW: &str = "https://raw.githubusercontent.com";
const MAX_JSON: u64 = 512 * 1024;
const MAX_LOGO: u64 = 2 * 1024 * 1024;
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;

pub struct GitHub {
    agent: Agent,
    /// Jeton GitHub de l'utilisateur, pour ses dépôts privés.
    token: Option<String>,
}

impl GitHub {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .user_agent(concat!("widget-hub/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self { agent, token: None }
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token.filter(|t| !t.trim().is_empty());
    }

    /// Requête GET, avec le jeton pour l'API et `raw` seulement. Une redirection vers un
    /// autre hôte (le stockage des fichiers de release) part sans lui : c'est le réglage
    /// par défaut de ureq.
    fn get(&self, url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        let request = self.agent.get(url);
        match &self.token {
            Some(token) if TOKEN_HOSTS.iter().any(|host| url.starts_with(host)) => {
                request.header("Authorization", &format!("Bearer {token}"))
            }
            _ => request,
        }
    }

    pub fn latest(&self, repo: &str) -> Result<Release, String> {
        let url = format!("{API}/{OWNER}/{repo}/releases/latest");
        let text = self.get_text(&url, "application/vnd.github+json")?;
        release::parse(&text).map_err(|error| error.to_string())
    }

    /// Les widgets publiés : dépôts publics de `OWNER` qui portent le sujet
    /// `catalog::TOPIC`, chacun décrit par le `widget.json` de sa branche par défaut. Un
    /// seul appel à l'API, puis des lectures `raw` qui ne comptent pas dans sa limite. Un
    /// dépôt sans `widget.json` lisible est sauté et noté au journal.
    pub fn catalogue(&self) -> Result<Vec<Entry>, String> {
        let url = match self.token {
            Some(_) => {
                format!("{MY_REPOS}?affiliation=owner&sort=created&direction=asc&per_page=100")
            }
            None => {
                format!("{USERS}/{OWNER}/repos?type=owner&sort=created&direction=asc&per_page=100")
            }
        };
        let text = self.get_text(&url, "application/vnd.github+json")?;
        let mut entries = Vec::new();
        for repo in catalog::widget_repos(&text, self.token.is_some())? {
            let url = format!("{RAW}/{OWNER}/{repo}/HEAD/{}", manifest::FILE_NAME);
            match self
                .get_text(&url, "application/json")
                .and_then(|text| catalog::discovered(&repo, &text))
            {
                Ok(entry) => entries.push(entry),
                Err(error) => journal::error("widget ignoré", error),
            }
        }
        Ok(entries)
    }

    /// Le `widget.json` de la release s'il est lisible, sinon `fallback` (catalogue
    /// intégré) : une release publiée avant la convention reste gérable.
    pub fn manifest(&self, release: &Release, fallback: Manifest) -> Result<Manifest, String> {
        let Some(asset) = release.asset(manifest::FILE_NAME) else {
            return Ok(fallback);
        };
        let url = match (&self.token, &asset.api_url) {
            (Some(_), Some(api)) => api,
            _ => &asset.url,
        };
        let text = self.get_text(url, "application/octet-stream")?;
        let manifest = Manifest::parse(&text).map_err(|error| error.to_string())?;
        if manifest.app_id != fallback.app_id {
            // Un autre AppId ferait voir au hub un autre programme que celui installé.
            return Err(format!(
                "{} annonce l'AppId {}, attendu {}",
                manifest::FILE_NAME,
                manifest.app_id,
                fallback.app_id
            ));
        }
        Ok(manifest)
    }

    /// Logo lu sur la branche par défaut : un nouveau logo s'affiche sans attendre de release.
    pub fn logo(&self, repo: &str, path: &str) -> Result<ColorImage, String> {
        let url = format!("{RAW}/{OWNER}/{repo}/HEAD/{path}");
        let bytes = self.get_bytes(&url, MAX_LOGO)?;
        logos::decode(&bytes).map_err(|error| format!("logo {path} illisible : {error}"))
    }

    /// Télécharge l'installeur dans `dir` et vérifie son empreinte avant de le rendre.
    /// `progress` reçoit les octets reçus et le total.
    pub fn download(
        &self,
        asset: &Asset,
        dir: &Path,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<PathBuf, String> {
        let Some(expected) = &asset.sha256 else {
            return Err(format!(
                "GitHub ne donne pas d'empreinte pour {} : installe-le depuis la page de la release",
                asset.name
            ));
        };
        if asset.size > MAX_INSTALLER {
            return Err(format!(
                "{} pèse {} Mo, refusé",
                asset.name,
                asset.size / 1_000_000
            ));
        }
        fs::create_dir_all(dir).map_err(|error| format!("dossier {} : {error}", dir.display()))?;
        let target = dir.join(&asset.name);
        let partial = target.with_extension("part");

        // Avec un jeton, le fichier passe par l'API : le lien public d'un dépôt privé
        // répond 404.
        let (url, accept) = match (&self.token, &asset.api_url) {
            (Some(_), Some(api)) => (api.as_str(), "application/octet-stream"),
            _ => (asset.url.as_str(), "*/*"),
        };
        let mut response = self
            .get(url)
            .header("Accept", accept)
            .call()
            .map_err(|error| format!("téléchargement de {} : {error}", asset.name))?;
        check_status(response.status().as_u16(), url)?;
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_INSTALLER)
            .reader();
        let mut file =
            File::create(&partial).map_err(|error| format!("{} : {error}", partial.display()))?;
        let mut hasher = Sha256Writer::default();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut received = 0u64;
        loop {
            let read = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    let _ = fs::remove_file(&partial);
                    return Err(format!("téléchargement coupé : {error}"));
                }
            };
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|error| format!("{} : {error}", partial.display()))?;
            received += read as u64;
            progress(received, asset.size);
        }
        file.sync_all()
            .map_err(|error| format!("{} : {error}", partial.display()))?;
        drop(file);

        let actual = hasher.hex();
        if &actual != expected {
            let _ = fs::remove_file(&partial);
            return Err(format!(
                "empreinte de {} différente de celle de GitHub : fichier supprimé, réessaie",
                asset.name
            ));
        }
        fs::rename(&partial, &target).map_err(|error| format!("{} : {error}", target.display()))?;
        Ok(target)
    }

    fn get_text(&self, url: &str, accept: &str) -> Result<String, String> {
        let mut response = self
            .get(url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()
            .map_err(|error| format!("GitHub injoignable : {error}"))?;
        check_status(response.status().as_u16(), url)?;
        response
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_string()
            .map_err(|error| format!("réponse de GitHub coupée : {error}"))
    }

    fn get_bytes(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        let mut response = self
            .get(url)
            .call()
            .map_err(|error| format!("GitHub injoignable : {error}"))?;
        check_status(response.status().as_u16(), url)?;
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|error| format!("réponse de GitHub coupée : {error}"))
    }
}

fn check_status(code: u16, url: &str) -> Result<(), String> {
    match code {
        200..=299 => Ok(()),
        401 => Err("jeton GitHub refusé : vérifie-le ou retire-le dans le Catalogue".into()),
        404 => Err(format!(
            "rien à {url} : pas encore de release, ou dépôt privé sans jeton ?"
        )),
        403 | 429 => Err(
            "limite de l'API GitHub atteinte (60 lectures par heure) : réessaie plus tard".into(),
        ),
        code => Err(format!("GitHub répond HTTP {code} pour {url}")),
    }
}
