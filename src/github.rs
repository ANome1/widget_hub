//! Lectures GitHub : dernière release, `widget.json`, capture, installeur. Toujours en
//! HTTPS, depuis le worker, avec des tailles maximales pour tout ce qui est lu.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::ColorImage;
use hub_core::catalog::OWNER;
use hub_core::digest::Sha256Writer;
use hub_core::manifest::{self, Manifest};
use hub_core::release::{self, Asset, Release};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::style;

const API: &str = "https://api.github.com/repos";
const RAW: &str = "https://raw.githubusercontent.com";
const MAX_JSON: u64 = 512 * 1024;
const MAX_SCREENSHOT: u64 = 8 * 1024 * 1024;
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;

pub struct GitHub {
    agent: Agent,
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
        Self { agent }
    }

    pub fn latest(&self, repo: &str) -> Result<Release, String> {
        let url = format!("{API}/{OWNER}/{repo}/releases/latest");
        let text = self.get_text(&url, "application/vnd.github+json")?;
        release::parse(&text).map_err(|error| error.to_string())
    }

    /// Le `widget.json` de la release s'il est lisible, sinon `fallback` (catalogue
    /// intégré) : une release publiée avant la convention reste gérable.
    pub fn manifest(&self, release: &Release, fallback: Manifest) -> Result<Manifest, String> {
        let Some(asset) = release.asset(manifest::FILE_NAME) else {
            return Ok(fallback);
        };
        let text = self.get_text(&asset.url, "application/octet-stream")?;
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

    /// Capture lue au tag de la release, réduite à `THUMB_PIXELS` de large.
    pub fn screenshot(&self, repo: &str, tag: &str, path: &str) -> Result<ColorImage, String> {
        let url = format!("{RAW}/{OWNER}/{repo}/{tag}/{path}");
        let bytes = self.get_bytes(&url, MAX_SCREENSHOT)?;
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .map_err(|error| format!("capture {path} illisible : {error}"))?;
        let width = style::THUMB_PIXELS.min(image.width()).max(1);
        let height =
            (image.height() as u64 * width as u64 / image.width().max(1) as u64).max(1) as u32;
        let thumb = image.thumbnail_exact(width, height).to_rgba8();
        Ok(ColorImage::from_rgba_unmultiplied(
            [thumb.width() as usize, thumb.height() as usize],
            thumb.as_raw(),
        ))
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

        let mut response = self
            .agent
            .get(&asset.url)
            .call()
            .map_err(|error| format!("téléchargement de {} : {error}", asset.name))?;
        check_status(response.status().as_u16(), &asset.url)?;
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
            .agent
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
            .agent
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
        404 => Err(format!("rien à {url} : pas encore de release publiée ?")),
        403 | 429 => Err(
            "limite de l'API GitHub atteinte (60 lectures par heure) : réessaie plus tard".into(),
        ),
        code => Err(format!("GitHub répond HTTP {code} pour {url}")),
    }
}
