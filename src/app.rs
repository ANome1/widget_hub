use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, TextFormat, Vec2, WidgetInfo,
    text::{LayoutJob, TextWrapping},
};
use hub_core::catalog::{self, Entry};
use hub_core::manifest::Manifest;
use hub_core::version::{self, Offer};
use serde_json::Value;

use crate::config::Config;
use crate::fonts;
use crate::journal;
use crate::local::{LocalState, WidgetSettings};
use crate::secrets;
use crate::style::{self, Look, Theme};
use crate::titlebar;
use crate::worker::{Msg, Order, Remote, Stage, Worker};

/// Délai entre le dernier clic sur un réglage et l'écriture chez le widget : parcourir
/// les six thèmes ne relance pas le widget six fois.
const SETTINGS_DELAY: Duration = Duration::from_millis(1200);
/// « Désinstaller » demande un second clic dans ce délai.
const CONFIRM_WINDOW: Duration = Duration::from_secs(4);

enum RemoteState {
    Loading,
    Ready(Remote),
    Failed(String),
}

enum Job {
    Idle,
    Busy(Stage),
    Failed(String),
}

struct Row {
    manifest: Manifest,
    remote: RemoteState,
    local: LocalState,
    job: Job,
    logo: Option<egui::TextureHandle>,
    confirm_uninstall: Option<Instant>,
    settings_open: bool,
    /// Réglages modifiés dans le hub, pas encore écrits (`Some(due)`) ou en cours
    /// d'écriture (`None`). Affichés à la place de ceux lus sur le disque.
    draft: Option<(WidgetSettings, Option<Instant>)>,
}

impl Row {
    fn new(entry: &Entry) -> Self {
        Self {
            manifest: entry.manifest.clone(),
            remote: RemoteState::Loading,
            local: LocalState::default(),
            job: Job::Idle,
            logo: None,
            confirm_uninstall: None,
            settings_open: false,
            draft: None,
        }
    }

    fn set_logo(&mut self, ctx: &egui::Context, image: egui::ColorImage) {
        let options = egui::TextureOptions::LINEAR;
        match &mut self.logo {
            Some(texture) => texture.set(image, options),
            None => {
                let name = format!("logo-{}", self.manifest.id);
                self.logo = Some(ctx.load_texture(name, image, options));
            }
        }
    }

    fn settings(&self) -> Option<&WidgetSettings> {
        self.draft
            .as_ref()
            .map(|(draft, _)| draft)
            .or(self.local.settings.as_ref())
    }

    /// Clés qui diffèrent entre ce qui est sur le disque et le brouillon.
    fn changes(&self) -> Vec<(String, Value)> {
        let (Some((draft, _)), Some(saved)) = (&self.draft, &self.local.settings) else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        if draft.look != saved.look {
            changes.push(("look".to_owned(), Value::from(draft.look.key())));
        }
        if draft.theme != saved.theme {
            changes.push(("theme".to_owned(), Value::from(draft.theme.key())));
        }
        for ((setting, new), old) in self
            .manifest
            .settings
            .iter()
            .zip(&draft.toggles)
            .zip(&saved.toggles)
        {
            if new != old {
                changes.push((setting.key.clone(), Value::from(*new)));
            }
        }
        changes
    }

    fn offer(&self) -> Offer {
        let installed = self.local.installed.as_ref().and_then(|i| i.version);
        let latest = match &self.remote {
            RemoteState::Ready(remote) => Some(remote.release.version),
            _ => None,
        };
        version::offer(installed, latest)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    /// Widgets installés : lancer, régler, mettre à jour, désinstaller.
    Mine,
    /// Tous les widgets du catalogue, installés ou non.
    Catalogue,
}

enum AppearanceNote {
    Applied,
    Pending,
    Failed(Vec<String>),
}

pub struct HubApp {
    rows: Vec<Row>,
    tab: Tab,
    worker: Worker,
    config: Config,
    /// Réponses GitHub encore attendues depuis le dernier « Actualiser ».
    pending_remotes: usize,
    appearance_due: Option<Instant>,
    appearance_note: AppearanceNote,
    /// Barre de titre à recolorer (premier affichage, changement de thème).
    recolor_titlebar: bool,
    content_height: f32,
    worker_lost: bool,
    /// Un jeton GitHub est enregistré : le catalogue lit aussi les dépôts privés.
    has_token: bool,
    token_draft: String,
    token_note: Option<(String, bool)>,
}

impl HubApp {
    pub fn new(ctx: &egui::Context, config: Config) -> Self {
        let rows: Vec<Row> = catalog::builtin().iter().map(Row::new).collect();
        Self {
            pending_remotes: rows.len(),
            rows,
            tab: Tab::Mine,
            worker: Worker::spawn(ctx.clone()),
            config,
            appearance_due: None,
            appearance_note: AppearanceNote::Applied,
            recolor_titlebar: true,
            content_height: 0.0,
            worker_lost: false,
            has_token: matches!(secrets::load(), Ok(Some(_))),
            token_draft: String::new(),
            token_note: None,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        loop {
            match self.worker.rx.try_recv() {
                Ok(msg) => self.receive(msg, ctx),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    if !self.worker_lost {
                        self.worker_lost = true;
                        journal::error("worker", "le thread du hub s'est arrêté");
                    }
                    return;
                }
            }
        }
    }

