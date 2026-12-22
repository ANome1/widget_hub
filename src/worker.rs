//! Un seul thread pour tout ce qui attend : réseau, installeurs, processus. L'UI envoie
//! des ordres et reçoit des messages ; elle ne bloque jamais.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use eframe::egui::{self, ColorImage};
use hub_core::catalog::{self, Entry};
use hub_core::manifest::Manifest;
use hub_core::release::{Asset, Release};
use serde_json::Value;

use crate::github::GitHub;
use crate::journal;
use crate::local::{self, LocalState};
use crate::secrets;
use crate::style::{Look, Theme};

/// Relecture du registre et des processus : un widget lancé ou fermé ailleurs apparaît
/// dans le hub sans clic.
const LOCAL_SCAN: Duration = Duration::from_secs(4);

pub enum Order {
    Refresh,
    Install(usize),
    Uninstall(usize),
    Launch(usize),
    Stop(usize),
    Autostart(usize, bool),
    Appearance(Look, Theme),
    /// Réglages d'un seul widget : clés pointées de sa config et nouvelles valeurs.
    Configure(usize, Vec<(String, Value)>),
    /// Nouveau jeton GitHub (ou plus de jeton), suivi d'une actualisation.
    Token(Option<String>),
}

#[derive(Debug, Clone)]
pub struct Remote {
    pub release: Release,
    pub installer: Option<Asset>,
}

pub enum Stage {
    Downloading { received: u64, total: u64 },
    Installing,
    Uninstalling,
    Working,
}

pub enum Msg {
    /// Widget ajouté au catalogue depuis la dernière release du hub ; sa ligne vient
    /// après les autres.
    Added(Entry),
    Manifest(usize, Manifest),
    Remote(usize, Result<Remote, String>),
    /// Logo publié avec la release, à la place de celui intégré au hub.
    Logo(usize, ColorImage),
    Local(Vec<LocalState>),
    Stage(usize, Stage),
    Done(usize, Result<(), String>),
    /// Le thème n'a pas pu être écrit pour ces widgets.
    Appearance(Vec<String>),
}

pub struct Worker {
    orders: Sender<Order>,
    pub rx: Receiver<Msg>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (orders, inbox) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("hub-worker".into())
            .spawn(move || Runner::new(tx, ctx).run(inbox))
            .expect("thread du hub non créé");
        let worker = Self { orders, rx };
        worker.send(Order::Refresh);
        worker
    }

    pub fn send(&self, order: Order) {
        // Si le thread est mort, l'UI le voit au prochain `try_recv` (Disconnected).
        let _ = self.orders.send(order);
    }
}

struct Runner {
    tx: Sender<Msg>,
    ctx: egui::Context,
    github: GitHub,
    entries: Vec<Entry>,
    manifests: Vec<Manifest>,
    remotes: Vec<Option<Remote>>,
    local: Vec<LocalState>,
}

impl Runner {
    fn new(tx: Sender<Msg>, ctx: egui::Context) -> Self {
        Self {
            tx,
            ctx,
            github: {
                let mut github = GitHub::new();
                match secrets::load() {
                    Ok(token) => github.set_token(token),
                    Err(error) => journal::error("jeton GitHub illisible", error),
                }
                github
            },
            entries: catalog::builtin(),
            manifests: Vec::new(),
            remotes: Vec::new(),
            local: Vec::new(),
        }
    }

