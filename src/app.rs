use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, TextFormat, Vec2, ViewportCommand, WidgetInfo,
    epaint::RectShape,
    text::{LayoutJob, TextWrapping},
};
use hub_core::catalog::{KNOWN, Known};
use hub_core::manifest::Manifest;
use hub_core::version::{self, Offer};

use crate::backdrop::Backdrop;
use crate::borderless;
use crate::config::Config;
use crate::fonts;
use crate::journal;
use crate::local::LocalState;
use crate::render;
use crate::style::{self, Look, Theme};
use crate::worker::{Msg, Order, Remote, Stage, Worker};

/// Délai entre le dernier clic sur une pastille et l'écriture chez les widgets : parcourir
/// les six thèmes ne relance pas les widgets six fois.
const APPEARANCE_DELAY: Duration = Duration::from_millis(1200);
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
    thumb: Option<egui::TextureHandle>,
    confirm_uninstall: Option<Instant>,
}

impl Row {
    fn new(known: &Known) -> Self {
        Self {
            manifest: known.manifest(),
            remote: RemoteState::Loading,
            local: LocalState::default(),
            job: Job::Idle,
            thumb: None,
            confirm_uninstall: None,
        }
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

enum AppearanceNote {
    Applied,
    Pending,
    Failed(Vec<String>),
}

pub struct HubApp {
    rows: Vec<Row>,
    worker: Worker,
    config: Config,
    /// Réponses GitHub encore attendues depuis le dernier « Actualiser ».
    pending_remotes: usize,
    appearance_due: Option<Instant>,
    appearance_note: AppearanceNote,
    restyle: bool,
    content_height: f32,
    backdrop: Backdrop,
    skin: Skin,
    worker_lost: bool,
}

/// Fond du panneau déjà peint, refait quand la taille, le thème ou le fond capturé
/// changent.
#[derive(Default)]
struct Skin {
    texture: Option<egui::TextureHandle>,
    backdrop: Option<egui::ColorImage>,
    painted: Option<(Vec2, f32, Theme)>,
}

impl Skin {
    fn set_backdrop(&mut self, image: Option<egui::ColorImage>) {
        self.backdrop = image;
        self.painted = None;
    }

    fn texture(&mut self, ctx: &egui::Context, panel: Rect, theme: Theme) -> egui::TextureId {
        let ppp = ctx.pixels_per_point();
        let key = (panel.size(), ppp, theme);
        if self.painted != Some(key) || self.texture.is_none() {
            let size = (panel.size() * ppp).round();
            let radius = style::PANEL_RADIUS.min(panel.height() / 2.0);
            let image = render::panel_image(
                [size.x.max(1.0) as usize, size.y.max(1.0) as usize],
                ppp,
                radius,
                theme,
                self.backdrop.as_ref(),
            );
            match &mut self.texture {
                Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
                None => {
                    self.texture =
                        Some(ctx.load_texture("panneau", image, egui::TextureOptions::NEAREST))
                }
            }
            self.painted = Some(key);
        }
        self.texture
            .as_ref()
            .map_or(egui::TextureId::default(), |t| t.id())
    }
}

impl HubApp {
    pub fn new(ctx: &egui::Context, config: Config) -> Self {
        Self {
            rows: KNOWN.iter().map(Row::new).collect(),
            worker: Worker::spawn(ctx.clone()),
            config,
            pending_remotes: KNOWN.len(),
            appearance_due: None,
            appearance_note: AppearanceNote::Applied,
            restyle: true,
            content_height: style::MIN_HEIGHT,
            backdrop: Backdrop::new(),
            skin: Skin::default(),
            worker_lost: false,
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
            Msg::Manifest(index, manifest) => self.rows[index].manifest = manifest,
            Msg::Remote(index, remote) => {
                self.pending_remotes = self.pending_remotes.saturating_sub(1);
                self.rows[index].remote = match remote {
                    Ok(remote) => RemoteState::Ready(remote),
                    Err(error) => RemoteState::Failed(error),
                };
            }
            Msg::Screenshot(index, image) => {
                let name = format!("capture-{}", self.rows[index].manifest.id);
                let options = egui::TextureOptions::LINEAR;
                match &mut self.rows[index].thumb {
                    Some(texture) => texture.set(image, options),
                    None => self.rows[index].thumb = Some(ctx.load_texture(name, image, options)),
                }
            }
            Msg::Local(states) => {
                for (row, state) in self.rows.iter_mut().zip(states) {
                    row.local = state;
                }
            }
            Msg::Stage(index, stage) => self.rows[index].job = Job::Busy(stage),
            Msg::Done(index, result) => {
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
        if look != self.config.look {
            self.restyle = true;
            if look == Look::Classic {
                self.backdrop.stop();
                self.skin.set_backdrop(None);
            }
        }
        self.config.look = look;
        self.config.theme = theme;
        self.save_config();
        self.appearance_due = Some(Instant::now() + APPEARANCE_DELAY);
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
        if std::mem::take(&mut self.restyle) {
            borderless::apply(frame, self.config.look == Look::Glass);
        }
        self.remember_position(ui.ctx());

        let panel = ui.max_rect();
        let painter = ui.painter().clone();
        let panel_resp = ui.allocate_rect(panel, Sense::click_and_drag());
        if panel_resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        if self.config.look == Look::Glass
            && let Some(image) = self.backdrop.update(ui.ctx(), frame)
        {
            self.skin.set_backdrop(Some(image));
        }
        let texture = self.skin.texture(ui.ctx(), panel, self.config.theme);
        render::panel(&painter, panel, texture);

        let mut pen = Pen {
            painter: &painter,
            left: panel.left() + style::PADDING.x,
            right: panel.right() - style::PADDING.x,
            y: panel.top() + style::PADDING.y,
            theme: self.config.theme,
        };
        self.header(ui, &mut pen);
        for index in 0..self.rows.len() {
            pen.rule();
            self.row(ui, &mut pen, index);
        }
        pen.rule();
        self.footer(ui, &mut pen);

        let measured = pen.y - panel.top() + style::PADDING.y;
        if (measured - self.content_height).abs() > 0.5 {
            self.content_height = measured;
            ui.ctx().request_repaint();
        }
        let wanted = Vec2::new(
            style::WIDTH,
            self.content_height
                .clamp(style::MIN_HEIGHT, style::MAX_HEIGHT),
        )
        .round();
        if (wanted - panel.size()).length() > 1.0 {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::InnerSize(wanted));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

// ——— Dessin ———

impl HubApp {
    fn header(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        let top = pen.y;
        pen.label("Widgets");

        let size = Vec2::splat(22.0);
        let close = Rect::from_min_size(Pos2::new(pen.right - size.x, top - 4.0), size);
        if glyph_button(ui, pen, close, "×", "Fermer le hub").clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        let minimize = close.translate(Vec2::new(-size.x - 4.0, 0.0));
        if glyph_button(ui, pen, minimize, "–", "Réduire").clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        let refreshing = self.pending_remotes > 0;
        let label = if refreshing {
            "Lecture de GitHub…"
        } else {
            "Actualiser"
        };
        let refresh = pen.text_button(
            ui,
            Pos2::new(minimize.left() - 10.0, minimize.center().y),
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

    fn row(&mut self, ui: &mut egui::Ui, pen: &mut Pen, index: usize) {
        let top = pen.y;
        let theme = pen.theme;

        // Capture à gauche, proportions d'origine, hauteur bornée.
        let thumb_w = style::THUMB_WIDTH;
        let thumb_h = self.rows[index]
            .thumb
            .as_ref()
            .map(|t| {
                let [w, h] = t.resolution();
                thumb_w * h as f32 / w.max(1) as f32
            })
            .unwrap_or(thumb_w * 0.75)
            .clamp(48.0, 120.0);
        let thumb_rect = Rect::from_min_size(Pos2::new(pen.left, top), Vec2::new(thumb_w, thumb_h));
        let corner = CornerRadius::same(style::THUMB_RADIUS as u8);
        match &self.rows[index].thumb {
            Some(texture) => {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                pen.painter.add(
                    RectShape::filled(thumb_rect, corner, Color32::WHITE)
                        .with_texture(texture.id(), uv),
                );
            }
            None => {
                pen.painter
                    .rect_filled(thumb_rect, corner, theme.cell_empty());
            }
        }

        // Colonne de droite.
        let mut col = Pen {
            painter: pen.painter,
            left: thumb_rect.right() + 16.0,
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
            if r.clicked() {
                clicked = Some(order);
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
        pen.y = col.y.max(thumb_rect.bottom());
    }

    fn footer(&mut self, ui: &mut egui::Ui, pen: &mut Pen) {
        pen.label("Apparence");
        let mut look = self.config.look;
        let mut theme = self.config.theme;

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

        // Pastilles alignées à droite, sur la même ligne que le choix du rendu.
        let radius = 9.0;
        let step = 2.0 * radius + 10.0;
        let center_y = pen.y + Pen::PILL_HEIGHT / 2.0;
        let first_x = pen.right - radius - step * (Theme::ALL.len() - 1) as f32;
        for (i, option) in Theme::ALL.into_iter().enumerate() {
            let center = Pos2::new(first_x + step * i as f32, center_y);
            let hit = Rect::from_center_size(center, Vec2::splat(step));
            let r = ui
                .interact(hit, ui.scope_id().with(("theme", i)), Sense::click())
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
        pen.y += Pen::PILL_HEIGHT + 10.0;

        let (note, color) = match &self.appearance_note {
            AppearanceNote::Applied => (
                "Le hub et les widgets installés partagent ce rendu".to_owned(),
                style::TEXT_DIM,
            ),
            AppearanceNote::Pending => ("Application aux widgets…".to_owned(), style::TEXT_DIM),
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
        let (fraction, text) = match stage {
            Stage::Downloading { received, total } => {
                let percent = (*received as f32 / (*total).max(1) as f32 * 100.0).min(100.0);
                (
                    Some(percent),
                    format!("Téléchargement {} %", percent.round()),
                )
            }
            Stage::Installing => (Some(100.0), "Installation…".into()),
            Stage::Uninstalling => (None, "Désinstallation…".into()),
            Stage::Working => (None, "Un instant…".into()),
        };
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

fn glyph_button(ui: &mut egui::Ui, pen: &Pen, rect: Rect, glyph: &str, name: &str) -> Response {
    let response = ui
        .interact(rect, ui.scope_id().with(("glyphe", name)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let hot = response.hovered() || response.has_focus();
    if hot {
        pen.painter
            .circle_filled(rect.center(), rect.width() / 2.0, pen.theme.cell_empty());
    }
    pen.painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(16.0),
        if hot { style::TEXT } else { style::TEXT_DIM },
    );
    response
}
