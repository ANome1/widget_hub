//! Jeton GitHub du hub, pour lire les dépôts privés : gardé dans le Gestionnaire
//! d'identification de Windows, jamais dans un fichier.

use keyring_core::{Entry, Error};

const SERVICE: &str = "widget-hub";
const USER: &str = "github-token";

pub fn init() -> Result<(), Error> {
    let store = windows_native_keyring_store::Store::new()?;
    keyring_core::set_default_store(store);
    Ok(())
}

pub fn load() -> Result<Option<String>, Error> {
    match Entry::new(SERVICE, USER)?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn save(token: &str) -> Result<(), Error> {
    Entry::new(SERVICE, USER)?.set_password(token)
}

pub fn forget() -> Result<(), Error> {
    match Entry::new(SERVICE, USER)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(error),
    }
}