    fn receive(&mut self, msg: Msg, ctx: &egui::Context) {
        match msg {
            Msg::Added(entry) => {
                // Le worker enverra sa release dans la même actualisation.
                self.rows.push(Row::new(&entry));
                self.pending_remotes += 1;
            }
            Msg::Manifest(index, manifest) => self.rows[index].manifest = manifest,
            Msg::Remote(index, remote) => {
                self.pending_remotes = self.pending_remotes.saturating_sub(1);
                self.rows[index].remote = match remote {
                    Ok(remote) => RemoteState::Ready(remote),
                    Err(error) => RemoteState::Failed(error),
                };
            }
            Msg::Logo(index, image) => self.rows[index].set_logo(ctx, image),
            Msg::Local(states) => {
                for (row, state) in self.rows.iter_mut().zip(states) {
                    row.local = state;
                }
            }
            Msg::Stage(index, stage) => self.rows[index].job = Job::Busy(stage),
            Msg::Done(index, result) => {
                let row = &mut self.rows[index];
                // Le brouillon envoyé devient l'état connu ; un brouillon encore en attente
                // (modifié pendant l'écriture) reste pour le prochain envoi.
                if let Some((draft, _)) = row.draft.take_if(|(_, due)| due.is_none())
                    && result.is_ok()
                {
                    row.local.settings = Some(draft);
                }
                self.rows[index].job = match result {
                    Ok(()) => Job::Idle,
                    Err(error) => {
                        journal::error(&self.rows[index].manifest.name, &error);
                        Job::Failed(error)
                    }
                };
            }
            Msg::Appearance(failed) => {
                self.appearance_note = if failed.is_empty() {
                    AppearanceNote::Applied
                } else {
                    AppearanceNote::Failed(failed)
                };
            }
        }
    }

    fn order(&mut self, index: usize, order: Order) {
        self.rows[index].job = Job::Busy(Stage::Working);
        self.rows[index].confirm_uninstall = None;
        self.worker.send(order);
    }

    fn refresh(&mut self) {
        if self.pending_remotes == 0 {
            self.pending_remotes = self.rows.len();
            self.worker.send(Order::Refresh);
        }
    }

    fn set_appearance(&mut self, look: Look, theme: Theme) {
        if (look, theme) == (self.config.look, self.config.theme) {
            return;
        }
        if theme != self.config.theme {
            self.recolor_titlebar = true;
        }
        self.config.look = look;
        self.config.theme = theme;
        self.save_config();
        self.appearance_due = Some(Instant::now() + SETTINGS_DELAY);
        self.appearance_note = AppearanceNote::Pending;
    }

    fn flush_appearance(&mut self, ctx: &egui::Context) {
        let Some(due) = self.appearance_due else {
            return;
        };
        let now = Instant::now();
        if now >= due {
            self.appearance_due = None;
            self.worker
                .send(Order::Appearance(self.config.look, self.config.theme));
        } else {
            ctx.request_repaint_after(due - now);
        }
    }

    fn flush_drafts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for index in 0..self.rows.len() {
            let row = &mut self.rows[index];
            let Some((_, Some(due))) = &row.draft else {
                continue;
            };
            if now < *due {
                ctx.request_repaint_after(*due - now);
                continue;
            }
            if matches!(row.job, Job::Busy(_)) {
                ctx.request_repaint_after(Duration::from_millis(300));
                continue;
            }
            let changes = row.changes();
            if changes.is_empty() {
                row.draft = None;
                continue;
            }
            if let Some((_, due)) = &mut row.draft {
                *due = None;
            }
            row.job = Job::Busy(Stage::Working);
            self.worker.send(Order::Configure(index, changes));
        }
    }

    fn edit_settings(&mut self, index: usize, edit: impl FnOnce(&mut WidgetSettings)) {
        let row = &mut self.rows[index];
        let Some(mut settings) = row.settings().cloned() else {
            return;
        };
        edit(&mut settings);
        row.draft = Some((settings, Some(Instant::now() + SETTINGS_DELAY)));
    }

    fn remember_position(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let Some(outer) = ctx.input(|i| i.viewport().outer_rect) else {
            return;
        };
        let (x, y) = (Some(outer.min.x.round()), Some(outer.min.y.round()));
        if (x, y) != (self.config.x, self.config.y) {
            self.config.x = x;
            self.config.y = y;
            self.save_config();
        }
    }

    fn save_config(&self) {
        if let Err(error) = self.config.save() {
            journal::error("config non enregistrée", error);
        }
    }
}