    fn run(mut self, inbox: Receiver<Order>) {
        self.manifests = self.entries.iter().map(|e| e.manifest.clone()).collect();
        self.remotes = vec![None; self.entries.len()];
        self.scan();
        loop {
            match inbox.recv_timeout(LOCAL_SCAN) {
                Ok(order) => {
                    self.handle(order);
                    self.scan();
                }
                Err(RecvTimeoutError::Timeout) => self.scan(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn post(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            self.ctx.request_repaint();
        }
    }

    /// N'envoie rien si rien n'a changé : pas de repaint au repos.
    fn scan(&mut self) {
        let local = local::read(&self.manifests);
        if local != self.local {
            self.local = local.clone();
            self.post(Msg::Local(local));
        }
    }

    fn handle(&mut self, order: Order) {
        match order {
            Order::Refresh => self.refresh(),
            Order::Token(token) => {
                self.github.set_token(token);
                self.refresh();
            }
            Order::Install(index) => {
                let result = self.install(index);
                self.post(Msg::Done(index, result));
            }
            Order::Uninstall(index) => {
                let result = self.uninstall(index);
                self.post(Msg::Done(index, result));
            }
            Order::Launch(index) => {
                let result = self
                    .installed_exe(index)
                    .and_then(|exe| local::launch(&exe));
                self.post(Msg::Done(index, result));
            }
            Order::Stop(index) => {
                self.post(Msg::Stage(index, Stage::Working));
                let result = local::stop(&self.manifests[index]);
                self.post(Msg::Done(index, result));
            }
            Order::Autostart(index, enabled) => {
                let result = self.installed_exe(index).and_then(|exe| {
                    local::set_autostart(&self.manifests[index], &exe, enabled)
                        .map_err(|error| format!("démarrage avec Windows non modifié : {error}"))
                });
                self.post(Msg::Done(index, result));
            }
            Order::Appearance(look, theme) => self.appearance(look, theme),
            Order::Configure(index, updates) => {
                self.post(Msg::Stage(index, Stage::Working));
                let manifest = &self.manifests[index];
                let state = local::read(std::slice::from_ref(manifest))
                    .pop()
                    .unwrap_or_default();
                let result = match &state.installed {
                    Some(installed) => apply_settings(manifest, &state, installed, &updates),
                    None => Err(format!("{} n'est pas installé", manifest.name)),
                };
                self.post(Msg::Done(index, result));
            }
        }
    }

    fn refresh(&mut self) {
        match self.github.catalogue() {
            Ok(fetched) => {
                for entry in catalog::additions(&self.entries, fetched) {
                    self.entries.push(entry.clone());
                    self.manifests.push(entry.manifest.clone());
                    self.remotes.push(None);
                    self.post(Msg::Added(entry));
                }
            }
            Err(error) => journal::error("catalogue en ligne non lu, liste intégrée gardée", error),
        }
        for index in 0..self.entries.len() {
            let Entry {
                repo,
                manifest: listed,
            } = self.entries[index].clone();
            let remote = self.github.latest(&repo).map(|release| {
                let manifest = self
                    .github
                    .manifest(&release, listed.clone())
                    .unwrap_or_else(|error| {
                        journal::error(&repo, &error);
                        listed.clone()
                    });
                let installer = release
                    .asset(&manifest.installer_for(&release.version.to_string()))
                    .cloned();
                if manifest != self.manifests[index] {
                    self.manifests[index] = manifest.clone();
                    self.post(Msg::Manifest(index, manifest));
                }
                Remote { release, installer }
            });
            if remote.is_ok()
                && let Some(path) = &self.manifests[index].logo
            {
                match self.github.logo(&repo, path) {
                    Ok(image) => self.post(Msg::Logo(index, image)),
                    Err(error) => journal::error("logo non chargé, logo intégré gardé", error),
                }
            }
            self.remotes[index] = remote.as_ref().ok().cloned();
            self.post(Msg::Remote(index, remote));
        }
    }

    fn installed_exe(&self, index: usize) -> Result<std::path::PathBuf, String> {
        let manifest = &self.manifests[index];
        local::read(std::slice::from_ref(manifest))
            .pop()
            .and_then(|state| state.installed)
            .map(|installed| installed.exe(manifest))
            .ok_or_else(|| format!("{} n'est pas installé", manifest.name))
    }

    fn install(&mut self, index: usize) -> Result<(), String> {
        let manifest = self.manifests[index].clone();
        let asset = self.remotes[index]
            .as_ref()
            .and_then(|remote| remote.installer.clone())
            .ok_or_else(|| {
                format!(
                    "pas d'installeur {} dans la dernière release",
                    manifest.installer
                )
            })?;
        let dir = local::downloads_dir().ok_or("LOCALAPPDATA absent")?;

        let mut last_percent = None;
        let setup = self.github.download(&asset, &dir, |received, total| {
            // Un message par pour-cent, pas un par bloc de 64 Ko.
            let percent = received * 100 / total.max(1);
            if last_percent != Some(percent) {
                last_percent = Some(percent);
                self.post(Msg::Stage(index, Stage::Downloading { received, total }));
            }
        })?;

        let before = local::read(std::slice::from_ref(&manifest))
            .pop()
            .unwrap_or_default();
        let fresh = before.installed.is_none();
        if before.running {
            local::stop(&manifest)?;
        }
        self.post(Msg::Stage(index, Stage::Installing));
        let installed = local::run_installer(&setup);
        // L'installeur vérifié n'a plus d'usage ; s'il reste, il sera remplacé au prochain.
        let _ = std::fs::remove_file(&setup);
        installed?;

        let exe = self.installed_exe(index)?;
        // Nouvelle installation : démarrage avec Windows comme le propose l'installeur.
        // Mise à jour : on garde le choix d'avant.
        let autostart = fresh || before.autostart;
        local::set_autostart(&manifest, &exe, autostart)
            .map_err(|error| format!("démarrage avec Windows non réglé : {error}"))?;
        if fresh || before.running {
            local::launch(&exe)?;
        }
        Ok(())
    }

    fn uninstall(&mut self, index: usize) -> Result<(), String> {
        let manifest = self.manifests[index].clone();
        let state = local::read(std::slice::from_ref(&manifest))
            .pop()
            .unwrap_or_default();
        let installed = state
            .installed
            .ok_or_else(|| format!("{} n'est pas installé", manifest.name))?;
        self.post(Msg::Stage(index, Stage::Uninstalling));
        if state.running {
            local::stop(&manifest)?;
        }
        local::run_uninstaller(&installed)
    }

    /// Écrit le thème chez chaque widget installé et relance ceux qui tournent : ils ne
    /// relisent leur config qu'au démarrage.
    fn appearance(&mut self, look: Look, theme: Theme) {
        let states = local::read(&self.manifests);
        let mut failed = Vec::new();
        for (manifest, state) in self.manifests.iter().zip(&states) {
            let Some(installed) = &state.installed else {
                continue;
            };
            let updates = appearance(look, theme);
            let applied = apply_settings(manifest, state, installed, &updates);
            if let Err(error) = applied {
                journal::error("thème non appliqué", &error);
                failed.push(manifest.name.clone());
            }
        }
        self.post(Msg::Appearance(failed));
    }
}

fn appearance(look: Look, theme: Theme) -> Vec<(String, Value)> {
    vec![
        ("look".into(), Value::from(look.key())),
        ("theme".into(), Value::from(theme.key())),
    ]
}

/// Écrit les réglages puis relance le widget s'il tourne : il ne relit sa config qu'au
/// démarrage.
fn apply_settings(
    manifest: &Manifest,
    state: &LocalState,
    installed: &local::Installed,
    updates: &[(String, Value)],
) -> Result<(), String> {
    local::write_settings(manifest, updates)?;
    if state.running {
        local::stop(manifest)?;
        local::launch(&installed.exe(manifest))?;
    }
    Ok(())
}
