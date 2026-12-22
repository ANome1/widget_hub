//! Réponse de `GET /repos/{owner}/{repo}/releases/latest`, réduite à ce que le hub lit.

use serde::Deserialize;

use crate::version::Version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    /// Lien public de téléchargement, sur github.com.
    pub url: String,
    /// Même fichier par l'API : seul chemin qui marche avec un jeton, dépôt privé compris.
    pub api_url: Option<String>,
    pub size: u64,
    /// Empreinte SHA-256 en hexadécimal minuscule, calculée par GitHub à l'envoi.
    pub sha256: Option<String>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    url: Option<String>,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseError {
    Json(String),
    NotPublished,
    Tag(String),
}

impl std::fmt::Display for ReleaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReleaseError::Json(detail) => write!(f, "réponse GitHub illisible : {detail}"),
            ReleaseError::NotPublished => write!(f, "la dernière release n'est pas publiée"),
            ReleaseError::Tag(tag) => write!(f, "tag {tag:?} sans version X.Y.Z"),
        }
    }
}

const DOWNLOAD_PREFIX: &str = "https://github.com/";
const API_PREFIX: &str = "https://api.github.com/";

pub fn parse(text: &str) -> Result<Release, ReleaseError> {
    let raw: RawRelease =
        serde_json::from_str(text).map_err(|error| ReleaseError::Json(error.to_string()))?;
    if raw.draft || raw.prerelease {
        return Err(ReleaseError::NotPublished);
    }
    let version =
        Version::parse(&raw.tag_name).ok_or_else(|| ReleaseError::Tag(raw.tag_name.clone()))?;
    let assets = raw
        .assets
        .into_iter()
        // Le hub ne télécharge que depuis github.com, quoi que dise la réponse.
        .filter(|asset| asset.browser_download_url.starts_with(DOWNLOAD_PREFIX))
        .map(|asset| Asset {
            sha256: asset.digest.as_deref().and_then(sha256_hex),
            name: asset.name,
            api_url: asset.url.filter(|url| url.starts_with(API_PREFIX)),
            url: asset.browser_download_url,
            size: asset.size,
        })
        .collect();
    Ok(Release {
        tag: raw.tag_name,
        version,
        assets,
    })
}

fn sha256_hex(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &str = r#"{
        "tag_name": "v0.1.0",
        "draft": false,
        "prerelease": false,
        "assets": [{
            "name": "Claude-Usage-Setup-0.1.0.exe",
            "size": 5023755,
            "digest": "sha256:58A502D5C644A707EDA858563D8844597380B2ABEBE77E015FF16B0DAEDD2A2B",
            "browser_download_url": "https://github.com/ANome1/claude_usage/releases/download/v0.1.0/Claude-Usage-Setup-0.1.0.exe"
        }, {
            "name": "widget.json",
            "size": 400,
            "digest": null,
            "browser_download_url": "https://evil.example/widget.json"
        }]
    }"#;

    #[test]
    fn installer_asset_keeps_its_digest() {
        let release = parse(LATEST).unwrap();
        assert_eq!(release.version, Version::parse("0.1.0").unwrap());
        let setup = release.asset("Claude-Usage-Setup-0.1.0.exe").unwrap();
        assert_eq!(setup.size, 5_023_755);
        assert_eq!(
            setup.sha256.as_deref(),
            Some("58a502d5c644a707eda858563d8844597380b2abebe77e015ff16b0daedd2a2b")
        );
    }

    #[test]
    fn assets_outside_github_are_dropped() {
        assert_eq!(parse(LATEST).unwrap().asset("widget.json"), None);
    }

    #[test]
    fn malformed_digest_counts_as_missing() {
        assert_eq!(sha256_hex("sha256:abc"), None);
        assert_eq!(
            sha256_hex("md5:58a502d5c644a707eda858563d8844597380b2abebe77e015ff16b0daedd2a2b"),
            None
        );
    }

    #[test]
    fn prereleases_and_bad_tags_are_refused() {
        let pre = LATEST.replace("\"prerelease\": false", "\"prerelease\": true");
        assert_eq!(parse(&pre), Err(ReleaseError::NotPublished));
        let nightly = LATEST.replace("v0.1.0", "nightly");
        assert!(matches!(parse(&nightly), Err(ReleaseError::Tag(_))));
    }
}