impl eframe::App for HubApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.flush_appearance(ctx);
        self.flush_drafts(ctx);
        // Le bouton « Désinstaller » repasse seul à l'état normal.
        let now = Instant::now();
        for row in &mut self.rows {
            if let Some(asked) = row.confirm_uninstall {
                let left = CONFIRM_WINDOW.saturating_sub(now - asked);
                if left.is_zero() {
                    row.confirm_uninstall = None;
                } else {
                    ctx.request_repaint_after(left);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let theme = self.config.theme;
        if std::mem::take(&mut self.recolor_titlebar) {
            titlebar::paint(frame, theme.window());
        }
        self.remember_position(ui.ctx());
        ui.painter()
            .rect_filled(ui.max_rect(), CornerRadius::ZERO, theme.window());

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let area = ui.max_rect();
                let painter = ui.painter().clone();
                let mut pen = Pen {
                    painter: &painter,
                    left: area.left() + style::PADDING.x,
                    right: area.right() - style::PADDING.x,
                    y: area.top() + style::PADDING.y,
                    theme,
                };
                self.header(ui, &mut pen);
                match self.tab {
                    Tab::Mine => self.mine(ui, &mut pen),
                    Tab::Catalogue => self.catalogue(ui, &mut pen),
                }

                // Le contenu est peint à la main : on réserve sa hauteur pour que la barre
                // de défilement sache jusqu'où aller.
                let height = pen.y - area.top() + style::PADDING.y;
                if (height - self.content_height).abs() > 0.5 {
                    self.content_height = height;
                    ui.ctx().request_repaint();
                }
                ui.allocate_rect(
                    Rect::from_min_size(area.min, Vec2::new(area.width(), height)),
                    Sense::hover(),
                );
            });
    }
}

// ——— Dessin ———

impl HubApp {
    fn header(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        let top = pen.y;
        let mut x = pen.left;
        for (tab, label) in [(Tab::Mine, "Mes widgets"), (Tab::Catalogue, "Catalogue")] {
            let kind = if self.tab == tab {
                Pill::Selected
            } else {
                Pill::Quiet
            };
            let r = pen.pill(ui, Pos2::new(x, top), label, kind, true);
            r.widget_info(|| WidgetInfo::selected(Role::Tab, true, self.tab == tab, label));
            x = r.rect.right() + 6.0;
            if r.clicked() {
                self.tab = tab;
            }
        }
        pen.y = top + Pen::PILL_HEIGHT + 14.0;

        let refreshing = self.pending_remotes > 0;
        let label = if refreshing {
            "Lecture de GitHub…"
        } else {
            "Actualiser"
        };
        let refresh = pen.text_button(
            ui,
            Pos2::new(pen.right, top + Pen::PILL_HEIGHT / 2.0),
            label,
            !refreshing,
        );
        if refresh.clicked() {
            self.refresh();
        }

        let updates = self
            .rows
            .iter()
            .filter(|row| matches!(row.offer(), Offer::Update { .. }))
            .count();
        let installed = self
            .rows
            .iter()
            .filter(|row| row.local.installed.is_some())
            .count();
        let summary = match (installed, updates) {
            _ if self.worker_lost => "Le hub ne répond plus : relance-le".to_owned(),
            (0, _) => format!("{} widgets disponibles, aucun installé", self.rows.len()),
            (n, 0) => format!("{n} sur {} installés, tout est à jour", self.rows.len()),
            (n, 1) => format!("{n} sur {} installés, 1 mise à jour", self.rows.len()),
            (n, u) => format!("{n} sur {} installés, {u} mises à jour", self.rows.len()),
        };
        let color = if self.worker_lost {
            style::ALERT
        } else {
            style::TEXT
        };
        pen.line(&summary, style::BODY_SIZE, color);
    }

