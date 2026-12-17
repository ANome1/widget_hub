use sha2::{Digest, Sha256};

/// Empreinte calculée au fil du téléchargement, sans relire le fichier.
#[derive(Default)]
pub struct Sha256Writer(Sha256);

impl Sha256Writer {
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub fn hex(self) -> String {
        self.0
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_reference_digest_in_two_chunks() {
        let mut writer = Sha256Writer::default();
        writer.update(b"ab");
        writer.update(b"c");
        assert_eq!(
            writer.hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
