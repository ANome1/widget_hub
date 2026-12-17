//! Ce qui se passe sur la machine : installation lue dans le registre, processus,
//! démarrage avec Windows, installeurs Inno Setup, config des widgets.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use hub_core::manifest::Manifest;
use hub_core::version::Version;
use hub_core::widget_config;
use serde_json::Value;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

use crate::style::{Look, Theme};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const INSTALL_TIMEOUT: Duration = Duration::from_secs(180);
const STOP_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// `None` si `DisplayVersion` n'est pas une version X.Y.Z.
    pub version: Option<Version>,
    pub dir: PathBuf,
    pub uninstaller: PathBuf,
}

impl Installed {
    pub fn exe(&self, manifest: &Manifest) -> PathBuf {
        self.dir.join(&manifest.exe)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalState {
    pub installed: Option<Installed>,
    pub running: bool,
    pub autostart: bool,
    pub settings: Option<WidgetSettings>,
}

/// Une seule photo des processus pour tous les widgets.
pub fn read(manifests: &[Manifest]) -> Vec<LocalState> {
    let running = running_exes();
    manifests
        .iter()
        .map(|manifest| LocalState {
            installed: installed(manifest),
            running: running.contains(&manifest.exe.to_ascii_lowercase()),
            autostart: autostart(manifest),
            settings: Some(read_settings(manifest)),
        })
        .collect()
}

fn installed(manifest: &Manifest) -> Option<Installed> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            format!(r"{UNINSTALL_KEY}\{}_is1", manifest.app_id),
            KEY_READ,
        )
        .ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    let uninstaller: String = key.get_value("UninstallString").ok()?;
    let version: Option<String> = key.get_value("DisplayVersion").ok();
    Some(Installed {
        version: version.as_deref().and_then(Version::parse),
        dir: PathBuf::from(dir),
        uninstaller: PathBuf::from(uninstaller.trim().trim_matches('"')),
    })
}

fn autostart(manifest: &Manifest) -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .and_then(|key| key.get_value::<String, _>(&manifest.run_value))
        .is_ok()
}

/// Même valeur que celle écrite par l'installeur et par le menu du widget.
pub fn set_autostart(manifest: &Manifest, exe: &Path, enabled: bool) -> io::Result<()> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
    if enabled {
        key.set_value(&manifest.run_value, &format!("\"{}\"", exe.display()))
    } else {
        match key.delete_value(&manifest.run_value) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

fn running_exes() -> HashSet<String> {
    let mut names = HashSet::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return names;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        names.insert(String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase());
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    names
}

fn is_running(manifest: &Manifest) -> bool {
    running_exes().contains(&manifest.exe.to_ascii_lowercase())
}

pub fn launch(exe: &Path) -> Result<(), String> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    Command::new(exe)
        .current_dir(dir)
        .spawn()
        .map(drop)
        .map_err(|error| format!("{} non lancé : {error}", exe.display()))
}

/// Demande poliment (fermeture de fenêtre, le widget enregistre sa config), puis force
/// après `STOP_GRACE`.
pub fn stop(manifest: &Manifest) -> Result<(), String> {
    taskkill(&manifest.exe, false);
    let deadline = Instant::now() + STOP_GRACE;
    while Instant::now() < deadline {
        if !is_running(manifest) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    taskkill(&manifest.exe, true);
    std::thread::sleep(Duration::from_millis(300));
    if is_running(manifest) {
        return Err(format!(
            "{} ne s'arrête pas : ferme-le depuis son menu",
            manifest.name
        ));
    }
    Ok(())
}

fn taskkill(exe: &str, force: bool) {
    let mut command = Command::new("taskkill.exe");
    if force {
        command.arg("/F");
    }
    // Le code de retour dit seulement si un processus a été trouvé : `stop` vérifie
    // ensuite la liste des processus, qui fait foi.
    let _ = command
        .args(["/IM", exe])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Installation ou mise à jour silencieuse, sans UAC (`PrivilegesRequired=lowest`).
pub fn run_installer(setup: &Path) -> Result<(), String> {
    run_silent(
        setup,
        [
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOCANCEL",
        ],
    )
}

pub fn run_uninstaller(installed: &Installed) -> Result<(), String> {
    let uninstaller = &installed.uninstaller;
    // Le chemin vient du registre : on ne lance qu'un désinstalleur Inno rangé dans le
    // dossier du widget.
    let inside = uninstaller
        .parent()
        .is_some_and(|parent| same_dir(parent, &installed.dir));
    let name = uninstaller
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default();
    if !inside || !name.to_ascii_lowercase().starts_with("unins") || !name.ends_with(".exe") {
        return Err(format!(
            "désinstalleur inattendu : {}",
            uninstaller.display()
        ));
    }
    run_silent(
        uninstaller,
        ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
    )
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let normalize = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase()
    };
    normalize(a) == normalize(b)
}

fn run_silent<const N: usize>(exe: &Path, args: [&str; N]) -> Result<(), String> {
    let mut child = Command::new(exe)
        .args(args)
        .spawn()
        .map_err(|error| format!("{} non lancé : {error}", exe.display()))?;
    let deadline = Instant::now() + INSTALL_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!(
                    "{} s'est arrêté avec le code {}",
                    exe.file_name()
                        .and_then(OsStr::to_str)
                        .unwrap_or("l'installeur"),
                    status.code().unwrap_or(-1)
                ));
            }
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                return Err("l'installeur ne répond plus après 3 min : arrêté".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(error) => return Err(format!("installeur perdu de vue : {error}")),
        }
    }
}

/// Ce que le hub montre des réglages d'un widget, lu dans son `config.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetSettings {
    pub look: Look,
    pub theme: Theme,
    /// Dans l'ordre de `manifest.settings`.
    pub toggles: Vec<bool>,
}

impl WidgetSettings {
    fn from_config(manifest: &Manifest, config: &Value) -> Self {
        let read = |key: &str| widget_config::get(config, key).cloned();
        Self {
            look: read("look")
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
            theme: read("theme")
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
            toggles: manifest
                .settings
                .iter()
                .map(|setting| {
                    read(&setting.key)
                        .and_then(|v| v.as_bool())
                        .unwrap_or(setting.default)
                })
                .collect(),
        }
    }
}

fn config_path(manifest: &Manifest) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join(&manifest.config_dir)
            .join("config.json"),
    )
}

/// Réglages actuels ; ceux par défaut si le widget n'a pas encore écrit sa config.
pub fn read_settings(manifest: &Manifest) -> WidgetSettings {
    let config = config_path(manifest)
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    WidgetSettings::from_config(manifest, &config)
}

/// Écrit les clés données dans la config du widget, sans toucher au reste.
pub fn write_settings(manifest: &Manifest, updates: &[(String, Value)]) -> Result<(), String> {
    let path = config_path(manifest).ok_or("APPDATA absent")?;
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{} : {error}", path.display())),
    };
    let merged = widget_config::merge(existing.as_deref(), updates)
        .map_err(|error| format!("{} : {error}", manifest.name))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("{} : {error}", dir.display()))?;
    }
    let staging = path.with_extension("json.tmp");
    fs::write(&staging, merged)
        .and_then(|()| fs::rename(&staging, &path))
        .map_err(|error| format!("{} : {error}", path.display()))
}

pub fn downloads_dir() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("widget-hub")
            .join("downloads"),
    )
}