    /// Onglet « Mes widgets » : les lignes des widgets installés, puis le rendu commun.
    fn mine(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        let installed: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.rows[i].local.installed.is_some())
            .collect();
        if installed.is_empty() {
            pen.rule();
            pen.wrapped(
                "Aucun widget installé pour l'instant.",
                style::BODY_SIZE,
                style::TEXT_DIM,
                1,
            );
            pen.y += 6.0;
            let r = pen.pill(
                ui,
                Pos2::new(pen.left, pen.y),
                "Ouvrir le catalogue",
                Pill::Primary,
                true,
            );
            if r.clicked() {
                self.tab = Tab::Catalogue;
            }
            pen.y += Pen::PILL_HEIGHT;
            return;
        }
        for index in installed {
            pen.rule();
            self.row(ui, pen, index);
        }
        pen.rule();
        self.footer(ui, pen);
    }

    /// Onglet « Catalogue » : une carte par widget, sur deux colonnes si la place le permet.
    fn catalogue(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        pen.y += 4.0;
        let gap = 12.0;
        let space = pen.right - pen.left;
        let columns = if space >= 2.0 * style::CARD_MIN_WIDTH + gap {
            2
        } else {
            1
        };
        let width = (space - gap * (columns - 1) as f32) / columns as f32;
        for slot in 0..self.rows.len() {
            let at = Pos2::new(
                pen.left + (slot % columns) as f32 * (width + gap),
                pen.y + (slot / columns) as f32 * (style::CARD_HEIGHT + gap),
            );
            let rect = Rect::from_min_size(at, Vec2::new(width, style::CARD_HEIGHT));
            self.card(ui, pen, slot, rect);
        }
        let lines = self.rows.len().div_ceil(columns);
        pen.y += lines as f32 * (style::CARD_HEIGHT + gap) - gap;
        pen.rule();
        self.private_repos(ui, pen);
    }

    /// Jeton GitHub : sans lui, le catalogue ne voit que les dépôts publics.
    fn private_repos(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        pen.label("Dépôts privés");
        if self.has_token {
            pen.wrapped(
                "Jeton GitHub enregistré dans le Gestionnaire d'identification de Windows : \
                 le catalogue montre aussi tes widgets en dépôt privé.",
                style::SMALL_SIZE,
                style::TEXT_DIM,
                3,
            );
            pen.y += 4.0;
            let r = pen.pill(
                ui,
                Pos2::new(pen.left, pen.y),
                "Retirer le jeton",
                Pill::Danger,
                true,
            );
            pen.y += Pen::PILL_HEIGHT + 6.0;
            if r.clicked() {
                match secrets::forget() {
                    Ok(()) => {
                        self.has_token = false;
                        self.token_note = Some(("Jeton retiré".to_owned(), false));
                        self.send_token(None);
                    }
                    Err(error) => {
                        self.token_note = Some((format!("Jeton non retiré : {error}"), true));
                    }
                }
            }
        } else {
            pen.wrapped(
                "Pour voir tes widgets en dépôt privé, colle un jeton GitHub à accès fin, \
                 limité à tes dépôts de widgets, en lecture seule sur Contents. Il reste \
                 dans le Gestionnaire d'identification de Windows, jamais dans un fichier.",
                style::SMALL_SIZE,
                style::TEXT_DIM,
                4,
            );
            pen.y += 4.0;
            let save_width = pen.pill_width("Enregistrer");
            let field = Rect::from_min_max(
                Pos2::new(pen.left, pen.y),
                Pos2::new(pen.right - save_width - 8.0, pen.y + Pen::PILL_HEIGHT),
            );
            ui.put(
                field,
                egui::TextEdit::singleline(&mut self.token_draft)
                    .password(true)
                    .hint_text("github_pat_…")
                    .font(FontId::proportional(style::SMALL_SIZE))
                    .desired_width(field.width()),
            );
            let ready = !self.token_draft.trim().is_empty();
            let r = pen.pill(
                ui,
                Pos2::new(field.right() + 8.0, pen.y),
                "Enregistrer",
                Pill::Primary,
                ready,
            );
            pen.y += Pen::PILL_HEIGHT + 6.0;
            if r.clicked() {
                let token = self.token_draft.trim().to_owned();
                match secrets::save(&token) {
                    Ok(()) => {
                        self.token_draft.clear();
                        self.has_token = true;
                        self.token_note =
                            Some(("Jeton enregistré, lecture de GitHub…".to_owned(), false));
                        self.send_token(Some(token));
                    }
                    Err(error) => {
                        self.token_note = Some((format!("Jeton non enregistré : {error}"), true));
                    }
                }
            }
        }
        if let Some((note, alert)) = &self.token_note {
            let color = if *alert {
                style::ALERT
            } else {
                style::TEXT_DIM
            };
            pen.wrapped(note, style::SMALL_SIZE, color, 2);
        }
    }

    fn send_token(&mut self, token: Option<String>) {
        self.pending_remotes = self.rows.len();
        self.worker.send(Order::Token(token));
    }

    fn card(&mut self, ui: &mut egui::Ui, pen: &Pen, index: usize, rect: Rect) {
        let theme = pen.theme;
        pen.painter.rect(
            rect,
            CornerRadius::same(style::CARD_RADIUS),
            theme.cell_empty(),
            Stroke::new(1.0, style::RIM),
            StrokeKind::Inside,
        );
        let inner = rect.shrink(16.0);
        let row = &self.rows[index];
        let logo = Rect::from_min_size(inner.min, Vec2::splat(style::CARD_LOGO));
        if let Some(texture) = &row.logo {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            pen.painter.image(texture.id(), logo, uv, Color32::WHITE);
        }
        let mut col = Pen {
            painter: pen.painter,
            left: inner.left(),
            right: inner.right(),
            y: logo.bottom() + 12.0,
            theme,
        };
        col.line(&row.manifest.name, style::NAME_SIZE, style::TEXT);
        col.y -= 2.0;
        col.wrapped(&row.manifest.summary, style::SMALL_SIZE, style::TEXT_DIM, 3);

        // Bas de carte : état sur une ligne, puis le bouton.
        let offer = row.offer();
        let button_y = inner.bottom() - Pen::PILL_HEIGHT;
        col.y = button_y - 24.0;
        let (status, color) = match &row.job {
            Job::Busy(stage) => (stage_text(stage), style::TEXT),
            Job::Failed(error) => (error.clone(), style::ALERT),
            Job::Idle => card_status(offer, &row.remote, theme),
        };
        col.line(&status, style::SMALL_SIZE, color);

        let busy = matches!(row.job, Job::Busy(_));
        let installed = row.local.installed.is_some();
        let confirming = row.confirm_uninstall.is_some();
        let at = Pos2::new(inner.left(), button_y);
        let primary = match offer {
            Offer::Install(_) => Some("Installer"),
            Offer::Update { .. } => Some("Mettre à jour"),
            _ => None,
        };
        if let Some(label) = primary
            && col.pill(ui, at, label, Pill::Primary, !busy).clicked()
        {
            self.order(index, Order::Install(index));
        }
        // Désinstaller à droite, avec le même second clic que dans Mes widgets.
        if installed {
            let (label, kind) = if confirming {
                ("Confirmer", Pill::Danger)
            } else {
                ("Désinstaller", Pill::Quiet)
            };
            let width = col.pill_width(label);
            let r = col.pill(
                ui,
                Pos2::new(inner.right() - width, button_y),
                label,
                kind,
                !busy,
            );
            if r.clicked() {
                if confirming {
                    self.order(index, Order::Uninstall(index));
                } else {
                    self.rows[index].confirm_uninstall = Some(Instant::now());
                }
            }
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, pen: &mut Pen, index: usize) {
        let top = pen.y;
        let theme = pen.theme;

        // Logo à gauche, sans tuile : la silhouette libre est la convention Windows.
        let logo_rect =
            Rect::from_min_size(Pos2::new(pen.left, top), Vec2::splat(style::LOGO_SIZE));
        if let Some(texture) = &self.rows[index].logo {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            pen.painter
                .image(texture.id(), logo_rect, uv, Color32::WHITE);
        }

        // Colonne de droite.
        let mut col = Pen {
            painter: pen.painter,
            left: logo_rect.right() + 18.0,
            right: pen.right,
            y: top - 2.0,
            theme,
        };
        let row = &self.rows[index];
        let offer = row.offer();
        col.line(&row.manifest.name, style::NAME_SIZE, style::TEXT);
        col.y -= 2.0;
        col.wrapped(&row.manifest.summary, style::SMALL_SIZE, style::TEXT_DIM, 2);
        col.y += 4.0;

        match &row.job {
            Job::Busy(stage) => col.progress(stage),
            Job::Failed(error) => col.wrapped(error, style::SMALL_SIZE, style::ALERT, 3),
            Job::Idle => {
                let (text, color) = status_line(offer, &row.remote, row.local.running, theme);
                col.wrapped(&text, style::SMALL_SIZE, color, 2);
            }
        }
        col.y += 8.0;

        let busy = matches!(row.job, Job::Busy(_));
        let installed = row.local.installed.is_some();
        let running = row.local.running;
        let autostart = row.local.autostart;
        let confirming = row.confirm_uninstall.is_some();
        let mut x = col.left;
        let line_y = col.y;
        let mut clicked: Option<Order> = None;

        let primary = match offer {
            Offer::Install(_) => Some("Installer"),
            Offer::Update { .. } => Some("Mettre à jour"),
            _ => None,
        };
        if let Some(label) = primary {
            let r = col.pill(ui, Pos2::new(x, line_y), label, Pill::Primary, !busy);
            x = r.rect.right() + 8.0;
            if r.clicked() {
                clicked = Some(Order::Install(index));
            }
        }
        if installed {
            let (label, order) = if running {
                ("Arrêter", Order::Stop(index))
            } else {
                ("Lancer", Order::Launch(index))
            };
            let r = col.pill(ui, Pos2::new(x, line_y), label, Pill::Secondary, !busy);
            x = r.rect.right() + 8.0;
            if r.clicked() {
                clicked = Some(order);
            }
            let open = self.rows[index].settings_open;
            let kind = if open { Pill::Selected } else { Pill::Quiet };
            if col
                .pill(ui, Pos2::new(x, line_y), "Réglages", kind, true)
                .clicked()
            {
                self.rows[index].settings_open = !open;
            }
            let (label, kind) = if confirming {
                ("Confirmer", Pill::Danger)
            } else {
                ("Désinstaller", Pill::Quiet)
            };
            let width = col.pill_width(label);
            let r = col.pill(ui, Pos2::new(col.right - width, line_y), label, kind, !busy);
            if r.clicked() {
                if confirming {
                    clicked = Some(Order::Uninstall(index));
                } else {
                    self.rows[index].confirm_uninstall = Some(Instant::now());
                }
            }
        }
        col.y = line_y + Pen::PILL_HEIGHT + 10.0;

        if installed {
            let r = col.switch(ui, "Démarrer avec Windows", autostart, !busy);
            if r.clicked() {
                clicked = Some(Order::Autostart(index, !autostart));
            }
        }

        if let Some(order) = clicked {
            self.order(index, order);
        }
        if installed && self.rows[index].settings_open {
            self.settings_panel(ui, &mut col, index);
        }
        pen.y = col.y.max(logo_rect.bottom());
    }

    /// Réglages d'un seul widget : rendu, couleur, puis ses interrupteurs à lui.
    fn settings_panel(&mut self, ui: &mut egui::Ui, col: &mut Pen, index: usize) {
        let Some(settings) = self.rows[index].settings().cloned() else {
            return;
        };
        col.y += 6.0;
        let salt = self.rows[index].manifest.id.clone();
        let (look, theme) = look_and_theme(ui, col, &salt, settings.look, settings.theme, false);
        if (look, theme) != (settings.look, settings.theme) {
            self.edit_settings(index, |s| {
                s.look = look;
                s.theme = theme;
            });
        }
        let labels: Vec<String> = self.rows[index]
            .manifest
            .settings
            .iter()
            .map(|s| s.label.clone())
            .collect();
        for (i, label) in labels.iter().enumerate() {
            let on = settings.toggles.get(i).copied().unwrap_or(false);
            if col.switch(ui, label, on, true).clicked() {
                self.edit_settings(index, |s| {
                    if let Some(toggle) = s.toggles.get_mut(i) {
                        *toggle = !on;
                    }
                });
            }
        }
        if self.rows[index].draft.is_some() {
            col.wrapped(
                "Enregistré dans un instant, le widget sera relancé s'il tourne",
                style::SMALL_SIZE,
                style::TEXT_DIM,
                2,
            );
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        pen.label("Même rendu pour tous les widgets");

        let (look, theme) =
            look_and_theme(ui, pen, "tous", self.config.look, self.config.theme, true);
        let (note, color) = match &self.appearance_note {
            AppearanceNote::Applied => (
                "Écrit chez chaque widget installé, qui est relancé s'il tourne".to_owned(),
                style::TEXT_DIM,
            ),
            AppearanceNote::Pending => (
                "Application aux widgets dans un instant…".to_owned(),
                style::TEXT_DIM,
            ),
            AppearanceNote::Failed(names) => (
                format!("Pas appliqué à {} : voir hub.log", names.join(", ")),
                style::ALERT,
            ),
        };
        pen.wrapped(&note, style::SMALL_SIZE, color, 2);
        pen.y -= 6.0;

        self.set_appearance(look, theme);
    }
}

/// Rendu (classique ou verre liquide) puis les six couleurs. `one_line` : pastilles à
/// droite des boutons ; sinon sur la ligne suivante, pour une colonne étroite.
fn look_and_theme(
    ui: &mut egui::Ui,
    pen: &mut Pen,
    salt: &str,
    mut look: Look,
    mut theme: Theme,
    one_line: bool,
) -> (Look, Theme) {
    let mut x = pen.left;
    for option in Look::ALL {
        let kind = if option == look {
            Pill::Selected
        } else {
            Pill::Quiet
        };
        let r = pen.pill(ui, Pos2::new(x, pen.y), option.label(), kind, true);
        x = r.rect.right() + 6.0;
        if r.clicked() {
            look = option;
        }
    }
    let radius = 9.0;
    let step = 2.0 * radius + 10.0;
    let (first_x, center_y) = if one_line {
        (
            pen.right - radius - step * (Theme::ALL.len() - 1) as f32,
            pen.y + Pen::PILL_HEIGHT / 2.0,
        )
    } else {
        pen.y += Pen::PILL_HEIGHT + 8.0;
        (pen.left + radius + 4.0, pen.y + radius + 4.0)
    };
    for (i, option) in Theme::ALL.into_iter().enumerate() {
        let center = Pos2::new(first_x + step * i as f32, center_y);
        let hit = Rect::from_center_size(center, Vec2::splat(step));
        let r = ui
            .interact(hit, ui.scope_id().with(("theme", salt, i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(option.label());
        r.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, true, option == theme, option.label())
        });
        pen.painter.circle_filled(center, radius, option.swatch());
        pen.painter
            .circle_stroke(center, radius, Stroke::new(1.0, style::RIM));
        if option == theme {
            pen.painter
                .circle_stroke(center, radius + 3.5, Stroke::new(1.5, style::TEXT));
        } else if r.hovered() || r.has_focus() {
            pen.painter
                .circle_stroke(center, radius + 3.5, Stroke::new(1.0, style::TEXT_DIM));
        }
        if r.clicked() {
            theme = option;
        }
    }
    pen.y = if one_line {
        pen.y + Pen::PILL_HEIGHT + 10.0
    } else {
        center_y + radius + 12.0
    };
    (look, theme)
}

/// État d'une carte du catalogue, sur une ligne.
fn card_status(offer: Offer, remote: &RemoteState, theme: Theme) -> (String, Color32) {
    match (offer, remote) {
        (Offer::Install(v), _) => (format!("Version {v}"), style::TEXT_DIM),
        (Offer::Update { from, to }, _) => {
            (format!("{from} installé · {to} disponible"), theme.accent())
        }
        (Offer::Current(v) | Offer::Installed(v), _) => (format!("{v} installé"), style::TEXT_DIM),
        (Offer::Nothing, RemoteState::Loading) => {
            ("Lecture de la release…".into(), style::TEXT_DIM)
        }
        (Offer::Nothing, RemoteState::Failed(error)) => (error.clone(), style::ALERT),
        (Offer::Nothing, RemoteState::Ready(_)) => {
            ("Pas d'installeur publié".into(), style::TEXT_DIM)
        }
    }
}

fn stage_text(stage: &Stage) -> String {
    match stage {
        Stage::Downloading { received, total } => {
            let percent = (*received as f32 / (*total).max(1) as f32 * 100.0).min(100.0);
            format!("Téléchargement {} %", percent.round())
        }
        Stage::Installing => "Installation…".into(),
        Stage::Uninstalling => "Désinstallation…".into(),
        Stage::Working => "Un instant…".into(),
    }
}

fn status_line(
    offer: Offer,
    remote: &RemoteState,
    running: bool,
    theme: Theme,
) -> (String, Color32) {
    let state = if running { " · lancé" } else { "" };
    match (offer, remote) {
        (Offer::Update { from, to }, _) => (
            format!("{from} installé{state} · {to} disponible"),
            theme.accent(),
        ),
        (Offer::Current(v), _) => (format!("{v} installé{state} · à jour"), style::TEXT_DIM),
        (Offer::Install(v), _) => (format!("Non installé · {v} disponible"), style::TEXT_DIM),
        (Offer::Installed(v), RemoteState::Failed(error)) => {
            (format!("{v} installé{state} · {error}"), style::TEXT_DIM)
        }
        (Offer::Installed(v), _) => (format!("{v} installé{state}"), style::TEXT_DIM),
        (Offer::Nothing, RemoteState::Loading) => {
            ("Lecture de la dernière release…".into(), style::TEXT_DIM)
        }
        (Offer::Nothing, RemoteState::Failed(error)) => (error.clone(), style::ALERT),
        (Offer::Nothing, RemoteState::Ready(_)) => (
            "La release n'a pas d'installeur pour ce widget".into(),
            style::TEXT_DIM,
        ),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pill {
    /// Action principale : pastille pleine, texte couleur du panneau.
    Primary,
    Secondary,
    /// Choix courant d'un sélecteur.
    Selected,
    Quiet,
    Danger,
}

/// Curseur d'écriture qui descend le long du panneau.
struct Pen<'a> {
    painter: &'a egui::Painter,
    left: f32,
    right: f32,
    y: f32,
    theme: Theme,
}

impl Pen<'_> {
    const PILL_HEIGHT: f32 = 28.0;
    const PILL_PAD: f32 = 14.0;

    fn font(size: f32) -> FontId {
        if size > style::BODY_SIZE {
            fonts::medium(size)
        } else {
            FontId::proportional(size)
        }
    }

    /// Libellé de section en capitales espacées, comme dans les widgets.
    fn label(&mut self, text: &str) {
        let mut job = LayoutJob::default();
        job.append(
            &text.to_uppercase(),
            0.0,
            TextFormat {
                font_id: fonts::medium(style::LABEL_SIZE),
                color: style::TEXT_DIM,
                extra_letter_spacing: style::LABEL_SPACING,
                ..Default::default()
            },
        );
        let galley = self.painter.layout_job(job);
        let height = galley.size().y;
        self.painter
            .galley(Pos2::new(self.left, self.y), galley, style::TEXT_DIM);
        self.y += height + 10.0;
    }

    fn line(&mut self, text: &str, size: f32, color: Color32) {
        self.wrapped(text, size, color, 1);
    }

    /// Texte sur `max_rows` lignes au plus, coupé par « … ».
    fn wrapped(&mut self, text: &str, size: f32, color: Color32, max_rows: usize) {
        let mut job = LayoutJob::single_section(
            text.to_owned(),
            TextFormat {
                font_id: Self::font(size),
                color,
                line_height: Some(size * 1.35),
                ..Default::default()
            },
        );
        job.wrap = TextWrapping {
            max_width: (self.right - self.left).max(1.0),
            max_rows,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        let galley = self.painter.layout_job(job);
        let height = galley.size().y;
        self.painter
            .galley(Pos2::new(self.left, self.y), galley, color);
        self.y += height + 4.0;
    }

    fn rule(&mut self) {
        self.y += 8.0;
        self.painter.hline(
            self.left..=self.right,
            self.y,
            Stroke::new(1.0, style::RULE),
        );
        self.y += 18.0;
    }

    /// Dix cases comme les barres de Claude Usage, puis l'étape en texte.
    fn progress(&mut self, stage: &Stage) {
        let fraction = match stage {
            Stage::Downloading { received, total } => {
                Some((*received as f32 / (*total).max(1) as f32 * 100.0).min(100.0))
            }
            Stage::Installing => Some(100.0),
            Stage::Uninstalling | Stage::Working => None,
        };
        let text = stage_text(stage);
        let cell = Vec2::splat(style::CELL);
        let middle = self.y + 8.0;
        let mut x = self.left;
        if let Some(percent) = fraction {
            for index in 0..style::CELLS {
                let rect = Rect::from_min_size(Pos2::new(x, middle - cell.y / 2.0), cell);
                self.painter.rect_filled(
                    rect,
                    style::CELL_RADIUS,
                    self.theme.meter_cell(style::cell_fill(percent, index)),
                );
                x += style::CELL + style::CELL_GAP;
            }
            x += 6.0;
        }
        self.painter.text(
            Pos2::new(x, middle),
            Align2::LEFT_CENTER,
            text,
            Self::font(style::SMALL_SIZE),
            style::TEXT,
        );
        self.y += 20.0;
    }

    fn pill_width(&self, label: &str) -> f32 {
        let galley = self.painter.layout_no_wrap(
            label.to_owned(),
            fonts::medium(style::SMALL_SIZE),
            style::TEXT,
        );
        galley.size().x + 2.0 * Self::PILL_PAD
    }

    fn pill(
        &self,
        ui: &mut egui::Ui,
        at: Pos2,
        label: &str,
        kind: Pill,
        enabled: bool,
    ) -> Response {
        let rect = Rect::from_min_size(at, Vec2::new(self.pill_width(label), Self::PILL_HEIGHT));
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut response = ui.interact(
            rect,
            ui.scope_id().with((label, at.x as i32, at.y as i32)),
            sense,
        );
        if enabled {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
        let hot = enabled && (response.hovered() || response.has_focus());
        let radius = CornerRadius::same((Self::PILL_HEIGHT / 2.0) as u8);
        let (fill, text, stroke) = match kind {
            Pill::Primary => (
                if hot {
                    style::TEXT
                } else {
                    self.theme.cell_full()
                },
                self.theme.panel().to_opaque(),
                Stroke::NONE,
            ),
            Pill::Secondary => (
                if hot {
                    self.theme.cell_hover()
                } else {
                    self.theme.cell_empty()
                },
                style::TEXT,
                Stroke::new(1.0, style::RIM),
            ),
            Pill::Selected => (
                self.theme.cell_hover(),
                style::TEXT,
                Stroke::new(1.0, style::RIM),
            ),
            Pill::Quiet => (
                if hot {
                    self.theme.cell_empty()
                } else {
                    Color32::TRANSPARENT
                },
                if hot { style::TEXT } else { style::TEXT_DIM },
                Stroke::NONE,
            ),
            Pill::Danger => (
                Color32::TRANSPARENT,
                style::ALERT,
                Stroke::new(1.0, style::ALERT),
            ),
        };
        let (fill, text) = if enabled {
            (fill, text)
        } else {
            (fill.gamma_multiply(0.5), style::TEXT_FAINT)
        };
        self.painter
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);
        if response.has_focus() {
            self.painter.rect_stroke(
                rect.expand(3.0),
                radius,
                Stroke::new(1.0, style::TEXT_DIM),
                StrokeKind::Outside,
            );
        }
        self.painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            fonts::medium(style::SMALL_SIZE),
            text,
        );
        response
    }

    /// Lien texte aligné à droite sur `right_center`.
    fn text_button(
        &self,
        ui: &mut egui::Ui,
        right_center: Pos2,
        label: &str,
        enabled: bool,
    ) -> Response {
        let galley = self.painter.layout_no_wrap(
            label.to_owned(),
            Self::font(style::SMALL_SIZE),
            style::TEXT,
        );
        let rect =
            Align2::RIGHT_CENTER.anchor_size(right_center, galley.size() + Vec2::new(0.0, 8.0));
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut response = ui.interact(rect, ui.scope_id().with(("lien", label)), sense);
        if enabled {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
        let color = if enabled && (response.hovered() || response.has_focus()) {
            style::TEXT
        } else {
            style::TEXT_DIM
        };
        self.painter.text(
            rect.right_center(),
            Align2::RIGHT_CENTER,
            label,
            Self::font(style::SMALL_SIZE),
            color,
        );
        response
    }

    /// Interrupteur à gauche, libellé à droite ; toute la ligne est cliquable.
    fn switch(&mut self, ui: &mut egui::Ui, label: &str, on: bool, enabled: bool) -> Response {
        let track = Vec2::new(30.0, 18.0);
        let text_x = self.left + track.x + 10.0;
        let galley = self.painter.layout_no_wrap(
            label.to_owned(),
            Self::font(style::SMALL_SIZE),
            style::TEXT,
        );
        let rect = Rect::from_min_size(
            Pos2::new(self.left, self.y),
            Vec2::new(text_x - self.left + galley.size().x, track.y),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut response = ui.interact(
            rect,
            ui.scope_id().with(("interrupteur", label, self.y as i32)),
            sense,
        );
        if enabled {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
        let track_rect = Rect::from_min_size(rect.min, track);
        let radius = CornerRadius::same((track.y / 2.0) as u8);
        let fill = if on {
            self.theme.cell_full()
        } else {
            self.theme.cell_empty()
        };
        self.painter.rect(
            track_rect,
            radius,
            fill,
            Stroke::new(1.0, style::RIM),
            StrokeKind::Inside,
        );
        let knob_x = if on {
            track_rect.right() - track.y / 2.0
        } else {
            track_rect.left() + track.y / 2.0
        };
        let knob = if on {
            self.theme.panel().to_opaque()
        } else {
            style::TEXT_DIM
        };
        self.painter.circle_filled(
            Pos2::new(knob_x, track_rect.center().y),
            track.y / 2.0 - 3.0,
            knob,
        );
        if response.has_focus() {
            self.painter.rect_stroke(
                track_rect.expand(3.0),
                radius,
                Stroke::new(1.0, style::TEXT_DIM),
                StrokeKind::Outside,
            );
        }
        let hot = enabled && response.hovered();
        let color = if hot { style::TEXT } else { style::TEXT_DIM };
        self.painter.galley(
            Pos2::new(text_x, track_rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        self.y += track.y + 4.0;
        response
    }
}
