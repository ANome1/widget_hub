//! Versions SemVer `MAJEUR.MINEUR.CORRECTIF`, lues dans un tag (`v0.2.0`) ou dans le
//! `DisplayVersion` écrit par Inno Setup (`0.2.0`).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// `None` pour tout ce qui n'est pas trois nombres : un tag `nightly` ou `v1.2`
    /// n'est pas une version installable.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let mut numbers = text.split('.').map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse::<u32>().ok()
        });
        let version = Version {
            major: numbers.next()??,
            minor: numbers.next()??,
            patch: numbers.next()??,
        };
        numbers.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Ce que le hub propose pour un widget, d'après la version installée et la dernière
/// release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Pas installé, une release existe : « Installer ».
    Install(Version),
    /// Installé, une release plus récente existe : « Mettre à jour ».
    Update { from: Version, to: Version },
    /// Installé et à jour, ou plus récent que la release (version locale de dev).
    Current(Version),
    /// Installé, mais la dernière release est inconnue (hors ligne, API refusée).
    Installed(Version),
    /// Ni installé, ni release lisible.
    Nothing,
}

pub fn offer(installed: Option<Version>, latest: Option<Version>) -> Offer {
    match (installed, latest) {
        (None, Some(latest)) => Offer::Install(latest),
        // Strictement plus récente : une release plus ancienne que l'installé (version
        // de dev compilée en local) n'est jamais proposée.
        (Some(from), Some(to)) if to > from => Offer::Update { from, to },
        (Some(installed), Some(_)) => Offer::Current(installed),
        (Some(installed), None) => Offer::Installed(installed),
        (None, None) => Offer::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn tags_and_display_versions_read_the_same() {
        assert_eq!(v("v0.2.0"), v("0.2.0"));
        assert_eq!(v(" 1.10.3 ").to_string(), "1.10.3");
    }

    #[test]
    fn anything_but_three_numbers_is_refused() {
        for text in [
            "",
            "v",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1..3",
            "1.2.-3",
            "nightly",
            "1.2.3-beta",
        ] {
            assert_eq!(Version::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
    }

    #[test]
    fn newer_release_offers_an_update() {
        assert_eq!(
            offer(Some(v("0.1.0")), Some(v("0.2.0"))),
            Offer::Update {
                from: v("0.1.0"),
                to: v("0.2.0")
            }
        );
    }

    #[test]
    fn older_release_never_offers_a_downgrade() {
        assert_eq!(
            offer(Some(v("0.2.0")), Some(v("0.1.2"))),
            Offer::Current(v("0.2.0"))
        );
    }

    #[test]
    fn missing_sides_are_reported_as_such() {
        assert_eq!(offer(None, Some(v("0.1.0"))), Offer::Install(v("0.1.0")));
        assert_eq!(offer(Some(v("0.1.0")), None), Offer::Installed(v("0.1.0")));
        assert_eq!(offer(None, None), Offer::Nothing);
    }
}
