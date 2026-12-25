use super::*;

pub(super) const BACKGROUND: Color32 = Color32::from_rgb(18, 20, 23);
pub(super) const PANEL: Color32 = Color32::from_rgb(24, 27, 31);
pub(super) const FIELD: Color32 = Color32::from_rgb(16, 18, 21);
pub(super) const BORDER: Color32 = Color32::from_rgb(44, 49, 56);
pub(super) const TEXT: Color32 = Color32::from_rgb(236, 239, 243);
pub(super) const MUTED: Color32 = Color32::from_rgb(169, 178, 189);
pub(super) const BLUE: Color32 = Color32::from_rgb(108, 181, 238);
pub(super) const ACTIVE: Color32 = Color32::from_rgb(31, 54, 74);
pub(super) const CARD: Color32 = Color32::from_rgb(27, 31, 36);

pub(super) fn install_system_font_fallbacks(ctx: &egui::Context) {
    let paths: &[(&str, &[&str])] = if cfg!(target_os = "linux") {
        &[
            ("System CJK", &["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"]),
            ("System symbols", &["/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]),
        ]
    } else if cfg!(target_os = "macos") {
        &[("System CJK", &["/System/Library/Fonts/PingFang.ttc", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"])]
    } else {
        &[("System CJK", &["C:/Windows/Fonts/msyh.ttc"]), ("System symbols", &["C:/Windows/Fonts/seguisym.ttf"])]
    };
    let mut fonts = egui::FontDefinitions::default();
    for (name, choices) in paths {
        if let Some(data) = choices.iter().find_map(|path| std::fs::read(path).ok()) {
            fonts.font_data.insert((*name).into(), egui::FontData::from_owned(data).into());
            fonts.families.entry(egui::FontFamily::Proportional).or_default().push((*name).into());
        }
    }
    ctx.set_fonts(fonts);
}

pub(super) fn camera_editor(ui: &mut egui::Ui, camera: &mut String) {
    ui.add(
        text_area(camera)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .char_limit(500)
            .hint_text("Framing, angle and movement"),
    );

}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum ShotMedia {
    Image,
    #[default]
    Video,
    Audio,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum StoryboardView {
    #[default]
    Board,
    ProductionCanvas,
    Generations,
}

#[derive(Clone, PartialEq)]
pub(super) enum CardSurface {
    Library,
    Storyboard(String),
    Graph { board: String, node: String },
}

#[derive(PartialEq)]
pub(super) struct CardVideo {
    pub(super) project: String,
    pub(super) asset: String,
    pub(super) surface: CardSurface,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ShotDockTab {
    Chat,
    #[default]
    Regenerate,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsTab {
    #[default]
    General,
    Agent,
}

#[derive(Default)]
pub(super) struct UiState {
    pub story: crate::storyworld::StoryUi,
    pub boards: crate::board_library::BoardUi,
    pub canvas_media: crate::canvas_media::State,
    pub studio_nodes: crate::studio_node::NodeControls,
    pub regen: Option<(String, String)>,
    pub agent_open: bool,
    pub active_dock: ShotDockTab,
    pub agent_thread: Option<String>,
    pub library_selection: Option<String>,
    pub parked_regen: std::collections::BTreeMap<(String, String, String), crate::regenerate::ComposerSnapshot>,
    pub scene_audio: Option<String>,
    pub focus_audio_settings: bool,
    pub submit_draft: Option<String>,
    pub composer: Option<crate::regenerate::ComposerSnapshot>,
    pub regen_seed: Option<crate::regenerate::ComposerSnapshot>,
    pub shot_media: ShotMedia,
    pub storyboard_view: StoryboardView,
    pub settings_open: bool,
    pub shot_search: String,
    pub preview_output: Option<(String, String)>,
    pub card_video: Option<CardVideo>,
    pub drawer_opened: Option<f64>,
    pub settings_tab: SettingsTab,
    pub reduce_motion: bool,
}

pub(super) fn install_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(13.));
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(12.));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(21.));
    style.spacing.item_spacing = Vec2::new(8., 8.);
    style.spacing.button_padding = Vec2::new(10., 6.);
    style.spacing.interact_size = Vec2::splat(CONTROL_HEIGHT);
    style.spacing.text_edit_width = 260.;
    style.spacing.combo_width = 184.;
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BACKGROUND;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = FIELD;
    style.visuals.faint_bg_color = PANEL;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = ACTIVE;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, BLUE);
    style.visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.window_corner_radius = 9.into();
    style.animation_time = 0.15;
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.corner_radius = 5.into();
        widget.bg_stroke = Stroke::new(1.0_f32, BORDER);
        widget.fg_stroke = Stroke::new(1.5_f32, TEXT);
        widget.expansion = 0.;
    }
    style.visuals.widgets.noninteractive.bg_fill = PANEL;
    style.visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    style.visuals.widgets.inactive.bg_fill = CARD;
    style.visuals.widgets.inactive.weak_bg_fill = CARD;
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(43, 50, 59);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(43, 50, 59);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MUTED);
    style.visuals.widgets.active.bg_fill = ACTIVE;
    style.visuals.widgets.active.weak_bg_fill = ACTIVE;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, BLUE);
    style.visuals.widgets.open = style.visuals.widgets.active;
    ctx.set_style(style);
}

fn panel_frame() -> egui::Frame {
    egui::Frame::new().fill(PANEL).inner_margin(16)
}

pub(super) fn media_card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(7)
        .inner_margin(8)
}

pub(super) fn gallery_columns(width: f32, target: f32) -> (usize, f32) {
    let columns = ((width + 16.) / (target + 16.)).floor().max(1.) as usize;
    (
        columns,
        ((width - 16. * (columns - 1) as f32) / columns as f32).max(1.),
    )
}

/// Reserve a stable frame while loading. Keep wide and portrait references centered.
pub(super) fn reference_preview(ui: &mut egui::Ui, path: &str, size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 4, FIELD);
    paint_reference(ui, path, rect);
    response
}

pub(super) fn paint_reference(ui: &egui::Ui, path: &str, frame: Rect) {
    paint_thumbnail(ui, path, frame);
}

pub(super) fn list_graph_switch(ui: &mut egui::Ui, graph: &mut bool) -> bool {
    let old = *graph;
    if control_chip(ui, "List", !*graph).clicked() {
        *graph = false;
    }
    if control_chip(ui, "Graph", *graph).clicked() {
        *graph = true;
    }
    *graph != old
}

pub(super) fn paint_canvas_card(
    painter: &egui::Painter,
    rect: Rect,
    zoom: f32,
    selected: bool,
    fill: Color32,
) {
    painter.rect_filled(rect, 12. * zoom, if selected && fill == CARD { ACTIVE } else { fill });
    painter.rect_stroke(
        rect,
        12. * zoom,
        Stroke::new(if selected { 3.0_f32 } else { 1.0_f32 }, if selected { BLUE } else { BORDER }),
        if selected { egui::StrokeKind::Outside } else { egui::StrokeKind::Inside },
    );
}

pub(super) fn paint_canvas_image(ui: &egui::Ui, path: &str, frame: Rect) {
    paint_thumbnail(ui, path, frame);
}

pub(super) fn canvas_image_size(ctx: &egui::Context, path: &std::path::Path, width: f32) -> Vec2 {
    let (w, h) = crate::thumbnails::dimensions(ctx, path).unwrap_or((16, 9));
    Vec2::new(width, width * h.max(1) as f32 / w.max(1) as f32)
}

fn paint_thumbnail(ui: &egui::Ui, path: &str, frame: Rect) {
    if !ui.is_rect_visible(frame) || !frame.is_positive() {
        return;
    }
    let image = crate::thumbnails::image(path)
        .fit_to_exact_size(frame.size())
        .maintain_aspect_ratio(true)
        .corner_radius(4);
    match image.load_for_size(ui.ctx(), frame.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let size = image.calc_size(frame.size(), Some(texture.size));
            let fitted = Rect::from_center_size(frame.center(), size).intersect(frame);
            egui::paint_texture_at(ui.painter(), fitted, image.image_options(), &texture);
        }
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            if ui.visuals().image_loading_spinners {
                egui::Spinner::new().paint_at(ui, frame);
            }
        }
        Err(_) => image.paint_at(ui, frame),
    }
}

pub(super) fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE))
        .fill(Color32::from_rgb(26, 88, 132))
        .min_size(Vec2::new(88., 34.))
}

fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(primary_button(text))
}

fn breadcrumb_item(ui: &mut egui::Ui, title: &str, width: f32, current: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(7., 14.), egui::Sense::hover());
    ui.painter().line(
        vec![
            rect.center() + Vec2::new(-1.5, -3.),
            rect.center() + Vec2::new(1.5, 0.),
            rect.center() + Vec2::new(-1.5, 3.),
        ],
        Stroke::new(1.0_f32, MUTED),
    );
    let text = RichText::new(title)
        .size(12.)
        .color(if current { TEXT } else { MUTED });
    ui.add_sized([width, 19.], egui::Label::new(text).truncate())
        .on_hover_text(title);
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(text).size(13.).color(MUTED));
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Board,
    Concepts,
    Generate,
    Library,
    Sequence,
    Settings,
    Outline,
    Inspector,
    Image,
    Close,
    Back,
    Forward,
    Agent,
    Import,
    Play,
    More,
    Audio,
    Trash,
    Plus,
    Check,
    Clock,
    Warning,
    History,
}

/// One optical grid and stroke weight across the desktop chrome. The icons
/// follow the FigCraft roles: film, edit tracks, relationships, folder, gear.
pub(super) fn paint_icon(p: &egui::Painter, center: Pos2, icon: Icon, color: Color32, scale: f32) {
    let stroke = Stroke::new(1.4_f32, color);
    let point = |x: f32, y: f32| center + Vec2::new(x, y) * scale;
    let path = |points: &[(f32, f32)]| {
        p.line(points.iter().map(|&(x, y)| point(x, y)).collect(), stroke);
    };
    let box_at = |a: (f32, f32), b: (f32, f32)| {
        p.rect_stroke(
            Rect::from_min_max(point(a.0, a.1), point(b.0, b.1)),
            2,
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    let circle = |x, y, radius| p.circle_stroke(point(x, y), radius * scale, stroke);
    match icon {
        Icon::Clock => {
            circle(0., 0., 7.);
            path(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        Icon::Warning => {
            path(&[(0., -7.5), (8., 6.5), (-8., 6.5), (0., -7.5)]);
            path(&[(0., -2.5), (0., 1.)]);
            p.circle_filled(point(0., 3.5), scale * 0.85, color);
        }
        Icon::History => {
            path(&[(-7., -6.), (-7., -2.), (-3., -2.)]);
            path(&[(-7., -2.), (-4.5, -6.), (0., -7.), (5., -5.),
                (7., 0.), (5., 5.), (0., 7.), (-4.5, 5.)]);
            path(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        Icon::Trash => {
            path(&[(-7., -5.), (7., -5.)]);
            path(&[(-3., -5.), (-3., -8.), (3., -8.), (3., -5.)]);
            path(&[(-5., -4.), (-4., 7.), (4., 7.), (5., -4.)]);
            path(&[(-2., -2.), (-2., 4.)]);
            path(&[(2., -2.), (2., 4.)]);
        }
        Icon::Plus => {
            path(&[(-6., 0.), (6., 0.)]);
            path(&[(0., -6.), (0., 6.)]);
        }
        Icon::Check => path(&[(-6., 0.), (-2., 4.), (6., -4.)]),
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![point(-4., -6.), point(6., 0.), point(-4., 6.)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::More => {
            for x in [-5., 0., 5.] {
                p.circle_filled(point(x, 0.), 1.25 * scale, color);
            }
        }
        Icon::Audio => {
            path(&[
                (-8., -3.),
                (-4., -3.),
                (0., -7.),
                (0., 7.),
                (-4., 3.),
                (-8., 3.),
                (-8., -3.),
            ]);
            path(&[(4., -4.), (6., -2.), (6., 2.), (4., 4.)]);
        }
        Icon::Close => {
            path(&[(-5., -5.), (5., 5.)]);
            path(&[(-5., 5.), (5., -5.)]);
        }
        Icon::Back | Icon::Forward => {
            let d = if matches!(icon, Icon::Back) { -1. } else { 1. };
            path(&[(-7. * d, 0.), (7. * d, 0.)]);
            path(&[(2. * d, -5.), (7. * d, 0.), (2. * d, 5.)]);
        }
        Icon::Agent => {
            path(&[
                (-7., -6.),
                (7., -6.),
                (8., -5.),
                (8., 4.),
                (7., 5.),
                (-2., 5.),
                (-6., 8.),
                (-6., 5.),
                (-7., 5.),
                (-8., 4.),
                (-8., -5.),
                (-7., -6.),
            ]);
            path(&[(-4., -2.), (4., -2.)]);
            path(&[(-4., 1.), (1., 1.)]);
        }
        Icon::Import => {
            path(&[(0., -8.), (0., 3.)]);
            path(&[(-4., -1.), (0., 3.), (4., -1.)]);
            path(&[
                (-8., 2.),
                (-8., 7.),
                (-7., 8.),
                (7., 8.),
                (8., 7.),
                (8., 2.),
            ]);
        }
        Icon::Board => {
            box_at((-9., -7.5), (9., 7.5));
            path(&[(-5., -7.), (-5., 7.)]);
            path(&[(5., -7.), (5., 7.)]);
            for y in [-3.5, 3.5] {
                path(&[(-8., y), (-5., y)]);
                path(&[(5., y), (8., y)]);
            }
        }
        Icon::Concepts => {
            path(&[(0., -3.5), (0., 0.), (-5.5, 0.), (-5.5, 3.)]);
            path(&[(0., 0.), (5.5, 0.), (5.5, 3.)]);
            for (x, y) in [(0., -6.), (-5.5, 5.5), (5.5, 5.5)] {
                circle(x, y, 2.5);
            }
        }
        Icon::Generate => {
            let arc = (0..=16)
                .map(|i| {
                    let angle = (-32. + 300. * i as f32 / 16.).to_radians();
                    (6.5 * angle.cos(), 6.5 * angle.sin())
                })
                .collect::<Vec<_>>();
            path(&arc);
            path(&[(-1., -9.), (-0.23, -6.5), (-3.5, -4.2)]);
        }
        Icon::Library => {
            path(&[
                (-8., 7.),
                (-9., 6.),
                (-9., -6.),
                (-8., -7.),
                (-3., -7.),
                (-1., -4.),
                (8., -4.),
                (9., -3.),
                (9., 6.),
                (8., 7.),
                (-8., 7.),
            ]);
        }
        Icon::Sequence => {
            path(&[(-9., -4.), (9., -4.)]);
            path(&[(-9., 4.), (9., 4.)]);
            path(&[(-1., -8.), (-1., 8.)]);
            box_at((-7., -6.), (-3., -2.));
            box_at((3., 2.), (7., 6.));
        }
        Icon::Settings => {
            let mut teeth = Vec::with_capacity(33);
            for i in 0..32 {
                let theta = (i as f32 * std::f32::consts::TAU / 32.) - std::f32::consts::FRAC_PI_2;
                let r = if i % 4 >= 2 { 8.3 } else { 6.6 };
                teeth.push((theta.cos() * r, theta.sin() * r));
            }
            teeth.push(teeth[0]);
            path(&teeth);
            circle(0., 0., 2.7);
        }
        Icon::Outline | Icon::Inspector => {
            box_at((-9., -7.), (9., 7.));
            let d = if matches!(icon, Icon::Outline) {
                -1.
            } else {
                1.
            };
            path(&[(2.5 * d, -6.5), (2.5 * d, 6.5)]);
            for y in [-3., 0., 3.] {
                path(&[(4.5 * d, y), (6.8 * d, y)]);
            }
        }
        Icon::Image => {
            box_at((-9., -7.5), (9., 7.5));
            circle(-3.7, -2.6, 1.55);
            path(&[(-8., 6.), (-2., 0.), (1., 3.), (4.5, -0.5), (8., 3.)]);
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LibraryJobState {
    Running,
    Queued,
    Attention,
    History,
}

pub(super) fn library_job_state(job: &Job, downloading: bool, studio_working: bool) -> (LibraryJobState, &str) {
    use LibraryJobState::*;
    if job.detached_reason.is_some() || job.downloaded
        || matches!(job.status.as_str(), "cancelled" | "canceled")
    {
        return (History, "");
    }
    if downloading || job.mcp.as_ref().is_some_and(|mcp|
        mcp.imports.iter().any(|record| record.status == "importing"))
    {
        return (Running, "Importing media");
    }
    if studio_working {
        return (Running, "Working with Studio");
    }
    match job.status.as_str() {
        "running" | "processing" | "generating" | "in_progress" => (Running, "Generating"),
        "submitting" => (Running, "Submitting"),
        "awaiting_agent" if !job.download_error.is_empty() => (Attention, "Studio request blocked"),
        "awaiting_agent" => (Queued, "Waiting for Studio agent"),
        "completed" if !job.download_error.is_empty() => (Attention, "Download failed"),
        "completed" => (Queued, "Waiting for media import"),
        "failed" => (Attention, "Generation failed"),
        "submission_unknown" => (Attention, "Submission unconfirmed"),
        "expired" => (Attention, "Request expired"),
        "not_found" => (Attention, "Request not found"),
        _ if !job.download_error.is_empty() => (Attention, "Request needs review"),
        _ => (Queued, "Queued"),
    }
}

fn library_job_indicator(ui: &mut egui::Ui, state: LibraryJobState, reduce_motion: bool) -> Color32 {
    const AMBER: Color32 = Color32::from_rgb(231, 184, 121);
    use LibraryJobState::*;
    let (icon, color) = match state {
        Running => (Icon::Generate, BLUE),
        Queued => (Icon::Clock, MUTED),
        Attention => (Icon::Warning, AMBER),
        History => (Icon::History, MUTED),
    };
    if state == Running && !reduce_motion {
        ui.add(egui::Spinner::new().size(15.).color(color));
    } else {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
        paint_icon(ui.painter(), rect.center(), icon, color, 0.78);
    }
    color
}

fn library_job_counts(ui: &mut egui::Ui, pending: usize, running: bool, attention: usize, reduce_motion: bool) {
    use LibraryJobState::*;
    if pending > 0 {
        let color = library_job_indicator(ui, if running { Running } else { Queued }, reduce_motion);
        ui.label(RichText::new(format!("{pending} pending")).color(color));
    }
    if attention > 0 {
        if pending > 0 {
            ui.add_space(8.);
        }
        let color = library_job_indicator(ui, Attention, reduce_motion);
        ui.label(RichText::new(format!("{attention} needs attention")).color(color));
    }
}

/// Derive presentation from receipts and local import activity, never elapsed time.
fn request_stage(job: &Job, downloading: bool) -> (&str, bool) {
    if job.detached_reason.is_some() {
        return ("Detached request", false);
    }
    match job.status.as_str() {
        "awaiting_agent" => ("Waiting for Studio agent", true),
        "submitting" => ("Submitting request", true),
        "queued" => ("Queued", true),
        "running" | "processing" => ("Generating", true),
        "completed" if job.downloaded => ("Take ready", false),
        "completed"
            if downloading
                || job.mcp.as_ref().is_some_and(|mcp| {
                    mcp.imports
                        .iter()
                        .any(|record| record.status == "importing")
                }) =>
        {
            ("Importing media", true)
        }
        "completed" if !job.download_error.is_empty() => ("Import failed", false),
        "completed" => ("Waiting for media import", true),
        "failed" => ("Generation failed", false),
        "cancelled" | "canceled" => ("Cancelled", false),
        "submission_unknown" => ("Submission unconfirmed", false),
        "expired" => ("Request expired", false),
        "not_found" => ("Request not found", false),
        status => (status, false),
    }
}

fn request_tile(ui: &mut egui::Ui, job: &Job, downloading: bool, reduce_motion: bool) {
    let (stage, pending) = request_stage(job, downloading);
    let title = if job.kind == Kind::Image {
        "New anchor"
    } else {
        "New take"
    };
    let frame = egui::Frame::new()
        .fill(PANEL)
        .inner_margin(8)
        .corner_radius(5)
        .stroke(Stroke::new(1.0_f32, BORDER));
    frame
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(134.);
                ui.set_min_height(66.);
                ui.horizontal(|ui| {
                    if pending && !reduce_motion {
                        ui.add(egui::Spinner::new().size(15.).color(BLUE));
                    } else if pending {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(15.), egui::Sense::hover());
                        paint_icon(ui.painter(), rect.center(), Icon::Generate, BLUE, 0.72);
                    }
                    ui.strong(title);
                });
                ui.label(RichText::new(stage).small().color(MUTED));
            });
        })
        .response
        .on_hover_text(if !job.download_error.is_empty() {
            &job.download_error
        } else {
            stage
        });
}

fn shot_letter(mut index: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push((b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters.into_iter().rev().collect()
}

fn shot_row(
    ui: &mut egui::Ui,
    width: f32,
    index: usize,
    title: &str,
    selected: bool,
) -> egui::Response {
    let letter = shot_letter(index);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width.max(32.), CONTROL_HEIGHT), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            selected,
            format!("Shot {letter}: {title}"),
        )
    });
    let background = if selected {
        ACTIVE
    } else if response.hovered() {
        CARD
    } else {
        Color32::TRANSPARENT
    };
    let focus = if response.has_focus() {
        Stroke::new(1.25_f32, BLUE)
    } else {
        Stroke::NONE
    };
    let paint = ui.painter_at(rect);
    paint.rect(rect, 5., background, focus, egui::StrokeKind::Inside);
    let badge = egui::FontId::monospace(11.);
    let badge_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(letter.clone(), badge.clone(), MUTED)
            .size()
            .x
    });
    paint.text(
        Pos2::new(rect.left() + 9., rect.center().y),
        egui::Align2::LEFT_CENTER,
        letter,
        badge,
        if selected { BLUE } else { MUTED },
    );
    let x = rect.left() + 15. + badge_width.max(19.);
    let galley = egui::WidgetText::from(title).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (rect.right() - x - 7.).max(8.),
        egui::TextStyle::Button,
    );
    paint.galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        TEXT,
    );
    response
        .on_hover_text(title)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn action_row(
    ui: &mut egui::Ui,
    size: Vec2,
    icon: Icon,
    label: &str,
    visible_label: Option<&str>,
    selected: bool,
    framed: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    let fill = if selected {
        ACTIVE
    } else if response.hovered() {
        Color32::from_rgb(37, 43, 51)
    } else if framed {
        CARD
    } else {
        Color32::TRANSPARENT
    };
    let focus = if response.has_focus() {
        Stroke::new(1.5_f32, BLUE)
    } else if framed {
        Stroke::new(1.0_f32, BORDER)
    } else {
        Stroke::NONE
    };
    ui.painter()
        .rect(rect, 5, fill, focus, egui::StrokeKind::Inside);
    let color = if !ui.is_enabled() {
        Color32::from_rgb(105, 114, 125)
    } else if selected || response.has_focus() {
        BLUE
    } else if response.hovered() {
        TEXT
    } else {
        MUTED
    };
    let center = if visible_label.is_some() {
        Pos2::new(rect.left() + 17., rect.center().y)
    } else {
        rect.center()
    };
    paint_icon(ui.painter(), center, icon, color, 0.82);
    if let Some(text) = visible_label {
        ui.painter().text(
            Pos2::new(rect.left() + 34., rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(13.),
            if selected { TEXT } else { color },
        );
    }
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    action_row(ui, Vec2::splat(32.), icon, label, None, selected, false)
}

pub(super) const CONTROL_HEIGHT: f32 = 32.;

pub(super) fn control_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(label).min_size(Vec2::new(0., CONTROL_HEIGHT)))
}

pub(super) fn control_chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    ui.add(
        egui::Button::new(label)
            .min_size(Vec2::new(0., CONTROL_HEIGHT))
            .selected(selected),
    )
}

pub(super) const INPUT_INSET: egui::Margin = egui::Margin::symmetric(12, 9);

pub(super) fn line_edit(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(INPUT_INSET)
        .min_size(Vec2::new(0., 34.))
        .vertical_align(egui::Align::Center)
}

pub(super) fn text_area(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::multiline(text).margin(INPUT_INSET)
}

pub(super) fn form_input<'a>(text: &'a mut String) -> egui::TextEdit<'a> {
    line_edit(text)
        .min_size(Vec2::new(0., 42.))
        .vertical_align(egui::Align::Center)
        .desired_width(f32::INFINITY)
}

pub(super) fn input_label(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.label(RichText::new(label).size(13.).color(MUTED))
}

const WIDE_DRAWER: f32 = 444.;

pub(super) fn drawer_width(ctx: &egui::Context) -> f32 {
    let available = ctx.available_rect().width();
    let window = ctx.screen_rect().width();
    if window < 900. {
        available
    } else if window < 1280. {
        available.min(380.)
    } else {
        available.min(WIDE_DRAWER)
    }
}

pub(super) fn drawer_frame(ctx: &egui::Context) -> egui::Frame {
    let inset = if ctx.screen_rect().width() >= 1280. {
        26
    } else {
        18
    };
    egui::Frame::new()
        .fill(PANEL)
        .inner_margin(egui::Margin::symmetric(inset, 18))
}

/// Compact drawers float above the viewer, rather than consuming the central layout.
fn overlay_panel(
    ctx: &egui::Context,
    id: &'static str,
    width: f32,
    right: bool,
    frame: egui::Frame,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let available = ctx.available_rect();
    if !available.is_positive() {
        return;
    }
    let width = width.min(available.width());
    let x = if right { available.right() - width } else { available.left() };
    let bounds = Rect::from_min_size(Pos2::new(x, available.top()), Vec2::new(width, available.height()));
    let margins = frame.total_margin().sum();
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .fixed_pos(bounds.min)
        .default_size(bounds.size())
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(bounds);
            frame.show(ui, |ui| {
                let inner = (bounds.size() - margins).max(Vec2::ZERO);
                ui.set_width(inner.x);
                ui.set_height(inner.y);
                contents(ui);
            });
        });
}

pub(super) fn workspace_drawer(
    ctx: &egui::Context,
    id: &'static str,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let frame = drawer_frame(ctx);
    if ctx.screen_rect().width() < 900. {
        let width = (ctx.available_rect().width() * 0.64).clamp(340., 420.);
        overlay_panel(ctx, id, width, true, frame, contents);
    } else {
        egui::SidePanel::right(id)
            .exact_width(drawer_width(ctx))
            .frame(frame)
            .show(ctx, contents);
    }
}

/// Reserve space immediately; reveal the drawer's contents without scaling the viewer
/// or moving the controls under a pointer. The layout and focus work on the first frame.
pub(super) fn drawer_reveal(ui: &mut egui::Ui, opened: Option<f64>, reduce_motion: bool) {
    let elapsed = opened.map_or(1., |opened| (ui.input(|i| i.time) - opened).max(0.));
    if !reduce_motion && elapsed < 0.16 {
        let t = (elapsed / 0.16) as f32;
        ui.multiply_opacity(0.70 + 0.30 * (1. - (1. - t).powi(3)));
        ui.ctx().request_repaint();
    }
}

pub(super) fn drawer_title(ui: &mut egui::Ui, title: &str, close_label: &str) -> bool {
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            icon_button(ui, Icon::Close, close_label, false).clicked()
        })
        .inner
    })
    .inner
}

fn settings_measure(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width().min(1022.);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 0.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            contents(ui);
        },
    );
}

pub(super) fn settings_section(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    contents: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(16.);
    let heading = |ui: &mut egui::Ui| {
        ui.label(RichText::new(title).strong().size(18.));
        if !description.is_empty() {
            ui.label(RichText::new(description).size(13.).color(MUTED));
        }
    };
    if ui.available_width() >= 810. {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 42.;
            ui.allocate_ui_with_layout(
                Vec2::new(240., 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(240.);
                    heading(ui);
                },
            );
            ui.vertical(|ui| {
                ui.set_max_width(590.);
                ui.spacing_mut().item_spacing = Vec2::new(10., 6.);
                contents(ui);
            });
        });
    } else {
        heading(ui);
        ui.add_space(9.);
        ui.vertical(|ui| {
            ui.set_max_width(590.);
            ui.spacing_mut().item_spacing = Vec2::new(10., 6.);
            contents(ui);
        });
    }
    ui.add_space(12.);
    ui.separator();
}

fn empty_state(ui: &mut egui::Ui, title: &str, body: &str, icon: Icon) {
    ui.add_space((ui.available_height() * 0.18).clamp(28., 120.));
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(56., 48.), egui::Sense::hover());
        paint_icon(
            ui.painter(),
            rect.center(),
            icon,
            Color32::from_gray(118),
            1.4,
        );
        ui.add_space(12.);
        ui.label(RichText::new(title).size(18.).color(TEXT));
        ui.add_space(2.);
        ui.label(RichText::new(body).size(14.).color(MUTED));
        ui.add_space(16.);
    });
}

pub(super) fn frame_preview(ui: &mut egui::Ui, asset: Option<&Asset>, width: f32) {
    let size = Vec2::new(width, width * 9. / 16.);
    if let Some(path) = asset.and_then(|asset| {
        video_posters::for_asset(
            ui,
            asset,
            Rect::from_min_size(ui.next_widget_position(), size),
        )
    }) {
        ui.add(
            egui::Image::from_uri(format!("file://{}", path.display()))
                .fit_to_exact_size(size)
                .corner_radius(7),
        );
    } else {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter().rect_filled(rect, 7, FIELD);
        ui.painter().rect_stroke(
            rect,
            7,
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        paint_icon(
            ui.painter(),
            rect.center() - Vec2::new(0., 12.),
            if asset.is_some_and(|a| a.kind == Kind::Video) {
                Icon::Sequence
            } else {
                Icon::Image
            },
            Color32::from_gray(111),
            1.15,
        );
        let text = asset.map(|a| a.kind.label()).unwrap_or("No frame selected");
        ui.painter().text(
            rect.center() + Vec2::new(0., 23.),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(12.),
            MUTED,
        );
    }
}

fn model_name(model: &str) -> &str {
    match model {
        "qwen-image-2.1" => "Qwen Image 2.1",
        "ltx-2.5" => "LTX 2.5",
        "yue2" => "YuE2 Music",
        "suno" => "Suno",
        "flux-3-1-image" => "FLUX 3.1 Image",
        "flux-3-omni" => "FLUX 3 Omni / references",
        "flux-3-video" => "FLUX 3 / exact start frame",
        "flux-3-max" => "FLUX 3 Max",
        "minimax-h3" => "MiniMax H3",
        _ => model,
    }
}

impl App {
    pub(super) fn has_inspector(&self) -> bool {
        self.page == Page::Storyboard
            || self.page == Page::Generate
            || self.viewing_studio_concepts()
            || (self.page == Page::Canvas
                && (self.design.view == design_library::DesignView::Project
                    || self.selected.as_ref().is_some_and(|id| {
                        self.p().nodes.iter().any(|n| {
                            &n.id == id && (n.concept_kind.is_some() || n.graph_scope.is_some())
                        })
                    })))
    }

    pub(super) fn split_inspector(&self, width: f32) -> bool {
        width >= 520. && ((self.page == Page::Canvas && self.design.view == design_library::DesignView::Library)
            || (self.page == Page::Storyboard && self.ui.storyboard_view == StoryboardView::ProductionCanvas))
    }

    fn inspector_visible(&self, _width: f32) -> bool {
        self.ui.story.panel.is_some()
            || self.ui.regen.is_some()
            || self.show_inspector == Some(true)
    }

    fn toggle_inspector(&mut self, width: f32) {
        let close = self.inspector_visible(width);
        if close {
            self.close_regen();
            self.ui.story.panel = None;
        } else {
            self.ui.active_dock = ShotDockTab::Regenerate;
        }
        self.show_inspector = Some(!close);
    }

    fn navigate_workspace(&mut self, page: Page) {
        if self.page != page || self.ui.settings_open {
            self.park_regen();
            if page != self.page {
                self.ui.story.panel = None;
            }
            self.ui.settings_open = false;
            self.ui.settings_tab = SettingsTab::General;
            self.page = page;
        }
    }

    pub(super) fn open_agent_settings(&mut self) {
        self.ui.settings_open = true;
        self.ui.settings_tab = SettingsTab::Agent;
    }

    pub(super) fn is_graph_workspace(&self) -> bool {
        (self.page == Page::Storyboard && self.ui.storyboard_view == StoryboardView::ProductionCanvas)
        || (self.page == Page::Canvas && self.design.view == design_library::DesignView::Library && self.ui.story.graph)
    }

    fn scene_add_menu(&mut self, ui: &mut egui::Ui, scene: &Scene) -> egui::Response {
        ui.push_id(("scene_add", &scene.id), |ui| {
            let mut label = egui::text::LayoutJob::default();
            label.append("Add to scene", 20., egui::TextFormat::simple(
                egui::TextStyle::Button.resolve(ui.style()), TEXT,
            ));
            let add = egui::menu::menu_custom_button(ui,
                egui::Button::new(label).min_size(Vec2::new(132., CONTROL_HEIGHT)),
                |ui| {
                if action_row(ui, Vec2::new(180., CONTROL_HEIGHT), Icon::Board, "Add shot",
                    Some("Shot"), false, false).clicked() {
                    self.add_shot_in_scene(&scene.id);
                    ui.close_menu();
                }
                ui.menu_button("Audio cue", |ui| {
                    if control_button(ui, "Generate audio…").clicked() {
                        self.open_scene_audio_generation(&scene.id);
                        ui.close_menu();
                    }
                    ui.separator();
                    self.scene_audio_picker(ui, scene);
                });
                ui.menu_button("Attach reference", |ui| {
                    let assets = self.p().assets.clone();
                    egui::ScrollArea::vertical().max_height(230.).show(ui, |ui| {
                        for asset in assets.iter().filter(|a| a.kind != Kind::Text && !scene.reference_assets.contains(&a.id)) {
                            if ui.button(&asset.name).on_hover_text(asset.kind.label()).clicked() {
                                self.checkpoint();
                                if let Some(target) = self.pm().scenes.iter_mut().find(|s| s.id == scene.id) {
                                    target.reference_assets.push(asset.id.clone());
                                }
                                self.save();
                                ui.close_menu();
                            }
                        }
                    });
                });
            });
            paint_icon(ui.painter(), add.response.rect.left_center() + Vec2::new(14., 0.),
                Icon::Plus, TEXT, 0.70);
            add.response
        }).inner
    }

    fn select_generation_media(&mut self, media: ShotMedia) {
        if self.ui.shot_media != media {
            self.park_regen();
            self.ui.scene_audio = None;
            self.ui.shot_media = media;
        }
    }

    fn open_scene_audio_generation(&mut self, scene: &str) {
        self.select_generation_media(ShotMedia::Audio);
        self.ui.scene_audio = Some(scene.to_owned());
        self.open_production_details();
    }

    fn generation_media_picker(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.).max(0.);
            for (mode, label) in [(ShotMedia::Image, "Image"), (ShotMedia::Video, "Video"), (ShotMedia::Audio, "Audio")] {
                if ui.add_sized([width, CONTROL_HEIGHT], egui::Button::new(label)
                    .selected(self.ui.shot_media == mode)).clicked()
                {
                    self.select_generation_media(mode);
                }
            }
        });
    }

    fn generation_audio_scene(&self, shot: Option<&str>) -> Option<Scene> {
        self.ui.scene_audio.as_deref()
            .or_else(|| shot.and_then(|id| self.p().shots.iter().find(|s| s.id == id))
                .map(|s| s.scene.as_str()))
            .or(self.selected_scene.as_deref())
            .and_then(|id| self.p().scenes.iter().find(|s| s.id == id)).cloned()
    }

    fn scene_audio_picker(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        use crate::sequence::AudioRole;
        ui.weak("Places the take at scene start. Move it in Sequencer.");
        let assets = self.p().assets.iter().filter(|a| a.kind == Kind::Audio).cloned().collect::<Vec<_>>();
        if assets.is_empty() {
            ui.weak("No audio takes yet.");
        }
        for (role, label) in [(AudioRole::Voice, "Use existing Voice"), (AudioRole::Effect, "Use existing SFX")] {
            ui.menu_button(label, |ui| {
                egui::ScrollArea::vertical().max_height(210.).show(ui, |ui| {
                    for asset in &assets {
                        if ui.button(&asset.name).clicked() && self.add_scene_audio(&scene.id, asset, role) {
                            self.notice = format!("Placed {} at scene start. Adjust it in Sequencer.", asset.name);
                            ui.close_menu();
                        }
                    }
                });
            });
        }
    }

    fn scene_cue_row(&mut self, ui: &mut egui::Ui, cue: &crate::sequence::AudioPlacement) {
        use crate::sequence::AudioRole;
            let title = self.p().assets.iter().find(|a| a.id == cue.asset_id)
                .map_or("Missing audio".to_owned(), |a| a.name.clone());
            ui.push_id(&cue.id, |ui| ui.horizontal_wrapped(|ui| {
                ui.label(title);
                ui.weak(format!("{} · {:.2} s", if cue.role == AudioRole::Voice {"Voice"} else {"SFX"},
                    cue.start as f64 / crate::sequence::FPS));
                ui.menu_button("Cue actions", |ui| {
                    if action_row(ui, Vec2::new(154., CONTROL_HEIGHT), Icon::Trash,
                        "Remove cue from the edit", Some("Remove cue"), false, false).clicked() {
                        self.edit_cut(|p| p.edit_audio.retain(|a| a.id != cue.id));
                        ui.close_menu();
                    }
                });
            }));
    }

    fn selected_shot_cues(&mut self, ui: &mut egui::Ui, shot: &Shot) {
        use crate::sequence::{AudioScope, Timeline};
        let scope = AudioScope::Scene(shot.scene.clone());
        if !self.p().edit_audio.iter().any(|cue| cue.scope == scope) {
            return;
        }
        let shots = self.p().shots.iter().filter(|item| item.scene == shot.scene)
            .cloned().collect::<Vec<_>>();
        let cut = Timeline::new(&shots, &self.p().assets);
        let Some(clip) = cut.clips.iter().find(|c| c.shot_id == shot.id) else { return };
        let end = clip.start_frame.saturating_add(clip.frames);
        let cues = self.p().edit_audio.iter().filter(|cue| cue.scope == scope
            && cue.start < end && cue.start.saturating_add(cue.frames) > clip.start_frame)
            .cloned().collect::<Vec<_>>();
        if cues.is_empty() {
            return;
        }
        ui.collapsing("Audio cues overlapping this shot", |ui| {
            ui.weak("Removing a cue removes its scene placement, including across neighboring shots.");
            for cue in &cues {
                self.scene_cue_row(ui, cue);
            }
        });
    }

    fn scene_media(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        use crate::sequence::AudioScope;
        let scope = AudioScope::Scene(scene.id.clone());
        let cues = self.p().edit_audio.iter().filter(|a| a.scope == scope).cloned().collect::<Vec<_>>();
        if !cues.is_empty() {
            ui.add_space(8.);
            ui.strong("Audio cues");
        }
        for cue in cues {
            self.scene_cue_row(ui, &cue);
        }
        if !scene.reference_assets.is_empty() {
            ui.add_space(8.);
            ui.strong("References");
            ui.weak("Not in the cut. Select exact inputs in Regenerate.");
            for id in &scene.reference_assets {
                let title = self.p().assets.iter().find(|a| a.id == *id)
                    .map_or("Missing reference".to_owned(), |a| a.name.clone());
                ui.push_id(id, |ui| ui.horizontal(|ui| {
                    ui.label(title);
                    if icon_button(ui, Icon::Trash, "Remove reference from scene", false).clicked() {
                        self.checkpoint();
                        if let Some(target) = self.pm().scenes.iter_mut().find(|s| s.id == scene.id) {
                            target.reference_assets.retain(|asset| asset != id);
                        }
                        self.save();
                    }
                }));
            }
        }
    }

    fn delete_shot_menu(&mut self, ui: &mut egui::Ui, shot: &Shot) -> bool {
        let mut deleted = false;
        ui.push_id(("delete_shot", &shot.id), |ui| {
            let response = icon_button(ui, Icon::More, "Shot actions", false);
            let popup = response.id.with("shot_actions");
            if response.clicked() {
                ui.memory_mut(|memory| memory.toggle_popup(popup));
            }
            egui::popup::popup_below_widget(
                ui,
                popup,
                &response,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_max_width(280.);
                    ui.collapsing("Remove shot from scene…", |ui| {
                        ui.strong(format!("Delete “{}” from {}?", shot.title, self.p().scene_title(&shot.scene)));
                        ui.label("The shot leaves the cut. Its media stays in the Library.");
                        ui.horizontal(|ui| {
                            if control_button(ui, "Cancel").clicked() {
                                ui.memory_mut(|memory| memory.close_popup());
                            }
                            if action_row(ui, Vec2::new(144., CONTROL_HEIGHT), Icon::Trash,
                                "Remove shot", Some("Remove shot"), false, true).clicked()
                            {
                                deleted = self.delete_scene_shot(&shot.scene, &shot.id);
                                ui.memory_mut(|memory| memory.close_popup());
                            }
                        });
                    });
                },
            );
        });
        deleted
    }

    fn agent_shot_target(&self) -> Option<&str> {
        if self.page != Page::Storyboard {
            return None;
        }
        let target = if self.ui.storyboard_view == StoryboardView::ProductionCanvas {
            self.selected_production_graph_shot()
        } else {
            self.selected_shot.as_deref()
        }?;
        self.p()
            .shots
            .iter()
            .any(|shot| {
                shot.id == target
                    && !shot.black_gap
                    && (self.ui.storyboard_view == StoryboardView::ProductionCanvas
                        || (self.selected_scene.as_ref().is_none_or(|scene| scene == &shot.scene)
                            && self.p().scenes.iter().any(|scene| {
                                scene.id == shot.scene
                                    && (self.collection.is_empty() || scene.collection == self.collection)
                            })))
            })
            .then_some(target)
    }

    pub(super) fn open_production_details(&mut self) {
        self.set_production_dock(ShotDockTab::Regenerate, true);
    }

    fn set_production_dock(&mut self, mode: ShotDockTab, open: bool) {
        if open {
            self.ui.story.panel = None;
            self.ui.active_dock = mode;
        }
        match mode {
            ShotDockTab::Chat => self.ui.agent_open = open,
            ShotDockTab::Regenerate => {
                if !open { self.park_regen(); }
                self.show_inspector = Some(open);
            }
        }
    }

    fn toggle_production_dock(&mut self, mode: ShotDockTab) {
        let open = match mode {
            ShotDockTab::Chat => self.ui.agent_open,
            ShotDockTab::Regenerate => self.show_inspector == Some(true),
        };
        self.set_production_dock(mode, !open || self.ui.story.panel.is_some());
    }

    fn production_dock(&mut self, ctx: &egui::Context) {
        let target = self.agent_shot_target().map(str::to_owned);
        let graph = self.page == Page::Storyboard && self.ui.storyboard_view == StoryboardView::ProductionCanvas;
        let project = self.p().id.clone();
        // Preserve room for the board even with the outline and both tools open.
        const TOOL_RAIL: f32 = 48.;
        let compact = ctx.available_rect().width() < TOOL_RAIL + 2. * WIDE_DRAWER + 360.;
        let sharing = |app: &App| compact && app.ui.agent_open && app.show_inspector == Some(true);
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::I)) {
            if sharing(self) && self.ui.active_dock == ShotDockTab::Chat && self.ui.story.panel.is_none() {
                self.open_production_details();
            } else {
                self.toggle_inspector(ctx.screen_rect().width());
            }
        }
        egui::SidePanel::right("production_tools")
            .exact_width(TOOL_RAIL)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(8))
            .show(ctx, |ui| {
                for (mode, icon, label) in [
                    (ShotDockTab::Chat, Icon::Agent, "Agent"),
                    (ShotDockTab::Regenerate, Icon::Inspector, "Inspector"),
                ] {
                    let selected = self.ui.story.panel.is_none() && match mode {
                        ShotDockTab::Chat => self.ui.agent_open,
                        ShotDockTab::Regenerate => self.show_inspector == Some(true),
                    };
                    let visible = selected && (!sharing(self) || self.ui.active_dock == mode);
                    if icon_button(ui, icon, label, visible).clicked() {
                        if selected && !visible {
                            self.ui.active_dock = mode;
                        } else {
                            self.toggle_production_dock(mode);
                        }
                    }
                }
            });
        if self.ui.story.panel.is_some() {
            self.story_drawer(ctx);
            return;
        }
        let (agent, inspector) = (self.ui.agent_open, self.show_inspector == Some(true));
        let shared = sharing(self);
        if agent && !shared {
            workspace_drawer(ctx, "production_agent", |ui| {
                self.production_pane(ui, ShotDockTab::Chat, false, target.as_deref(), &project, graph);
            });
        }
        if inspector {
            workspace_drawer(ctx, "production_shot_dock", |ui| {
                self.production_pane(ui, ShotDockTab::Regenerate, shared, target.as_deref(), &project, graph);
            });
        }
        if (agent || inspector) && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            let tab = if shared { self.ui.active_dock } else if agent { ShotDockTab::Chat } else { ShotDockTab::Regenerate };
            self.set_production_dock(tab, false);
        }
    }

    fn production_pane(&mut self, ui: &mut egui::Ui, mut tab: ShotDockTab, shared: bool, target: Option<&str>, project: &str, graph: bool) {
            let mut close = false;
            ui.horizontal(|ui| {
                if shared {
                    for (mode, label) in [(ShotDockTab::Regenerate, "Inspector"), (ShotDockTab::Chat, "Agent")] {
                        if control_chip(ui, label, self.ui.active_dock == mode).clicked() {
                            self.ui.active_dock = mode;
                        }
                    }
                    tab = self.ui.active_dock;
                } else {
                    ui.strong(match tab {
                        ShotDockTab::Chat => "Agent",
                        ShotDockTab::Regenerate => "Inspector",
                    });
                }
                if tab == ShotDockTab::Regenerate
                    && self.ui.parked_regen.keys().any(|(p, s, _)| p == project && target == Some(s.as_str()))
                {
                    ui.weak("Draft");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = icon_button(ui, Icon::Close, "Close panel", false).clicked();
                });
            });
            ui.separator();
            if close {
                self.set_production_dock(tab, false);
                return;
            }
            match tab {
                ShotDockTab::Chat => {
                    let sequencer_shot = (self.page == Page::Sequencer)
                        .then_some(self.selected_shot.as_deref()).flatten()
                        .filter(|id| self.p().shots.iter().any(|s| s.id == *id && !s.black_gap));
                    let shot = target.or(sequencer_shot).unwrap_or_default().to_owned();
                    self.workspace_chat(ui, project, &shot);
                }
                ShotDockTab::Regenerate if graph => self.production_card_inspector(ui),
                ShotDockTab::Regenerate if self.page != Page::Storyboard => self.workspace_inspector_contents(ui),
                ShotDockTab::Regenerate => {
                    self.generation_media_picker(ui);
                    ui.separator();
                    if self.ui.shot_media == ShotMedia::Audio {
                        if let Some(scene) = self.generation_audio_scene(target) {
                            egui::ScrollArea::vertical()
                                .id_salt(("generation_audio", &project, &scene.id))
                                .show(ui, |ui| self.scene_audio_generation(ui, &scene));
                        } else {
                            ui.weak("Select a shot or choose Generate audio from a scene.");
                        }
                    } else if let Some(id) = target {
                        if let Some(index) = self.p().shots.iter().position(|shot| shot.id == id) {
                            if !self.regen_matches() {
                                let kind = match self.ui.shot_media {
                                    ShotMedia::Image => Kind::Image,
                                    ShotMedia::Video => Kind::Video,
                                    ShotMedia::Audio => unreachable!("Audio uses its own provider form"),
                                };
                                self.park_regen();
                                self.stage_shot_generation(index, kind);
                            }
                            self.regeneration_contents(ui, id);
                        }
                    } else {
                        ui.label("Select a shot to edit generation options.");
                    }
                }
            }
    }

    fn outline_open(&self, width: f32) -> bool {
        if self.is_graph_workspace() {
            return self.ui.boards.drawer_open;
        }
        self.show_outline.unwrap_or(
            width >= 1050.
                && (self.page != Page::Storyboard
                    || self.ui.storyboard_view != StoryboardView::Board),
        )
    }

    pub(super) fn header(&mut self, ctx: &egui::Context) {
        let width = ctx.screen_rect().width();
        let page = if self.ui.settings_open {
            Page::Settings
        } else {
            self.page
        };
        egui::TopBottomPanel::top("header")
            .exact_height(44.)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let previous = self.w.active;
                    egui::ComboBox::from_id_salt("project")
                        .width(if width < 1050. { 136. } else { 172. })
                        .truncate()
                        .selected_text(RichText::new(&self.p().name).strong())
                        .show_ui(ui, |ui| {
                            for (i, project) in self.w.projects.iter().enumerate() {
                                ui.selectable_value(&mut self.w.active, i, &project.name);
                            }
                            ui.separator();
                            if ui.button("New project").clicked() {
                                self.w.projects.push(Project::new("Untitled film"));
                                self.w.active = self.w.projects.len() - 1;
                            }
                        });
                    if previous != self.w.active {
                        self.reset_selection();
                    }
                    if page == Page::Storyboard && width >= 900. {
                        let shot = self
                            .selected_shot
                            .as_ref()
                            .and_then(|id| self.p().shots.iter().find(|shot| &shot.id == id));
                        if let Some(shot) = shot {
                            if let Some(scene) =
                                self.p().scenes.iter().find(|scene| scene.id == shot.scene)
                            {
                                if scene.collection != scene.title && width >= 1120. {
                                    breadcrumb_item(ui, &scene.collection, 118., false);
                                }
                                breadcrumb_item(ui, &scene.title, 118., false);
                            }
                            if width >= 1080. {
                                breadcrumb_item(
                                    ui,
                                    &shot.title,
                                    (width - 840.).clamp(92., 210.),
                                    true,
                                );
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if page == Page::Generate || (!self.ui.settings_open && page != Page::Storyboard && self.is_graph_workspace()) {
                            let outline = self.outline_open(width);
                            let graph = self.is_graph_workspace();
                            if icon_button(ui, Icon::Outline, if graph { "Toggle canvas list" } else { "Toggle sessions" }, outline).clicked() {
                                if graph {
                                    self.ui.boards.drawer_open = !outline;
                                } else {
                                    self.show_outline = Some(!outline);
                                }
                            }
                        }
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .exact_height(28.)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ctx, |ui| {
                let counts = format!("{} assets  /  {} jobs", self.p().assets.len(), self.p().jobs.len());
                let counts_width = ui.fonts(|fonts| fonts.layout_no_wrap(
                    counts.clone(), egui::FontId::proportional(12.), MUTED,
                ).size().x);
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                    ui.label(RichText::new("STORYCRAFT").size(12.).strong());
                    ui.separator();
                    if self.file_task.is_some() {
                        ui.add(egui::Spinner::new().size(12.));
                    }
                    ui.add_sized(
                        [(ui.available_width() - counts_width - 12.).max(0.), 18.],
                        egui::Label::new(RichText::new(&self.notice).size(12.).color(MUTED))
                            .truncate(),
                    )
                    .on_hover_text(&self.notice);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(counts)
                            .size(12.)
                            .color(MUTED),
                        );
                    });
                });
            });
        let wide_rail = width >= 1060. && (page != Page::Storyboard || self.outline_open(width));
        egui::SidePanel::left("navigation_rail")
            .exact_width(if wide_rail { 170. } else { 45. })
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(6, 12)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for (page, icon, label) in [
                    (Page::Storyboard, Icon::Board, "Production"),
                    (Page::Sequencer, Icon::Sequence, "Sequencer"),
                    (Page::Canvas, Icon::Concepts, "Concepts"),
                    (Page::Library, Icon::Library, "Library"),
                ] {
                    let selected = !self.ui.settings_open
                        && (self.page == page
                            || (page == Page::Storyboard && self.page == Page::Generate)
                            || (page == Page::Library && self.page == Page::Prompts));
                    if action_row(
                        ui,
                        Vec2::new(ui.available_width(), 36.),
                        icon,
                        label,
                        wide_rail.then_some(label),
                        selected,
                        false,
                    )
                    .clicked()
                    {
                        self.navigate_workspace(page);
                    }
                }
                if page == Page::Storyboard {
                    ui.separator();
                    let graph = self.is_graph_workspace();
                    let open = self.outline_open(width);
                    let name = if graph { "Canvases" } else { "Shot list" };
                    let tooltip = match (graph, open) {
                        (true, true) => "Hide canvas list",
                        (true, false) => "Show canvas list",
                        (false, true) => "Hide shot list",
                        (false, false) => "Show shot list",
                    };
                    if action_row(ui, Vec2::new(ui.available_width(), 36.), Icon::Outline,
                        tooltip, wide_rail.then_some(name), open, false).clicked()
                    {
                        if graph {
                            self.ui.boards.drawer_open = !open;
                        } else {
                            self.show_outline = Some(!open);
                        }
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if action_row(
                        ui,
                        Vec2::new(ui.available_width(), 36.),
                        Icon::Settings,
                        "Settings",
                        wide_rail.then_some("Settings"),
                        self.ui.settings_open,
                        false,
                    )
                    .clicked()
                    {
                        self.close_regen();
                        self.ui.settings_open = !self.ui.settings_open;
                        self.ui.settings_tab = SettingsTab::General;
                    }
                });
            });
        if !self.ui.settings_open
            && self.outline_open(width)
            && !(width < 900. && self.show_inspector == Some(true) && self.page != Page::Storyboard)
            && (self.is_graph_workspace() || matches!(self.page, Page::Storyboard | Page::Generate))
        {
            let floating = width < 900.
                && self.page == Page::Storyboard
                && self.ui.storyboard_view == StoryboardView::Generations;
            let mut content = |ui: &mut egui::Ui| {
                    if self.ui.settings_open {
                        ui.disable();
                    }
                    if self.is_graph_workspace() {
                        egui::ScrollArea::vertical().show(ui,|ui|self.graph_drawer(ui,self.page==Page::Storyboard));
                        return;
                    }
                    match self.page {
                        Page::Generate => {
                            ui.heading("Sessions");
                            ui.add_space(16.);
                            for (i, session) in self.p().sessions.clone().iter().enumerate() {
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 38.],
                                        egui::Button::new(session).selected(self.session == i),
                                    )
                                    .clicked()
                                {
                                    self.session = i;
                                }
                            }
                            ui.add_space(16.);
                            if ui
                                .add_sized(
                                    [ui.available_width(), 36.],
                                    egui::Button::new("Create new session"),
                                )
                                .clicked()
                            {
                                let n = self.p().sessions.len() + 1;
                                self.pm().sessions.push(format!("Session {n}"));
                                self.session = n - 1;
                            }
                        }
                        Page::Storyboard => {
                            ui.label(RichText::new("Shot list").strong());
                            ui.add_space(4.);
                            self.collection_picker(ui);
                            ui.add(
                                line_edit(&mut self.ui.shot_search)
                                    .desired_width(f32::INFINITY)
                                    .min_size(Vec2::new(0., 32.))
                                    .hint_text("Find a scene or shot…"),
                            );
                            let query = self.ui.shot_search.trim().to_lowercase();
                            ui.add_space(5.);
                            if ui
                                .selectable_label(
                                    self.selected_scene.is_none(),
                                    "All scenes in collection",
                                )
                                .clicked()
                            {
                                self.selected_scene = None;
                            }
                            let scenes = self.visible_scenes();
                            let selected_scene = self
                                .selected_shot
                                .as_ref()
                                .and_then(|key| self.p().shots.iter().find(|s| &s.id == key))
                                .map(|s| s.scene.clone());
                            let expanded = scenes.len() <= 6;
                            egui::ScrollArea::vertical()
                                .id_salt("shot_outline")
                                .max_height((ui.available_height() - 42.).max(80.))
                                .show(ui, |ui| {
                                    for scene in scenes {
                                        let scene_matches = query.is_empty()
                                            || scene.title.to_lowercase().contains(&query);
                                        let shots: Vec<_> = self
                                            .p()
                                            .shots
                                            .iter()
                                            .filter(|s| s.scene == scene.id && !s.black_gap)
                                            .enumerate()
                                            .filter(|(_, s)| {
                                                scene_matches
                                                    || s.title.to_lowercase().contains(&query)
                                            })
                                            .map(|(idx, s)| (idx, s.clone()))
                                            .collect();
                                        if !scene_matches && shots.is_empty() {
                                            continue;
                                        }
                                        let title = format!("{:02}  {} ({})",
                                            self.scene_number(&scene), scene.title, shots.len());
                                        // egui's collapsing header uses Extend by default. Its
                                        // full title can grow the panel past the painted clip rect.
                                        let title_width = (ui.available_width() - ui.spacing().indent
                                            - ui.spacing().button_padding.x).max(0.);
                                        let galley = egui::WidgetText::from(title.clone()).into_galley(
                                            ui, Some(egui::TextWrapMode::Truncate), title_width,
                                            egui::TextStyle::Button,
                                        );
                                        let response = egui::CollapsingHeader::new(egui::WidgetText::Galley(galley))
                                        .id_salt(("outline_scene", &scene.id, !query.is_empty()))
                                        .default_open(
                                            !query.is_empty()
                                                || expanded
                                                || selected_scene.as_ref() == Some(&scene.id),
                                        )
                                        .show(ui, |ui| {
                                            for (index, shot) in shots {
                                                let selected = self.selected_shot.as_ref() == Some(&shot.id);
                                                ui.horizontal(|ui| {
                                                    let row_width = (ui.available_width() - 40.).max(32.);
                                                    if shot_row(ui, row_width, index, &shot.title, selected).clicked() {
                                                        self.park_regen();
                                                        self.close_card_video();
                                                        self.selected_shot = Some(shot.id.clone());
                                                        self.ui.scene_audio = None;
                                                        self.selected_scene = Some(scene.id.clone());
                                                        self.ui.storyboard_view = StoryboardView::Generations;
                                                        if width < 900. {
                                                            self.show_outline = Some(false);
                                                        }
                                                    }
                                                    if selected { self.delete_shot_menu(ui, &shot); }
                                                });
                                            }
                                        });
                                        if response.header_response.on_hover_text(title).clicked() {
                                            self.selected_scene = Some(scene.id.clone());
                                        }
                                    }
                                });
                            if ui.button("Add scene").clicked() {
                                self.add_scene();
                            }
                        }
                        Page::Canvas => {
                            ui.heading("Canvas");
                            ui.label(
                                RichText::new(format!(
                                    "{} nodes  /  {} connections",
                                    self.p().nodes.len(),
                                    self.p().edges.len()
                                ))
                                .size(12.)
                                .color(MUTED),
                            );
                            ui.add_space(16.);
                            for node in self.p().nodes.clone() {
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 34.],
                                        egui::Button::new(&node.title)
                                            .selected(self.selected.as_ref() == Some(&node.id)),
                                    )
                                    .clicked()
                                {
                                    self.selected = Some(node.id);
                                    self.selected_edge = None;
                                }
                            }
                        }
                        _ => {}
                    }
            };
            if floating {
                overlay_panel(ctx, "compact_shot_outline", 240., false, panel_frame(), content);
            } else {
                egui::SidePanel::left("context_outline")
                    .default_width(if width >= 1440. { 276. } else { 230. })
                    .resizable(true)
                    .width_range(190. ..=320.)
                    .frame(panel_frame())
                    .show(ctx, |ui| {
                        ui.set_min_width(ui.available_width());
                        content(ui);
                    });
            }
        }
    }

    pub(super) fn composer(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(self.w.backend.label()).strong());
        if let Some(key) = &self.generation_shot {
            if let Some(shot) = self.p().shots.iter().find(|s| &s.id == key) {
                ui.label(format!("For: {}", shot.title));
            }
        }
        ui.horizontal(|ui| {
            let button_width = (ui.available_width() - 12.) / 3.;
            for (kind, label) in [
                (Kind::Image, "Image"),
                (Kind::Video, "Video"),
                (Kind::Audio, "Audio"),
            ] {
                if ui
                    .add_sized(
                        [button_width, 34.],
                        egui::Button::new(label).selected(self.kind == kind),
                    )
                    .clicked()
                    && self.kind != kind
                {
                    self.kind = kind.clone();
                    self.model = self.w.backend.default_model(&kind).into();
                    self.generation_shot = None;
                    self.generation_node = None;
                    self.anchor_asset_id = None;
                    self.resolution = if kind == Kind::Image { "2k" } else { "hd" }.into();
                    self.size = if kind == Kind::Video {
                        "1280x720"
                    } else {
                        "1024x1024"
                    }
                    .into();
                    self.seconds = if kind == Kind::Audio { 30 } else { 5 };
                }
            }
        });
        ui.add_space(14.);
        field_label(
            ui,
            if self.kind == Kind::Audio {
                "Audio model"
            } else {
                "Model"
            },
        );
        let mut choices = self.models.clone();
        if self.w.backend == Backend::BflStudio {
            choices = if self.kind == Kind::Image {
                vec!["flux-3-1-image".into()]
            } else if self.kind == Kind::Video {
                vec![
                    "flux-3-omni".into(),
                    "flux-3-video".into(),
                    "flux-3-max".into(),
                ]
            } else {
                vec!["suno".into()]
            };
        }
        if !choices.contains(&self.model) {
            choices.insert(0, self.model.clone());
        }
        egui::ComboBox::from_id_salt("generation_model")
            .width(ui.available_width())
            .selected_text(model_name(&self.model))
            .show_ui(ui, |ui| {
                for choice in choices {
                    ui.selectable_value(&mut self.model, choice.clone(), model_name(&choice));
                }
            });
        if self.kind != Kind::Audio && self.w.backend == Backend::Easel {
            field_label(ui, "Image reference");
            let label = self
                .reference
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Add a reference image\nPNG, JPG or WEBP".into());
            if ui
                .add_sized(
                    [ui.available_width(), 84.],
                    egui::Button::new(RichText::new(label).color(MUTED)).fill(FIELD),
                )
                .clicked()
            {
                self.pick_reference();
            }
            if self.reference.is_some() && ui.small_button("Remove reference").clicked() {
                self.reference = None;
                self.anchor_asset_id = None;
            }
        }
        field_label(
            ui,
            if self.kind == Kind::Audio {
                "Music style"
            } else {
                "Prompt"
            },
        );
        egui::ScrollArea::vertical()
            .id_salt("composer_prompt")
            .max_height(240.)
            .show(ui, |ui| {
                let mut prompt = self.prompt.clone();
                let shot = self.generation_shot.clone();
                self.concept_prompt_editor(
                    ui,
                    &mut prompt,
                    shot.as_deref(),
                    egui::Id::new("composer_text"),
                );
                self.prompt = prompt;
            });
        if self.kind == Kind::Video {
            field_label(ui, "Camera direction");
            camera_editor(ui, &mut self.camera);
        }
        if self.kind == Kind::Audio {
            field_label(ui, "Lyrics");
            ui.add(
                text_area(&mut self.lyrics)
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .hint_text("Lyrics for this music generation..."),
            );
        } else if self.w.backend == Backend::BflStudio {
            field_label(ui, "Aspect ratio");
            egui::ComboBox::from_id_salt("bfl_aspect")
                .width(ui.available_width())
                .selected_text(&self.aspect_ratio)
                .show_ui(ui, |ui| {
                    for value in ["16:9", "9:16", "1:1", "4:3", "3:4", "3:2", "2:3"] {
                        ui.selectable_value(&mut self.aspect_ratio, value.into(), value);
                    }
                });
            if self.kind == Kind::Image
                || ["flux-3-omni", "flux-3-max", "flux-3-video"].contains(&self.model.as_str())
            {
                field_label(ui, "Resolution");
                let resolutions = if self.kind == Kind::Image {
                    vec!["1k", "2k", "4k"]
                } else {
                    if self.model == "flux-3-max" {
                        vec!["hd", "fhd"]
                    } else {
                        vec!["hd", "fhd", "qhd", "uhd"]
                    }
                };
                if !resolutions.contains(&self.resolution.as_str()) {
                    self.resolution = resolutions[0].into();
                }
                egui::ComboBox::from_id_salt("bfl_resolution")
                    .width(ui.available_width())
                    .selected_text(&self.resolution)
                    .show_ui(ui, |ui| {
                        for value in resolutions {
                            ui.selectable_value(&mut self.resolution, value.into(), value);
                        }
                    });
            }
            match inputs::compile_with_options(
                self.p(),
                self.generation_shot.as_deref(),
                self.generation_node.as_deref(),
                &self.kind,
                &self.model,
                &self.prompt,
                inputs::CompileOptions {
                    variants: &self.generation_variants,
                    camera: (self.kind == Kind::Video).then_some(self.camera.as_str()),
                },
            ) {
                Ok(inputs) => {
                    ui.label(
                        RichText::new(format!(
                            "{} concept image(s) / {} pinned start frame(s)",
                            inputs.references.len(),
                            usize::from(inputs.first_frame.is_some())
                        ))
                        .size(12.)
                        .color(MUTED),
                    );
                }
                Err(error) => {
                    ui.colored_label(Color32::from_rgb(231, 166, 155), error);
                }
            }
        } else {
            field_label(ui, "Output size");
            ui.add(
                line_edit(&mut self.size)
                    .desired_width(f32::INFINITY)
                    .hint_text("1280x720"),
            );
        }
        if self.kind != Kind::Image {
            field_label(ui, "Duration");
            ui.add(
                egui::Slider::new(
                    &mut self.seconds,
                    (if self.w.backend == Backend::BflStudio && self.kind == Kind::Video {
                        5
                    } else {
                        1
                    })..=if self.kind == Kind::Audio {
                        300
                    } else if self.w.backend == Backend::BflStudio {
                        20
                    } else {
                        12
                    },
                )
                .text("seconds"),
            );
            if self.model == "minimax-h3" {
                ui.small("H3 uses a fixed 124-frame duration.");
            }
        }
        ui.add_space(10.);
        if self.w.backend == Backend::Easel {
            ui.collapsing("Advanced", |ui| {
                ui.label(RichText::new("Easel model ID").size(12.).color(MUTED));
                ui.add(line_edit(&mut self.model).desired_width(f32::INFINITY));
                ui.label(
                    RichText::new("Model availability is supplied by your Easel connection.")
                        .size(12.)
                        .color(MUTED),
                );
            });
        }
        ui.add_space(12.);
        let valid = !self.prompt.trim().is_empty() && self.kind != Kind::Audio;
        if self.kind == Kind::Audio {
            ui.label("Suno is the default. Its generation connection is not implemented yet.");
        }
        if !valid {
            ui.label(
                RichText::new(if self.kind == Kind::Audio {
                    "Add a style and lyrics to continue."
                } else {
                    "Add a prompt to continue."
                })
                .size(13.)
                .color(MUTED),
            );
        }
        if ui
            .add_enabled(
                valid && self.preparing.is_none(),
                egui::Button::new(RichText::new("Generate").strong())
                    .fill(Color32::from_rgb(12, 108, 174))
                    .min_size(Vec2::new(ui.available_width(), 40.)),
            )
            .clicked()
        {
            self.review_generation();
        }
        ui.label(
            RichText::new("Review the request before submission.")
                .size(12.)
                .color(MUTED),
        );
    }

    pub(super) fn inspector(&mut self, ctx: &egui::Context) {
        self.production_dock(ctx);
    }

    fn workspace_inspector_contents(&mut self, ui: &mut egui::Ui) {
        if self.page == Page::Library {
            let asset = self.ui.library_selection.as_ref()
                .and_then(|id| self.p().assets.iter().find(|a| &a.id == id)).cloned();
            if let Some(asset) = asset {
                ui.strong(&asset.name);
                ui.weak(asset.kind.label());
                if let Some(path) = asset.preview_path() {
                    let width = ui.available_width();
                    reference_preview(ui, &path.to_string_lossy(), Vec2::new(width, width * 9. / 16.));
                }
                if control_button(ui, "Open original").clicked() {
                    self.open_output(&asset.path);
                }
            } else {
                ui.weak("Select an asset to inspect it.");
            }
            return;
        }
        if self.page == Page::Sequencer {
            let shot = self.selected_shot.as_ref().and_then(|id| self.p().shots.iter().position(|s| &s.id == id && !s.black_gap));
            if let Some(index) = shot {
                egui::ScrollArea::vertical().show(ui, |ui| self.board_shot_inspector(ui, index));
            } else {
                ui.weak("Select a shot in the timeline.");
            }
            return;
        }
        let concepts = self.page == Page::Canvas && self.design.view == design_library::DesignView::Library;
        if self.viewing_studio_concepts() {
            self.production_card_inspector(ui);
            return;
        }
        egui::ScrollArea::vertical().id_salt("inspector_scroll").show(ui, |ui| {
            if self.page == Page::Generate { self.composer(ui); return; }
            if !concepts { ui.heading("Inspector"); ui.add_space(12.); }
            if let Some((from, to)) = self.selected_edge.clone() {
                let source = self.p().nodes.iter().find(|n| n.id == from).map(|n| n.title.clone()).unwrap_or_else(|| "Missing source".into());
                let target = self.p().nodes.iter().find(|n| n.id == to).map(|n| n.title.clone()).unwrap_or_else(|| "Missing target".into());
                field_label(ui, "Connection"); ui.label(source); ui.label(RichText::new("to").color(MUTED)); ui.label(target);
                ui.add_space(12.);
                if ui.button("Disconnect").clicked() {
                    self.checkpoint(); self.pm().disconnect(&from, &to); self.selected_edge = None;
                }
                ui.add_space(12.);
                let semantic=self.p().nodes.iter().any(|n|n.id==from && n.concept_kind.is_some()) && self.p().nodes.iter().any(|n|n.id==to && n.shot_id.is_some());
                ui.label(RichText::new(if semantic { "This concept supplies its selected image to the shot. Review attached inputs before generation." } else { "Connected image outputs supply inputs to downstream generators. Notes organize the graph." }).size(13.).color(MUTED));
            } else if let Some(index) = self.selected.as_ref().and_then(|key| self.p().nodes.iter().position(|n| &n.id == key)) {
                if self.p().nodes[index].concept_kind.is_some() || self.p().nodes[index].shot_id.is_some() || self.p().nodes[index].design_role.is_some() {
                    let node_id=self.p().nodes[index].id.clone();
                    self.concept_inspector(ui,index);
                    if self.p().nodes.get(index).is_some_and(|node|node.id==node_id && node.concept_kind.is_none()) {
                        self.concept_source_history(ui,index);
                    }
                    return;
                }
                field_label(ui, "Name");
                ui.add(line_edit(&mut self.pm().nodes[index].title).desired_width(f32::INFINITY));
                field_label(ui, "Prompt / annotation");
                ui.add(text_area(&mut self.pm().nodes[index].prompt).desired_width(f32::INFINITY).desired_rows(6));
                ui.add_space(12.);
                if ui.button("Copy prompt to generator").clicked() {
                    let node = self.p().nodes[index].clone();
                    let kind = if node.kind == Kind::Text { Kind::Image } else { node.kind };
                    let generation = Generation { model: self.w.backend.default_model(&kind).into(), resolution: if kind == Kind::Image { "2k" } else { "hd" }.into(), ..Default::default() };
                    self.prepare_generation(node.prompt,kind,generation,None,Some(node.id));
                }
                let key = self.p().nodes[index].id.clone();
                if ui.button("Start connection here").clicked() { self.link_from = Some(key.clone()); }
                if let Some(from) = self.link_from.clone() {
                    let name = self.p().nodes.iter().find(|n| n.id == from).map(|n| n.title.as_str()).unwrap_or("Source");
                    ui.label(RichText::new(format!("Connecting from {name}")).size(12.).color(BLUE));
                    if ui.add_enabled(from != key, egui::Button::new("Connect to this node")).clicked() {
                        self.checkpoint(); self.pm().connect(&from, &key); self.link_from = None;
                    }
                    if ui.button("Cancel connection").clicked() { self.link_from = None; }
                }
                ui.add_space(16.); ui.separator();
                if ui.button(RichText::new("Remove node").color(Color32::from_rgb(231, 155, 150))).clicked() {
                    self.checkpoint(); self.pm().remove_node(&key); self.selected = None; self.selected_edge = None;
                }
                ui.add_space(12.);
                ui.label(RichText::new("Drag between ports to connect nodes. Select a wire to inspect or disconnect it.").size(13.).color(MUTED));
            } else {
                ui.label(RichText::new("Select a node or connection to inspect it.").color(MUTED));
            }
        });
    }

    fn board_shot_inspector(&mut self, ui: &mut egui::Ui, index: usize) {
        let shot = self.p().shots[index].clone();
        let name_label = input_label(ui, "Shot name");
        ui.add(form_input(&mut self.pm().shots[index].title))
            .labelled_by(name_label.id);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.p().scene_title(&shot.scene)).color(MUTED));
            ui.add(
                egui::DragValue::new(&mut self.pm().shots[index].duration)
                    .range(0.5..=60.)
                    .clamp_existing_to_range(false)
                    .speed(0.25)
                    .prefix("Duration  ")
                    .suffix(" s"),
            )
            .on_hover_text("Editorial duration");
        });
        ui.separator();
        let height = (ui.available_height() - 52.).max(0.);
        egui::ScrollArea::vertical()
            .id_salt(("board_shot_details", &shot.id))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.push_id(("board_shot", &shot.id), |ui| {
                    ui.collapsing("Video prompt", |ui| {
                        let mut prompt = self.p().shots[index].description.clone();
                        self.concept_prompt_editor(
                            ui,
                            &mut prompt,
                            Some(&shot.id),
                            egui::Id::new(("board_video_prompt", &shot.id)),
                        );
                        self.pm().shots[index].description = prompt;
                    });
                    ui.collapsing("Camera direction", |ui| {
                        camera_editor(ui, &mut self.pm().shots[index].camera);
                    });
                    ui.add_space(4.);
                    self.shot_concept_inputs(ui, index);
                    ui.add_space(8.);
                    ui.separator();
                    ui.collapsing("Media details", |ui| {
                        let outputs = self.p().shot_outputs(&shot.id);
                        let images = outputs.iter().filter(|a| a.kind == Kind::Image).count();
                        let videos = outputs.iter().filter(|a| a.kind == Kind::Video).count();
                        let selected_name = |id: Option<&str>, kind: Kind| {
                            id.and_then(|id| {
                                self.p()
                                    .assets
                                    .iter()
                                    .find(|a| a.id == id && a.kind == kind)
                            })
                            .or_else(|| {
                                self.p()
                                    .assets
                                    .iter()
                                    .find(|a| Some(&a.id) == shot.asset.as_ref() && a.kind == kind)
                            })
                            .map(|asset| asset.name.as_str())
                            .unwrap_or("None selected")
                        };
                        egui::Grid::new("shot_info")
                            .num_columns(2)
                            .min_row_height(18.)
                            .spacing(Vec2::new(12., 4.))
                            .show(ui, |ui| {
                                for (label, value) in [
                                    ("Anchor frames", images.to_string()),
                                    ("Video takes", videos.to_string()),
                                    ("Aspect ratio", shot.generation.aspect_ratio.clone()),
                                    (
                                        "Selected anchor",
                                        selected_name(shot.anchor_asset.as_deref(), Kind::Image)
                                            .to_owned(),
                                    ),
                                    (
                                        "Selected video",
                                        selected_name(shot.video_asset.as_deref(), Kind::Video)
                                            .to_owned(),
                                    ),
                                ] {
                                    ui.label(RichText::new(label).size(12.).color(MUTED));
                                    ui.add(egui::Label::new(value).wrap());
                                    ui.end_row();
                                }
                            });
                    });
                });
            });
        ui.separator();
        if ui
            .add_sized(
                [ui.available_width(), 36.],
                primary_button("Open generations"),
            )
            .clicked()
        {
            self.ui.storyboard_view = StoryboardView::Generations;
        }
    }

    pub(super) fn shot_inspector(&mut self, ui: &mut egui::Ui, index: usize) {
        let shot = self.p().shots[index].clone();
        if !self.is_graph_workspace() {
            ui.add(egui::Label::new(RichText::new(&shot.title).size(16.).strong()).wrap());
            ui.label(
                RichText::new(format!(
                    "{} / {:.2}s",
                    self.p().scene_title(&shot.scene),
                    shot.duration
                ))
                .size(12.)
                .color(MUTED),
            );
            ui.add_space(6.);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
                for (media, label) in [(ShotMedia::Image, "Image"), (ShotMedia::Video, "Video")] {
                    if ui
                        .add_sized(
                            [width, 30.],
                            egui::Button::new(label).selected(self.ui.shot_media == media),
                        )
                        .clicked()
                    {
                        self.ui.shot_media = media;
                    }
                }
            });
            ui.separator();
            ui.label(RichText::new(self.w.backend.label()).size(12.).color(MUTED));
        }
        let image = self.ui.shot_media == ShotMedia::Image;
        let kind = if image { Kind::Image } else { Kind::Video };
        let latest = self.p().jobs.iter().rev()
            .find(|job| job.shot.as_ref() == Some(&shot.id) && job.kind == kind).cloned();
        let has_recovery = latest.as_ref().is_some_and(|job| !job.downloaded && job.mcp.is_some());
        let footer_height = if has_recovery { 144. } else { 82. };
        let height = (ui.available_height() - footer_height).max(0.);
        egui::ScrollArea::vertical()
            .id_salt(("shot_settings", &shot.id, image))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| self.shot_settings(ui, index, image));
        if !self
            .p()
            .shots
            .get(index)
            .is_some_and(|current| current.id == shot.id)
        {
            return;
        }
        ui.separator();
        let busy = self.preparing.is_some()
            || self
                .p()
                .jobs
                .iter()
                .filter(|j| j.shot.as_ref() == Some(&shot.id) && j.kind == kind)
                .any(|j| !j.terminal() || self.busy.contains(&format!("download:{}", j.id)));
        let current = &self.p().shots[index];
        let has_prompt = !(if image {
            &current.anchor_prompt
        } else {
            &current.description
        })
        .trim()
        .is_empty();
        let model = if image {
            self.w.backend.default_model(&Kind::Image)
        } else {
            &current.generation.model
        };
        let readiness = inputs::compile(
            self.p(),
            Some(&shot.id),
            None,
            &kind,
            model,
            if image {
                &current.anchor_prompt
            } else {
                &current.description
            },
        );
        let supported = readiness.is_ok();
        let label = match (
            image,
            shot.anchor_asset.is_some(),
            shot.video_asset.is_some(),
        ) {
            (true, true, _) => "Regenerate anchor image",
            (true, false, _) => "Generate anchor image",
            (false, _, true) => "Generate another take",
            (false, _, false) => "Generate shot",
        };
        if ui
            .add_enabled(
                !busy && has_prompt && supported,
                primary_button(label)
                    .min_size(Vec2::new(ui.available_width(), 36.)),
            )
            .clicked()
        {
            self.stage_shot_generation(index, kind);
        }
        if let Err(error) = readiness {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        } else if !has_prompt {
            ui.small("Add a prompt to generate a take.");
        } else if let Some(job) = latest {
            if job.ready_for_studio_import() {
                ui.small("Ready in Studio · Awaiting local import").on_hover_text(&job.download_error);
            } else if !job.download_error.is_empty() {
                ui.add(egui::Label::new(RichText::new(&job.download_error).small()).truncate())
                    .on_hover_text(&job.download_error);
            } else {
                ui.small(if job.downloaded { "Take ready" } else { job.status_label() });
            }
            let project_id = self.p().id.clone();
            self.studio_job_action(ui, &project_id, &job);
        }

    }

    pub(super) fn settings_drawer(&mut self, ctx: &egui::Context) {
        if !self.ui.settings_open {
            return;
        }
        let inset = if ctx.screen_rect().width() >= 1100. {
            46
        } else {
            20
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(inset, 0)),
            )
            .show(ctx, |ui| {
                settings_measure(ui, |ui| {
                    ui.add_space(if ctx.screen_rect().height() < 720. {
                        16.
                    } else {
                        32.
                    });
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 40.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(RichText::new("Settings").size(30.).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_button(ui, Icon::Close, "Close Settings", false).clicked() {
                                    self.ui.settings_open = false;
                                }
                            });
                        },
                    );
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        for (tab, label) in [(SettingsTab::General, "General"), (SettingsTab::Agent, "Agent")] {
                            if control_chip(ui, label, self.ui.settings_tab == tab).clicked() {
                                self.ui.settings_tab = tab;
                            }
                        }
                    });
                    ui.add_space(12.);
                    ui.separator();
                });
                let tab = self.ui.settings_tab;
                egui::ScrollArea::vertical()
                    .id_salt(("workspace_settings", tab == SettingsTab::Agent))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        settings_measure(ui, |ui| match tab {
                            SettingsTab::General => self.settings(ui),
                            SettingsTab::Agent => self.agent_settings(ui),
                        });
                    });
            });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.ui.settings_open = false;
        }
        if !self.ui.settings_open {
            self.ui.settings_tab = SettingsTab::General;
        }
    }

    fn shot_settings(&mut self, ui: &mut egui::Ui, index: usize, image: bool) {
        let shot = self.p().shots[index].clone();
        field_label(ui, if image { "Anchor image prompt" } else { "Video prompt" });
        let mut prompt = if image { shot.anchor_prompt.clone() } else { shot.description.clone() };
        self.concept_prompt_editor(ui, &mut prompt, Some(&shot.id), egui::Id::new(("shot_prompt", &shot.id, image)));
        if image {
            self.pm().shots[index].anchor_prompt = prompt;
        } else {
            self.pm().shots[index].description = prompt;
            field_label(ui, "Camera direction");
            camera_editor(ui, &mut self.pm().shots[index].camera);
        }
        egui::CollapsingHeader::new("Generation settings")
            .id_salt(("generation_settings", &shot.id, image))
            .show(ui, |ui| {
        if image {
            field_label(ui, "Image model");
            ui.label(
                RichText::new(model_name(self.w.backend.default_model(&Kind::Image))).strong(),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Aspect ratio").size(12.).color(MUTED));
                egui::ComboBox::from_id_salt("shot_aspect")
                    .width(100.)
                    .selected_text(&self.p().shots[index].generation.aspect_ratio)
                    .show_ui(ui, |ui| {
                        for ratio in ["16:9", "9:16", "1:1", "4:3"] {
                            ui.selectable_value(
                                &mut self.pm().shots[index].generation.aspect_ratio,
                                ratio.into(),
                                ratio,
                            );
                        }
                    });
                ui.label(RichText::new("2k").size(12.).color(MUTED));
            });
            ui.collapsing("Prompt tools", |ui| {
                if ui.button("Use opening paragraph of video prompt").clicked() {
                    self.pm().shots[index].anchor_prompt = self.p().shots[index]
                        .description
                        .split("\n\n")
                        .next()
                        .unwrap_or("")
                        .into();
                }
            });
            ui.add_space(8.);
            let jobs: Vec<_> = self
                .p()
                .jobs
                .iter()
                .filter(|j| j.shot.as_ref() == Some(&shot.id) && j.kind == Kind::Image)
                .cloned()
                .collect();
            if let Some(job) = jobs.last() {
                ui.collapsing(format!("Anchor activity / {}", job.status_label()), |ui| {
                    self.job_list(ui, vec![job.clone()])
                });
            }
        } else {
            field_label(ui, "Video model");
            let mut choices: Vec<&str> = if self.w.backend == Backend::BflStudio {
                vec!["flux-3-omni", "flux-3-video", "flux-3-max"]
            } else {
                vec!["ltx-2.5", "minimax-h3"]
            };
            let current_model = self.p().shots[index].generation.model.clone();
            if !choices.contains(&current_model.as_str()) {
                choices.insert(0, &current_model);
            }
            egui::ComboBox::from_id_salt("shot_video_model")
                .width(ui.available_width())
                .selected_text(model_name(&current_model))
                .show_ui(ui, |ui| {
                    for model in choices {
                        ui.selectable_value(
                            &mut self.pm().shots[index].generation.model,
                            model.into(),
                            model_name(model),
                        );
                    }
                });
            if self.w.backend == Backend::BflStudio {
                ui.columns(3, |columns| {
                    columns[0].label(RichText::new("Duration").size(12.).color(MUTED));
                    columns[0].add(
                        egui::DragValue::new(&mut self.pm().shots[index].generation.seconds)
                            .range(5..=20)
                            .suffix(" s"),
                    );
                    let ui = &mut columns[1];
                    ui.label(RichText::new("Resolution").size(12.).color(MUTED));
                    let resolutions: &[&str] = if current_model == "flux-3-max" {
                        &["hd", "fhd"]
                    } else {
                        &["hd", "fhd", "qhd", "uhd"]
                    };
                    egui::ComboBox::from_id_salt(("shot_video_resolution", &shot.id))
                        .width(ui.available_width())
                        .selected_text(self.p().shots[index].generation.resolution.to_uppercase())
                        .show_ui(ui, |ui| {
                            for value in resolutions {
                                ui.selectable_value(
                                    &mut self.pm().shots[index].generation.resolution,
                                    (*value).into(),
                                    value.to_uppercase(),
                                );
                            }
                        });
                    let ui = &mut columns[2];
                    ui.label(RichText::new("Aspect ratio").size(12.).color(MUTED));
                    egui::ComboBox::from_id_salt(("shot_video_aspect", &shot.id))
                        .width(ui.available_width())
                        .selected_text(&self.p().shots[index].generation.aspect_ratio)
                        .show_ui(ui, |ui| {
                            for ratio in ["16:9", "9:16", "1:1", "4:3", "3:4", "3:2", "2:3"] {
                                ui.selectable_value(
                                    &mut self.pm().shots[index].generation.aspect_ratio,
                                    ratio.into(),
                                    ratio,
                                );
                            }
                        });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Duration").size(12.).color(MUTED));
                    ui.add(
                        egui::DragValue::new(&mut self.pm().shots[index].generation.seconds)
                            .range(5..=20)
                            .suffix(" s"),
                    );
                });
            }
            let anchor = self
                .p()
                .assets
                .iter()
                .find(|a| Some(&a.id) == shot.anchor_asset.as_ref())
                .cloned();
            let usable_anchor = anchor.as_ref().is_some_and(|a| {
                self.w.backend == Backend::Easel
                    || ["flux-3-video", "flux-3-max"].contains(&shot.generation.model.as_str())
                    || (a.backend == Backend::BflStudio
                        && a.origin == crate::bfl::BASE
                        && a.remote_asset_id.is_some())
            });
            field_label(ui, "Image reference");
            ui.add_enabled(
                usable_anchor,
                egui::Checkbox::new(
                    &mut self.pm().shots[index].use_anchor,
                    "Use this shot's anchor",
                ),
            );
            if self.p().shots[index].use_anchor && usable_anchor {
                ui.label(
                    RichText::new(
                        if ["flux-3-omni", "flux-3-video", "flux-3-max"]
                            .contains(&shot.generation.model.as_str())
                        {
                            "Pins this image as the exact first frame."
                        } else {
                            "Guides appearance; does not pin the first frame."
                        },
                    )
                    .size(12.)
                    .color(MUTED),
                );
            } else if !usable_anchor {
                ui.label(
                    RichText::new("Generate an anchor in the Image tab to use a reference.")
                        .size(12.)
                        .color(MUTED),
                );
            }
            if self.w.backend == Backend::BflStudio && shot.generation.model == "flux-3-omni" {
                ui.label(RichText::new("Studio accepts a start frame or named concept references. Turn off the anchor to use direct concepts; conflicting inputs are blocked before generation.").size(12.).color(MUTED));
            }
            self.continuity_controls(ui, index);
            let jobs: Vec<_> = self
                .p()
                .jobs
                .iter()
                .filter(|j| j.shot.as_ref() == Some(&shot.id) && j.kind == Kind::Video)
                .cloned()
                .collect();
            if let Some(job) = jobs.last() {
                ui.collapsing(format!("Video activity / {}", job.status_label()), |ui| {
                    self.job_list(ui, vec![job.clone()])
                });
            }
            if !shot.unit.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Unit {} / editorial shot {:.2}s",
                        shot.unit, shot.duration
                    ))
                    .size(12.)
                    .color(MUTED),
                );
            }
        }
        });
        self.shot_concept_inputs(ui, index);
        ui.add_space(10.);
        ui.separator();
        ui.collapsing("Shot & scene details", |ui| {
            field_label(ui, "Shot name");
            ui.add(line_edit(&mut self.pm().shots[index].title));
            let scenes = self.p().scenes.clone();
            egui::ComboBox::from_id_salt("shot_scene")
                .selected_text(self.p().scene_title(&shot.scene))
                .show_ui(ui, |ui| {
                    for scene in scenes {
                        ui.selectable_value(
                            &mut self.pm().shots[index].scene,
                            scene.id,
                            scene.title,
                        );
                    }
                });
            ui.add(
                egui::Slider::new(&mut self.pm().shots[index].duration, 0.5..=60.)
                    .text("editorial seconds"),
            );
            for (image, label) in [(true, "Selected anchor"), (false, "Selected video")] {
                field_label(ui, label);
                let assets: Vec<_> = self
                    .p()
                    .assets
                    .iter()
                    .filter(|a| a.kind == if image { Kind::Image } else { Kind::Video })
                    .cloned()
                    .collect();
                let selected = if image {
                    self.p().shots[index].anchor_asset.clone()
                } else {
                    self.p().shots[index].video_asset.clone()
                };
                let mut chosen = selected.clone();
                egui::ComboBox::from_id_salt(("shot_asset", image))
                    .width(ui.available_width())
                    .selected_text(
                        assets
                            .iter()
                            .find(|a| Some(&a.id) == selected.as_ref())
                            .map(|a| a.name.as_str())
                            .unwrap_or("None"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut chosen, None, "None");
                        for asset in assets {
                            ui.selectable_value(&mut chosen, Some(asset.id), asset.name);
                        }
                    });
                if chosen != selected {
                    self.pm().remember_shot_outputs(&shot.id);
                    if let Some(asset) = chosen {
                        if !self.p().shots[index].output_assets.contains(&asset) {
                            self.pm().shots[index].output_assets.push(asset.clone());
                        }
                        if let Err(error) = self.pm().select_shot_output(&shot.id, &asset) {
                            self.notice = error;
                        }
                    } else if image {
                        let current = &mut self.pm().shots[index];
                        current.anchor_asset = None;
                        current.use_anchor = false;
                    } else {
                        let current = &mut self.pm().shots[index];
                        current.video_asset = None;
                        current.edit = None;
                    }
                    self.ui.preview_output = None;
                }
            }
            let current = &mut self.pm().shots[index];
            current.asset = current
                .anchor_asset
                .clone()
                .or_else(|| current.video_asset.clone());
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(index > 0, egui::Button::new("Move up"))
                    .clicked()
                {
                    self.pm().shots.swap(index, index - 1);
                }
                if ui
                    .add_enabled(
                        index + 1 < self.p().shots.len(),
                        egui::Button::new("Move down"),
                    )
                    .clicked()
                {
                    self.pm().shots.swap(index, index + 1);
                }
            });
            self.delete_shot_menu(ui, &shot);
        });
        if !self
            .p()
            .shots
            .get(index)
            .is_some_and(|current| current.id == shot.id)
        {
            return;
        }
        ui.collapsing(
            format!("Prompt history ({})", shot.prompt_ids.len()),
            |ui| {
                for key in &shot.prompt_ids {
                    if let Some(record) = self.p().prompts.iter().find(|p| &p.id == key).cloned() {
                        ui.label(&record.title);
                        if ui
                            .button(format!(
                                "Use {} version {}",
                                record.kind.label(),
                                &key[..key.len().min(8)]
                            ))
                            .clicked()
                        {
                            if record.kind == Kind::Image {
                                self.pm().shots[index].anchor_prompt = record.text;
                            } else {
                                self.pm().shots[index].description = record.text;
                            }
                        }
                        for source in record.sources {
                            ui.add(
                                egui::Label::new(RichText::new(source).size(12.).color(MUTED))
                                    .wrap(),
                            );
                        }
                    }
                }
            },
        );
    }

    pub(super) fn close_card_video(&mut self) {
        if self.ui.card_video.take().is_some() {
            self.preview.dismiss_inline();
        }
    }

    pub(super) fn close_hidden_card_video(&mut self, width: f32) {
        let hidden = self.ui.card_video.as_ref().is_some_and(|playback| {
            self.ui.settings_open
                || playback.project != self.p().id
                || match &playback.surface {
                    CardSurface::Library => !matches!(self.page, Page::Library | Page::Generate),
                    CardSurface::Graph { board, .. } => {
                        !self.graph_board_visible(board)
                            || (self.page != Page::Storyboard && width < 900.
                                && self.show_inspector == Some(true)
                                && !self.split_inspector(width) && self.has_inspector())
                    }
                    CardSurface::Storyboard(_) => {
                        self.page != Page::Storyboard
                            || self.ui.storyboard_view != StoryboardView::Board
                    }
                }
        });
        if hidden {
            self.close_card_video();
        }
    }

    fn card_media(
        &mut self,
        ui: &mut egui::Ui,
        surface: CardSurface,
        asset: Option<&Asset>,
        still: Option<&Asset>,
        width: f32,
    ) -> bool {
        let in_library = surface == CardSurface::Library;
        let target = asset.filter(|a| a.kind == Kind::Video).map(|a| CardVideo {
            project: self.p().id.clone(),
            asset: a.id.clone(),
            surface,
        });
        let active = target.is_some() && self.ui.card_video == target;
        let size = Vec2::new(width, width * 9. / 16.);
        if active && ui.is_rect_visible(Rect::from_min_size(ui.next_widget_position(), size)) {
            self.preview.show_inline(ui, &asset.unwrap().path, size);
            return true;
        }
        if active {
            self.preview.pause();
        }
        let (rect, response) = ui.allocate_exact_size(
            size,
            if (target.is_some() || in_library && asset.is_some()) && !active {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        if in_library && response.clicked() {
            self.ui.library_selection = asset.map(|a| a.id.clone());
        }
        ui.painter().rect_filled(rect, 4., FIELD);
        if let Some(path) = asset
            .and_then(|asset| video_posters::for_asset(ui, asset, rect))
            .or_else(|| still.and_then(Asset::preview_path))
        {
            paint_reference(ui, &path.to_string_lossy(), rect);
        } else if target.is_none() {
            paint_icon(
                ui.painter(),
                rect.center(),
                if asset.is_some_and(|a| a.kind == Kind::Audio) {
                    Icon::Audio
                } else {
                    Icon::Image
                },
                MUTED,
                1.1,
            );
        }
        if let Some(target) = target.filter(|_| !active) {
            let label = format!("Play {} in place", asset.unwrap().name);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            let focused = response.hovered() || response.has_focus();
            let painter = ui.painter();
            painter.circle_filled(
                rect.center(),
                18.,
                if focused {
                    ACTIVE
                } else {
                    Color32::from_black_alpha(180)
                },
            );
            if focused {
                painter.circle_stroke(rect.center(), 18., Stroke::new(1.0_f32, BLUE));
            }
            paint_icon(painter, rect.center(), Icon::Play, TEXT, 1.04);
            if response
                .on_hover_text(label)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.close_card_video();
                self.ui.card_video = Some(target);
                ui.ctx().request_repaint();
            }
        }
        active
    }

    fn library_card(&mut self, ui: &mut egui::Ui, asset: &Asset, width: f32) {
        let active = self.card_media(ui, CardSurface::Library, Some(asset), None, width);

        ui.horizontal(|ui| {
            let label_width = (width - if active { 74. } else { 40. }).max(20.);
            ui.allocate_ui_with_layout(
                Vec2::new(label_width, 36.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    let selected = self.ui.library_selection.as_ref() == Some(&asset.id);
                    if ui.selectable_label(selected, RichText::new(&asset.name).strong())
                        .on_hover_text(format!("{} · {}", asset.name, asset.kind.label())).clicked() {
                        self.ui.library_selection = Some(asset.id.clone());
                    }
                    ui.label(RichText::new(asset.kind.label()).size(11.).color(MUTED));
                },
            );
            if active && icon_button(ui, Icon::Close, "Close inline preview", false).clicked() {
                self.close_card_video();
                ui.ctx().request_repaint();
            }
            let more = icon_button(ui, Icon::More, "Asset actions", false);
            let menu = more.id.with("actions");
            if more.clicked() {
                ui.memory_mut(|m| m.toggle_popup(menu));
            }
            let command = egui::popup::popup_below_widget(
                ui,
                menu,
                &more,
                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(166.);
                    if ui.button("Add to storyboard").clicked() {
                        return Some(0);
                    }
                    if asset.kind == Kind::Image {
                        ui.collapsing("Set as concept default…", |ui| {
                            let key = ui.make_persistent_id(("library_concept_search", &asset.id));
                            let mut query = ui.data_mut(|data| data.get_temp::<String>(key)).unwrap_or_default();
                            ui.add(line_edit(&mut query).hint_text("@ Find a concept"));
                            ui.data_mut(|data| data.insert_temp(key, query.clone()));
                            ui.weak("Changes the default; already pinned images stay put.");
                            let choices = mentions::matching_concept_tags(self.p(), &query);
                            if choices.is_empty() {
                                ui.weak("No matching concepts.");
                            }
                            egui::ScrollArea::vertical().max_height(210.).show(ui, |ui| {
                                for (id, title, handle) in choices {
                                    if ui.add(egui::Button::new(format!("{title} · @{handle}")).truncate()).clicked() {
                                        if let Err(error) = self.set_concept_default_from_library(&id, &asset.id) {
                                            self.notice = error;
                                        }
                                        ui.memory_mut(|memory| memory.close_popup());
                                    }
                                }
                            });
                        });
                    }
                    if ui.button("Export original").clicked() {
                        return Some(1);
                    }
                    if ui.button("Open original").clicked() {
                        return Some(2);
                    }
                    None
                },
            )
            .flatten();
            if let Some(command) = command {
                ui.memory_mut(|m| m.close_popup());
                match command {
                    0 => {
                        self.close_card_video();
                        let key = id();
                        let scene = self.ensure_scene();
                        self.pm().shots.push(Shot {
                            id: key.clone(),
                            scene,
                            title: asset.name.clone(),
                            description: String::new(),
                            duration: 4.,
                            asset: Some(asset.id.clone()),
                            ..Default::default()
                        });
                        self.selected_shot = Some(key);
                        self.ui.storyboard_view = StoryboardView::Board;
                        self.page = Page::Storyboard;
                    }
                    1 => self.export_original(asset),
                    _ => {
                        self.close_card_video();
                        self.open_output(&asset.path);
                    }
                }
            }
        });
    }

    fn library_generation_activity(&mut self, ui: &mut egui::Ui) {
        use egui::collapsing_header::CollapsingState;
        use LibraryJobState::*;
        let project = self.p().id.clone();
        let rows = self.p().jobs.iter().rev().map(|job| {
            let downloading = self.busy.contains(&format!("download:{}", job.id));
            let studio_working = self.busy.contains(&format!("studio:{}", job.submission_id));
            let (state, label) = library_job_state(job, downloading, studio_working);
            (job.clone(), state, label.to_owned())
        }).collect::<Vec<_>>();
        let audio = self.concept_audio.generating_concept(&project).map(|concept| {
            self.p().nodes.iter().find(|node| node.id == concept)
                .map_or("ElevenLabs audio".to_owned(), |node| format!("{} · audio", node.title))
        });
        if rows.is_empty() && audio.is_none() {
            return;
        }
        let running = audio.is_some() || rows.iter().any(|(_, state, _)| *state == Running);
        let pending = usize::from(audio.is_some()) + rows.iter()
            .filter(|(_, state, _)| matches!(state, Running | Queued)).count();
        let attention = rows.iter().filter(|(_, state, _)| *state == Attention).count();
        let history = rows.iter().filter(|(_, state, _)| *state == History)
            .map(|(job, _, _)| job.clone()).rev().collect::<Vec<_>>();
        let reduce_motion = self.ui.reduce_motion;
        let id = ui.make_persistent_id(("library_activity", &project));
        egui::Frame::new().fill(PANEL).inner_margin(12).corner_radius(7)
            .stroke(Stroke::new(1_f32, BORDER)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let disclosure = CollapsingState::load_with_default_open(ui.ctx(), id, false);
                let mut toggle = false;
                let mut header = disclosure.show_header(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        toggle = control_button(ui, "Generation activity").clicked();
                        if ui.available_width() > 320. {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.horizontal(|ui| library_job_counts(ui, pending, running, attention, reduce_motion));
                            });
                        } else {
                            library_job_counts(ui, pending, running, attention, reduce_motion);
                        }
                    });
                });
                if toggle {
                    header.toggle();
                }
                header.body_unindented(|ui| {
                    if let Some(title) = audio.as_deref() {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
                            paint_icon(ui.painter(), r.center(), Icon::Audio, MUTED, 0.76);
                            ui.label(title);
                            let color = library_job_indicator(ui, Running, reduce_motion);
                            ui.label(RichText::new("Generating").color(color));
                        });
                    }
                    for (job, state, label) in rows.iter().filter(|(_, state, _)| *state != History) {
                        ui.separator();
                        let title = job.shot.as_ref().and_then(|id| self.p().shots.iter().find(|s| &s.id == id))
                            .map(|s| s.title.as_str())
                            .or_else(|| job.node.as_ref().and_then(|id| self.p().nodes.iter().find(|n| &n.id == id)).map(|n| n.title.as_str()))
                            .filter(|title| !title.trim().is_empty())
                            .or_else(|| job.input_snapshot.as_ref().map(|input| input.authored_prompt.trim()).filter(|prompt| !prompt.is_empty()))
                            .unwrap_or(job.kind.label()).to_owned();
                        let kind = match job.kind {
                            Kind::Video => Icon::Sequence,
                            Kind::Audio => Icon::Audio,
                            _ => Icon::Image,
                        };
                        let details = id.with(("job_details", &job.id, &job.submission_id));
                        let mut open = ui.data_mut(|data| data.get_temp::<bool>(details)).unwrap_or(false);
                        let wide = ui.available_width() >= 650.;
                        ui.push_id(details, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let width = if wide { (ui.available_width() * 0.45).min(440.) } else { 172. };
                                ui.allocate_ui_with_layout(Vec2::new(width, 24.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
                                    paint_icon(ui.painter(), r.center(), kind, MUTED, 0.76);
                                    ui.add(egui::Label::new(&title).truncate()).on_hover_text(&title);
                                });
                                let color = library_job_indicator(ui, *state, reduce_motion);
                                ui.label(RichText::new(label).color(color));
                                if wide && !open && *state == Attention && !job.download_error.is_empty() {
                                    let reason = job.download_error.split(". ").next().unwrap_or_default();
                                    let width = (ui.available_width() - 98.).clamp(0., 280.);
                                    if width > 100. {
                                        ui.add_sized([width, 24.], egui::Label::new(RichText::new(reason).color(MUTED)).truncate())
                                            .on_hover_text(&job.download_error);
                                    }
                                }
                                if control_button(ui, if open { "Hide details" } else { "Details" }).clicked() {
                                    open = !open;
                                }
                            });
                            if open {
                                ui.add_space(4.);
                                ui.indent("inline_details", |ui| {
                                    ui.spacing_mut().item_spacing.y = 6.;
                                    self.job_details(ui, job);
                                });
                                ui.add_space(8.);
                            }
                        });
                        ui.data_mut(|data| data.insert_temp(details, open));
                    }
                    if !history.is_empty() {
                        ui.separator();
                        CollapsingState::load_with_default_open(ui.ctx(), id.with("history"), false)
                            .show_header(ui, |ui| {
                                library_job_indicator(ui, History, reduce_motion);
                                ui.label("Completed history");
                            }).body_unindented(|ui| self.job_list(ui, history));
                    }
                });
            });
        ui.add_space(8.);
    }

    pub(super) fn library(&mut self, ui: &mut egui::Ui, session_only: bool) {
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            ui.heading(if session_only {
                self.p()
                    .sessions
                    .get(self.session)
                    .map(String::as_str)
                    .unwrap_or("Session outputs")
            } else {
                "Library"
            });
            if !session_only {
                ui.add_space(8.);
                let label = "Import media";
                let text_width = ui.fonts(|fonts| fonts.layout_no_wrap(
                    label.into(), egui::FontId::proportional(13.), TEXT,
                ).size().x);
                if ui.add_enabled_ui(self.file_task.is_none(), |ui| {
                    action_row(ui, Vec2::new(text_width + 48., 34.), Icon::Import,
                        label, Some(label), false, true)
                }).inner.on_disabled_hover_text("Finish the current file action first.").clicked()
                {
                    self.import();
                }
            }
        });
        ui.add_space(12.);
        let session = self
            .p()
            .sessions
            .get(self.session)
            .cloned()
            .unwrap_or_default();
        let available: Vec<_> = self
            .p()
            .assets
            .iter()
            .filter(|a| !session_only || a.session == session)
            .cloned()
            .collect();
        ui.horizontal(|ui| {
            for (kind, label) in [
                (None, "All"),
                (Some(Kind::Image), "Images"),
                (Some(Kind::Video), "Videos"),
                (Some(Kind::Audio), "Audio"),
            ] {
                let count = available
                    .iter()
                    .filter(|a| kind.as_ref().is_none_or(|k| k == &a.kind))
                    .count();
                ui.selectable_value(&mut self.asset_filter, kind, format!("{label}  {count}"));
            }
        });
        ui.add_space(8.);
        ui.separator();
        ui.add_space(10.);
        if !available.is_empty() {
            ui.add(
                line_edit(&mut self.search)
                    .desired_width(ui.available_width().min(360.))
                    .hint_text("Search assets"),
            );
            ui.add_space(10.);
        }
        let assets: Vec<_> = available
            .iter()
            .filter(|a| {
                self.asset_filter.as_ref().is_none_or(|k| &a.kind == k)
                    && a.name.to_lowercase().contains(&self.search.to_lowercase())
            })
            .cloned()
            .collect();
        if self.ui.card_video.as_ref().is_some_and(|playing| {
            playing.surface == CardSurface::Library
                && !assets
                    .iter()
                    .any(|a| a.id == playing.asset && a.kind == Kind::Video)
        }) {
            self.close_card_video();
        }
        egui::ScrollArea::vertical()
            .id_salt("asset_collection")
            .show(ui, |ui| {
                if !session_only {
                    self.library_generation_activity(ui);
                } else if !self.p().jobs.is_empty() {
                    let active = self
                        .p()
                        .jobs
                        .iter()
                        .filter(|job| job.reserves_target())
                        .count();
                    let title = if active == 0 {
                        "Generation activity".into()
                    } else {
                        format!("Generation activity · {active} pending")
                    };
                    egui::CollapsingHeader::new(title)
                        .id_salt("library_jobs")
                        .default_open(session_only || assets.is_empty())
                        .show(ui, |ui| self.jobs(ui));
                    ui.add_space(8.);
                }
                if assets.is_empty() {
                    empty_state(
                        ui,
                        if available.is_empty() && !self.p().jobs.is_empty() {
                            "Outputs appear here after download"
                        } else if available.is_empty() {
                            "Your next frame starts here"
                        } else {
                            "No matching assets"
                        },
                        if session_only {
                            "Use the generator to create an asset, or import a reference in Library."
                        } else {
                            "Import references and finished media to build your film."
                        },
                        Icon::Image,
                    );
                } else {
                    let columns =
                        ((ui.available_width() + 16.) / 270.).floor().clamp(1., 3.) as usize;
                    let width = ((ui.available_width() - 16. * (columns - 1) as f32)
                        / columns as f32
                        - 16.)
                        .max(132.);
                    egui::Grid::new("asset_grid")
                        .spacing(Vec2::new(16., 16.))
                        .num_columns(columns)
                        .show(ui, |ui| {
                            for (index, asset) in assets.iter().enumerate() {
                                ui.push_id(&asset.id, |ui| {
                                    media_card().show(ui, |ui| {
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.set_width(width);
                                                self.library_card(ui, asset, width);
                                            },
                                        );
                                    });
                                });
                                if (index + 1) % columns == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                }
            });
    }

    pub(super) fn collection_picker(&mut self, ui: &mut egui::Ui) {
        let mut collections = Vec::new();
        for scene in &self.p().scenes {
            if !collections.contains(&scene.collection) {
                collections.push(scene.collection.clone());
            }
        }
        let before = self.collection.clone();
        egui::ComboBox::from_id_salt("story_collection")
            .width(ui.available_width().min(260.))
            .truncate()
            .selected_text(if self.collection.is_empty() {
                "Choose collection"
            } else {
                &self.collection
            })
            .show_ui(ui, |ui| {
                for collection in collections {
                    ui.selectable_value(&mut self.collection, collection.clone(), collection);
                }
            });
        if before != self.collection {
            self.selected_scene = None;
            self.selected_shot = self.visible_shots().first().map(|s| s.id.clone());
        }
    }

    pub(super) fn prompt_library(&mut self, ui: &mut egui::Ui) {
        ui.heading("Prompt library");
        ui.label(
            RichText::new(format!(
                "{} authored prompts / source history preserved",
                self.p().prompts.len()
            ))
            .color(MUTED),
        );
        ui.add_space(12.);
        let mut categories = vec!["All".to_string()];
        for prompt in &self.p().prompts {
            if !categories.contains(&prompt.category) {
                categories.push(prompt.category.clone());
            }
        }
        if !categories.contains(&self.prompt_category) {
            self.prompt_category = "All".into();
        }
        ui.horizontal_wrapped(|ui| {
            for category in categories {
                let label = if category == "Props and ships" {
                    "Props"
                } else {
                    category.as_str()
                };
                if ui
                    .selectable_label(self.prompt_category == category, label)
                    .clicked()
                {
                    self.prompt_category = category;
                }
            }
        });
        ui.add(
            line_edit(&mut self.search)
                .desired_width(f32::INFINITY)
                .hint_text("Find a prompt or source..."),
        );
        ui.add_space(12.);
        let query = self.search.to_lowercase();
        let records: Vec<_> = self
            .p()
            .prompts
            .iter()
            .filter(|p| {
                (self.prompt_category == "All" || p.category == self.prompt_category)
                    && (query.is_empty()
                        || p.title.to_lowercase().contains(&query)
                        || p.text.to_lowercase().contains(&query)
                        || p.sources.iter().any(|s| s.to_lowercase().contains(&query)))
            })
            .cloned()
            .collect();
        ui.label(format!("{} prompts", records.len()));
        egui::ScrollArea::vertical().id_salt("prompt_catalog").show(ui,|ui| {
            for record in records {
                ui.push_id(&record.id,|ui| {
                    ui.separator();ui.add_space(10.);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&record.title).strong());
                        ui.label(RichText::new(record.kind.label()).size(12.).color(MUTED));
                        if ui.button("Use prompt").clicked() { self.prepare_generation(record.text.clone(),record.kind.clone(),record.generation.clone(),None,None); }
                    });
                    let excerpt: String=record.text.chars().take(220).collect();
                    ui.add(egui::Label::new(RichText::new(excerpt).size(13.).color(MUTED)).wrap());
                    ui.collapsing("Full prompt & sources",|ui| {
                        ui.add(egui::Label::new(&record.text).wrap());
                        ui.add_space(8.);
                        for source in &record.sources { ui.small(source); }
                        if record.needs_references { ui.small("Originally authored with references. This test does not attach them."); }
                    });
                    ui.add_space(10.);
                });
            }
        });
    }

    pub(super) fn storyboard(&mut self, ui: &mut egui::Ui) {
        let focused = self.ui.storyboard_view == StoryboardView::Generations;
        graph_header(ui, self.is_graph_workspace(), |ui| {
            if focused {
                if action_row(
                    ui,
                    Vec2::new(86., 32.),
                    Icon::Back,
                    "Back to storyboard",
                    Some("Board"),
                    false,
                    false,
                )
                .clicked()
                {
                    self.park_regen();
                    self.ui.story.panel = None;
                    self.ui.storyboard_view = StoryboardView::Board;
                }
                if let Some(shot) = self
                    .selected_shot
                    .as_ref()
                    .and_then(|id| self.p().shots.iter().find(|shot| &shot.id == id))
                {
                    ui.add(
                        egui::Label::new(RichText::new(&shot.title).size(21.).strong()).truncate(),
                    )
                    .on_hover_text(&shot.title);
                } else {
                    ui.heading("Shot");
                }
            } else {
                ui.heading("Production");
                ui.add_space(8.);
                let mut graph = self.ui.storyboard_view == StoryboardView::ProductionCanvas;
                if list_graph_switch(ui, &mut graph) {
                    self.ui.storyboard_view = if graph { StoryboardView::ProductionCanvas } else { StoryboardView::Board };
                    self.park_regen();
                    self.ui.story.panel = None;
                }
            }
        });
        if self.ui.storyboard_view == StoryboardView::ProductionCanvas {
            if let Some(id) = self.active_board(true) {
                self.draw_imported_board(ui, &id);
            } else {
                if ui.button("Choose storyboard canvas").clicked() {self.ui.boards.drawer_open=true;}
            }
            return;
        }
        ui.add_space(4.);
        ui.separator();
        if self.ui.storyboard_view == StoryboardView::Board {
            self.storyboard_board(ui);
            return;
        }
        let shots = self.visible_shots();
        if shots.is_empty() {
            self.collection_picker(ui);
            if ui.button("Back to shot list").clicked(){self.ui.storyboard_view=StoryboardView::Board;}
            empty_state(
                ui,
                "Plan this scene",
                "Add a shot, or choose another collection to begin.",
                Icon::Board,
            );
            return;
        }
        if self
            .selected_shot
            .as_ref()
            .is_none_or(|id| !shots.iter().any(|s| &s.id == id))
        {
            self.selected_shot = Some(shots[0].id.clone());
        }
        ui.add_space(4.);
        let selected = shots
            .iter()
            .position(|s| Some(&s.id) == self.selected_shot.as_ref())
            .unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(selected > 0, |ui| {
                    icon_button(ui, Icon::Back, "Previous shot", false)
                })
                .inner
                .clicked()
            {
                self.selected_shot = Some(shots[selected - 1].id.clone());
            }
            ui.menu_button("Browse shots", |ui| {
                ui.set_width(238.);
                if !self.outline_open(ui.ctx().screen_rect().width()) {
                    self.collection_picker(ui);
                    let scene_label = self
                        .selected_scene
                        .as_ref()
                        .map(|key| self.p().scene_title(key))
                        .unwrap_or("All scenes")
                        .to_string();
                    egui::ComboBox::from_id_salt("focused_scene_filter")
                        .width(ui.available_width().min(260.))
                        .selected_text(scene_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.selected_scene, None, "All scenes");
                            for scene in self.visible_scenes() {
                                ui.selectable_value(
                                    &mut self.selected_scene,
                                    Some(scene.id),
                                    scene.title,
                                );
                            }
                        });
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        let shots = self.visible_shots();
                        for scene in self.visible_scenes() {
                            let mut group = shots.iter().filter(|s| s.scene == scene.id).peekable();
                            if group.peek().is_none() {
                                continue;
                            }
                            ui.small(format!("{:02}  {}", self.scene_number(&scene), scene.title));
                            for (index, shot) in group.enumerate() {
                                if shot_row(
                                    ui,
                                    ui.available_width(),
                                    index,
                                    &shot.title,
                                    self.selected_shot.as_ref() == Some(&shot.id),
                                )
                                .clicked()
                                {
                                    self.selected_shot = Some(shot.id.clone());
                                    ui.close_menu();
                                }
                            }
                        }
                    });
            });
            if ui
                .add_enabled_ui(selected + 1 < shots.len(), |ui| {
                    icon_button(ui, Icon::Forward, "Next shot", false)
                })
                .inner
                .clicked()
            {
                self.selected_shot = Some(shots[selected + 1].id.clone());
            }
            ui.label(
                RichText::new(format!("{} / {}", selected + 1, shots.len()))
                    .size(12.)
                    .color(MUTED),
            );
            ui.separator();
            let shot = shots
                .iter()
                .find(|s| Some(&s.id) == self.selected_shot.as_ref())
                .unwrap_or(&shots[0]);
            if action_row(
                ui,
                Vec2::new(146., 32.),
                Icon::Sequence,
                "Open this scene in Sequencer",
                Some("Open sequencer"),
                false,
                false,
            )
            .clicked()
            {
                self.open_scene_preview(&shot.scene);
            }
        });
        let shot = shots
            .iter()
            .find(|s| Some(&s.id) == self.selected_shot.as_ref())
            .unwrap_or(&shots[0])
            .clone();
        ui.label(
            RichText::new(format!(
                "{}  ·  {:.2} s",
                self.p().scene_title(&shot.scene),
                shot.duration
            ))
            .small()
            .color(MUTED),
        );
        let outputs: Vec<_> = self
            .p()
            .shot_outputs(&shot.id)
            .into_iter()
            .cloned()
            .collect();
        let takes: Vec<_> = outputs.iter().collect();
        let mut preview_id = self
            .ui
            .preview_output
            .as_ref()
            .filter(|(id, asset)| id == &shot.id && takes.iter().any(|a| &a.id == asset))
            .map(|(_, asset)| asset.clone())
            .or_else(|| {
                takes
                    .iter()
                    .find(|a| a.kind == Kind::Video && Some(&a.id) == shot.video_asset.as_ref())
                    .or_else(|| {
                        takes
                            .iter()
                            .find(|a| Some(&a.id) == shot.anchor_asset.as_ref())
                    })
                    .or_else(|| takes.last())
                    .map(|a| a.id.clone())
            });
        let before = preview_id.clone();
        let output = outputs.iter().find(|a| Some(&a.id) == preview_id.as_ref());
        // Reserve enough room for a complete take thumbnail, its label and
        // promotion controls before sizing the viewer, not after scrolling.
        let viewer_height = (ui.available_height() - 212.).clamp(104., 520.);
        ui.add_space(4.);
        ui.separator();
        egui::ScrollArea::vertical().id_salt(("shot_output", &shot.id)).show(ui, |ui| {
            if let Some(asset) = output {
                ui.add_space(8.);
                let width = ui.available_width().min(viewer_height * 16. / 9.);
                if asset.kind == Kind::Video {
                    self.video_preview(ui, asset, Vec2::new(width, viewer_height));
                } else {
                    frame_preview(ui, Some(asset), width);
                }
                ui.add_space(12.);
            }
            ui.horizontal(|ui| {
                ui.strong("Takes");
                if !(self.show_inspector == Some(true))
                    && control_button(ui, "Regenerate…").clicked()
                {
                    self.select_generation_media(ShotMedia::Video);
                    self.open_production_details();
                }
            });
            let mut requests = self.p().jobs.iter().rev().filter(|job|
                job.shot.as_ref() == Some(&shot.id) && job.node.is_none()
                    && matches!(job.kind, Kind::Image | Kind::Video)).peekable();
            let latest = requests.peek().map(|job| job.id.as_str());
            let requests: Vec<_> = requests.filter(|job| {
                let materialized = job.status == "completed" && job.downloaded;
                !materialized && (Some(job.id.as_str()) == latest || job.reserves_target())
            }).collect();
            if takes.is_empty() && requests.is_empty() {
                ui.label(RichText::new("No takes yet. Generate one to preview it here.").color(MUTED));
            } else {
                ui.add_space(3.);
                if let Some(media) = self.shot_take_strip(ui, &shot, &takes, &requests, &mut preview_id) {
                    self.select_production_shot_details(&shot, media);
                }
            }
            if let Some(asset) = outputs.iter().find(|a| Some(&a.id) == preview_id.as_ref()) {
                let selected = if asset.kind == Kind::Video {
                    shot.video_asset.as_ref().or(shot.asset.as_ref()) == Some(&asset.id)
                } else {
                    shot.anchor_asset.as_ref().or(shot.asset.as_ref()) == Some(&asset.id)
                };
                ui.horizontal_wrapped(|ui| {
                    if !selected {
                        ui.label(RichText::new("Preview only").small().color(MUTED));
                    }
                    if !selected && ui.button(if asset.kind == Kind::Video { "Use in cut" } else { "Use as anchor" }).clicked() {
                        self.notice = match self.pm().select_shot_output(&shot.id, &asset.id) {
                            Ok(()) if asset.kind == Kind::Video => "Selected video for this shot. Review its source range before export.".into(),
                            Ok(()) => "Selected anchor image for this shot.".into(),
                            Err(error) => error,
                        };
                    }
                    if asset.kind == Kind::Image {
                        ui.menu_button("Image actions", |ui| {
                            if control_button(ui, "Open original").clicked() {
                                self.open_output(&asset.path);
                                ui.close_menu();
                            }
                            if action_row(ui, Vec2::new(198., CONTROL_HEIGHT), Icon::Trash,
                                "Remove image from shot", Some("Remove image from shot"), false, false).clicked() {
                                self.checkpoint();
                                match self.pm().detach_shot_image(&shot.id, &asset.id) {
                                    Ok(()) => {
                                        preview_id = None;
                                        self.save();
                                        self.notice = "Image removed from shot. It remains in Library.".into();
                                    }
                                    Err(error) => self.notice = error,
                                }
                                ui.close_menu();
                            }
                        });
                    }
                });
            }
            self.selected_shot_cues(ui, &shot);
        });
        if preview_id != before {
            self.ui.preview_output = preview_id.map(|asset| (shot.id.clone(), asset));
        }
    }

    fn shot_take_strip(
        &self,
        ui: &mut egui::Ui,
        shot: &Shot,
        assets: &[&Asset],
        requests: &[&Job],
        preview: &mut Option<String>,
    ) -> Option<ShotMedia> {
        let mut clicked = None;
        egui::ScrollArea::horizontal()
            .id_salt(("shot_takes", &shot.id))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for job in requests {
                        request_tile(
                            ui,
                            job,
                            self.busy.contains(&format!("download:{}", job.id)),
                            self.ui.reduce_motion,
                        );
                    }
                    for (index, asset) in assets.iter().enumerate() {
                        let selected = if asset.kind == Kind::Video {
                            shot.video_asset.as_ref().or(shot.asset.as_ref()) == Some(&asset.id)
                        } else {
                            shot.anchor_asset.as_ref().or(shot.asset.as_ref()) == Some(&asset.id)
                        };
                        let previewing = preview.as_ref() == Some(&asset.id);
                        let number = assets[..=index]
                            .iter()
                            .filter(|a| a.kind == asset.kind)
                            .count();
                        let kind = if asset.kind == Kind::Video {
                            "Take"
                        } else {
                            "Anchor"
                        };
                        let label = format!(
                            "{kind} {number}{}",
                            if selected {
                                if asset.kind == Kind::Video {
                                    " · In cut"
                                } else {
                                    " · Selected"
                                }
                            } else {
                                " · Ready"
                            }
                        );
                        let thumbnail_width = 112.;
                        let response = ui
                            .push_id(&asset.id, |ui| {
                                egui::Frame::new()
                                    .fill(if previewing { ACTIVE } else { PANEL })
                                    .corner_radius(5)
                                    .inner_margin(4)
                                    .show(ui, |ui| {
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.set_width(thumbnail_width);
                                                let size = Vec2::new(
                                                    thumbnail_width,
                                                    thumbnail_width * 9. / 16.,
                                                );
                                                if let Some(path) = video_posters::for_asset(
                                                    ui,
                                                    asset,
                                                    Rect::from_min_size(
                                                        ui.next_widget_position(),
                                                        size,
                                                    ),
                                                ) {
                                                    reference_preview(
                                                        ui,
                                                        &path.to_string_lossy(),
                                                        size,
                                                    );
                                                } else {
                                                    let (rect, _) = ui.allocate_exact_size(
                                                        size,
                                                        egui::Sense::hover(),
                                                    );
                                                    ui.painter().rect_filled(rect, 3, FIELD);
                                                    paint_icon(
                                                        ui.painter(),
                                                        rect.center(),
                                                        Icon::Sequence,
                                                        MUTED,
                                                        0.75,
                                                    );
                                                }
                                                ui.label(RichText::new(&label).size(11.));
                                            },
                                        );
                                    })
                                    .response
                                    .interact(egui::Sense::click())
                            })
                            .inner;
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                ui.is_enabled(),
                                previewing,
                                format!("Preview {label}"),
                            )
                        });
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                response.rect,
                                5.,
                                Stroke::new(1.5_f32, BLUE),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response
                            .on_hover_text(format!("Preview {}", asset.name))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            *preview = Some(asset.id.clone());
                            clicked = Some(if asset.kind == Kind::Video {
                                ShotMedia::Video
                            } else {
                                ShotMedia::Image
                            });
                        }
                    }
                });
            });
        clicked
    }

    fn scene_number(&self, scene: &Scene) -> usize {
        self.p()
            .scenes
            .iter()
            .filter(|item| item.collection == scene.collection)
            .position(|item| item.id == scene.id)
            .unwrap_or(0)
            + 1
    }

    pub(super) fn approved_shot_video<'a>(shot: &Shot, assets: &'a [Asset]) -> Option<&'a Asset> {
        shot.video_asset
            .as_ref()
            .or(shot.asset.as_ref())
            .and_then(|id| assets.iter().find(|a| &a.id == id && a.kind == Kind::Video))
    }

    fn storyboard_card(
        &mut self,
        ui: &mut egui::Ui,
        shot: &Shot,
        assets: &[Asset],
        index: usize,
        width: f32,
    ) {
        let video = Self::approved_shot_video(shot, assets);
        let still = shot
            .anchor_asset
            .as_ref()
            .or(shot.asset.as_ref())
            .and_then(|id| assets.iter().find(|a| &a.id == id && a.kind == Kind::Image));
        let was_playing = self.ui.card_video.as_ref().is_some_and(|playing|
            matches!(&playing.surface, CardSurface::Storyboard(id) if id == &shot.id));
        let active = self.card_media(
            ui,
            CardSurface::Storyboard(shot.id.clone()),
            video.or(still),
            still,
            width,
        );
        if !was_playing && self.ui.card_video.as_ref().is_some_and(|playing|
            matches!(&playing.surface, CardSurface::Storyboard(id) if id == &shot.id))
        {
            self.select_production_shot_details(shot, ShotMedia::Video);
        }
        let clicked = ui
            .horizontal(|ui| {
                let label_width = (width - if active { 75. } else { 41. }).max(20.);
                let open_title = shot_row(ui, label_width, index, &shot.title, false);
                let close =
                    active && icon_button(ui, Icon::Close, "Close inline preview", false).clicked();
                if close {
                    self.close_card_video();
                    ui.ctx().request_repaint();
                }
                let next = icon_button(ui, Icon::Forward, "Open shot", false);
                open_title.clicked() || next.clicked()
            })
            .inner;
        let clip = if video.is_some() {
            "Video take"
        } else if still.is_some() {
            "Anchor image"
        } else {
            "No media"
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}  ·  {:.2} s", clip, shot.duration)).size(11.).color(MUTED));
        });
        if clicked {
            self.close_card_video();
            self.select_production_shot_details(
                shot,
                if video.is_some() || still.is_none() { ShotMedia::Video } else { ShotMedia::Image },
            );
            self.ui.storyboard_view = StoryboardView::Generations;
        }
    }

    fn select_production_shot_details(&mut self, shot: &Shot, media: ShotMedia) {
        if self.selected_shot.as_ref() != Some(&shot.id) || self.ui.shot_media != media {
            self.park_regen();
        }
        self.selected_shot = Some(shot.id.clone());
        self.ui.scene_audio = None;
        self.ui.shot_media = media;
        self.open_production_details();
    }

    fn storyboard_board(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        if !self.outline_open(ui.ctx().screen_rect().width()) {
            self.collection_picker(ui);
        }
        ui.horizontal_wrapped(|ui| {
            let label = self
                .selected_scene
                .as_ref()
                .map(|id| self.p().scene_title(id))
                .unwrap_or("All scenes")
                .to_string();
            egui::ComboBox::from_id_salt("scene_filter")
                .width(ui.available_width().min(240.))
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected_scene, None, "All scenes");
                    for scene in self.visible_scenes() {
                        ui.selectable_value(&mut self.selected_scene, Some(scene.id), scene.title);
                    }
                });
            if ui.button("Add scene").clicked() {
                self.add_scene();
            }
            ui.menu_button("More", |ui| {
                if ui.button("Standalone generator").clicked() {
                    self.page = Page::Generate;
                    self.open_production_details();
                    ui.close_menu();
                }
                if ui.button("Prompt library").clicked() {
                    self.prompt_category = "Locations".into();
                    self.search.clear();
                    self.page = Page::Prompts;
                    ui.close_menu();
                }
                if ui.button("Import project").clicked() {
                    self.import_project();
                    ui.close_menu();
                }
                if ui.button("Import script").clicked() {
                    self.import_script();
                    ui.close_menu();
                }
            });
        });
        let shots = self.visible_shots();
        let scenes = self.visible_scenes();
        let assets = self.p().assets.clone();
        if self
            .ui
            .card_video
            .as_ref()
            .is_some_and(|playing| match &playing.surface {
                CardSurface::Storyboard(id) => !shots.iter().any(|shot| {
                    &shot.id == id
                        && Self::approved_shot_video(shot, &assets)
                            .is_some_and(|a| a.id == playing.asset)
                }),
                CardSurface::Library | CardSurface::Graph { .. } => false,
            })
        {
            self.close_card_video();
        }
        ui.add_space(8.);
        ui.label(
            RichText::new(format!(
                "{} / {} / {:.1} seconds",
                board_count(scenes.iter().filter(|scene| self.selected_scene.as_ref().is_none_or(|id| id == &scene.id)).count(), "scene"),
                board_count(shots.len(), "shot"),
                shots.iter().fold(0., |total, shot| total + shot.duration)
            ))
            .size(13.)
            .color(MUTED),
        );
        if scenes.is_empty() {
            empty_state(ui,"No scenes in this collection","Add a scene to start its shot list.",Icon::Board);
            return;
        }
        if self.selected_shot.as_ref().is_none_or(|id| !shots.iter().any(|s| &s.id==id)) {
            self.selected_shot=shots.first().map(|s|s.id.clone());
        }
        egui::ScrollArea::vertical()
            .id_salt("storyboard_cards")
            .show(ui, |ui| {
                let columns = ((ui.available_width() + 12.) / 250.).floor().clamp(1., 3.) as usize;
                let width = ((ui.available_width() - 12. * (columns - 1) as f32) / columns as f32
                    - 24.)
                    .max(140.);
                for scene in scenes {
                    let group: Vec<_> = shots.iter().filter(|s| s.scene == scene.id).collect();
                    if self.selected_scene.as_ref().is_some_and(|id|id!=&scene.id){continue;}
                    ui.add_space(12.);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{:02}  {}",
                                self.scene_number(&scene),
                                scene.title
                            ))
                            .size(15.)
                            .strong(),
                        );
                        if control_button(ui, "Drafts")
                            .on_hover_text(
                                "Compare alternate scene and shot writing without changing the cut",
                            )
                            .clicked()
                        {
                            self.close_regen();
                            self.ui.drawer_opened = Some(ui.input(|i| i.time));
                            self.ui.story.panel = Some(crate::storyworld::Panel::Scene(
                                self.p().id.clone(),
                                scene.id.clone(),
                                None,
                            ));
                            self.show_inspector = Some(true);
                        }
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {:.1} s",
                                board_count(group.len(), "shot"),
                                group.iter().fold(0., |total, shot| total + shot.duration)
                            ))
                            .size(12.)
                            .color(MUTED),
                        );
                    });
                    self.scene_add_menu(ui, &scene);
                    ui.add_space(5.);
                    egui::Grid::new(("scene_shot_grid", &scene.id))
                        .num_columns(columns)
                        .spacing(Vec2::new(12., 12.))
                        .show(ui, |ui| {
                            for (index, shot) in group.iter().enumerate() {
                                let selected = self.selected_shot.as_ref() == Some(&shot.id);
                                ui.push_id(&shot.id, |ui| {
                                    media_card()
                                        .stroke(Stroke::new(
                                            if selected { 1.5_f32 } else { 1.0_f32 },
                                            if selected { BLUE } else { BORDER },
                                        ))
                                        .show(ui, |ui| {
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_width(width);
                                                    self.storyboard_card(
                                                        ui, shot, &assets, index, width,
                                                    );
                                                },
                                            );
                                        });
                                });
                                if (index + 1) % columns == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    self.scene_media(ui, &scene);
                }
            });
    }
}

fn board_count(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

pub(super) fn graph_header(ui: &mut egui::Ui, full_bleed: bool, contents: impl FnOnce(&mut egui::Ui)) {
    let inset = if full_bleed { egui::Margin::symmetric(20, 8) } else { egui::Margin::ZERO };
    egui::Frame::new().inner_margin(inset).show(ui, |ui| ui.horizontal_wrapped(contents));
}

#[cfg(test)]
mod production_tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, egui::Context, App) {
        let directory = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let app = App::with_context(&ctx, directory.path().into(), store, Workspace::default());
        (directory, ctx, app)
    }

    #[test]
    fn compact_drawers_leave_the_viewer_layout_intact() {
        for width in [520., 746., 900., 1440.] {
            let ctx = egui::Context::default();
            let input = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 650.))),
                ..Default::default()
            };
            for _ in 0..2 {
                let _ = ctx.run(input(), |ctx| {
                    egui::TopBottomPanel::top("drawer_test_header").exact_height(44.)
                        .show(ctx, |ui| { ui.label("Production"); });
                    let before = ctx.available_rect();
                    workspace_drawer(ctx, "drawer_test_agent", |ui| {
                        assert!(control_chip(ui, "@Margaret", false).rect.height() >= CONTROL_HEIGHT);
                        assert!(control_button(ui, "History").rect.height() >= CONTROL_HEIGHT);
                    });
                    let after = ctx.available_rect();
                    if width < 900. {
                        assert_eq!(before, after, "compact drawer must not resize the viewer");
                    } else {
                        assert!(after.width() < before.width(), "desktop drawer should dock");
                    }
                });
            }
        }
    }

    #[test]
    fn production_agent_only_targets_a_visible_shot_or_exact_graph_link() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Storyboard;
        app.add_shot();
        let shot = app.selected_shot.clone().unwrap();
        assert_eq!(app.agent_shot_target(), Some(shot.as_str()));
        app.selected_scene = Some("different scene".into());
        assert_eq!(app.agent_shot_target(), None);
        app.selected_scene = None;
        let board_id = id();
        let board = serde_json::from_value(serde_json::json!({
            "id":board_id,"title":"Episode board","groups":[],
            "cards":[
                {"id":"linked","name":"Ship at anchor","kind":"video","xy":[0,0],"local_shot":shot},
                {"id":"unlinked","name":"Unlinked image","kind":"image","xy":[0,300]}
            ]
        })).unwrap();
        app.pm().board_library.install(board).unwrap();
        app.pm().board_library.select(Some("Pilot"), Some(board_id));
        app.control_command("ui.navigate", serde_json::json!({
            "page":"production_canvas","episode":"Pilot","shot_id":shot
        })).unwrap();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.storyboard(ui));
        });
        assert_eq!(app.agent_shot_target(), Some(shot.as_str()));
        app.control_command("ui.navigate", serde_json::json!({
            "page":"production_canvas","episode":"Pilot","node_id":"unlinked"
        })).unwrap();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.storyboard(ui));
        });
        assert_eq!(app.agent_shot_target(), None);
    }

    #[test]
    fn production_graph_and_shot_generation_options_share_the_window() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Storyboard;
        app.ui.storyboard_view = StoryboardView::ProductionCanvas;
        app.add_shot();
        let shot = app.selected_shot.clone().unwrap();
        let board_id = id();
        let board = serde_json::from_value(serde_json::json!({
            "id":board_id,"title":"Episode board","groups":[],
            "cards":[{"id":"card","name":"Ship at anchor","kind":"video","xy":[0,0],"local_shot":shot}]
        })).unwrap();
        app.pm().board_library.install(board).unwrap();
        app.pm().board_library.select(Some("Pilot"), Some(board_id));
        app.control_command("ui.navigate", serde_json::json!({"page":"production_canvas","episode":"Pilot","shot_id":shot})).unwrap();
        app.show_inspector = Some(true);
        let draw = |app: &mut App| ctx.run(egui::RawInput {
            screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::new(740.,850.))),
            ..Default::default()
        },|ctx| {
            app.inspector(ctx);
            egui::CentralPanel::default().show(ctx,|ui| app.storyboard(ui));
        });
        draw(&mut app);
        let frame = draw(&mut app);
        let position = |label:&str| frame.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text()==label => Some(t.pos),
            _=>None
        }).unwrap_or_else(||panic!("Missing {label}"));
        assert!(position("List").x < position("Graph").x);
        assert!(position("Ship at anchor").y > position("Graph").y);
        assert!(position("Graph").x < position("Inspector").x);
        assert!(app.agent_shot_target().is_some());
        assert!(app.show_inspector == Some(true));
        assert!(app.p().jobs.is_empty());
    }

    #[test]
    fn thumbnails_center_the_complete_image_in_wide_cards() {
        let (dir, ctx, _app) = fixture();
        let frame = Rect::from_min_size(Pos2::new(20., 24.), Vec2::new(220., 100.));
        for (w, h) in [(60, 180), (320, 90), (90, 90)] {
            let path = dir.path().join(format!("{w}x{h}.png"));
            image::RgbImage::new(w, h).save(&path).unwrap();
            let mut painted = None;
            for _ in 0..100 {
                let out = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_reference(ui, path.to_str().unwrap(), frame);
                    });
                });
                painted = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::epaint::Shape::Rect(r) if r.brush.is_some() => Some(r.rect),
                    _ => None,
                });
                if painted.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let actual = painted.expect("loaded image painted");
            assert!(
                frame.contains_rect(actual),
                "{w}x{h} painted at {actual:?} inside {frame:?}"
            );
            assert!((frame.center() - actual.center()).length() < 0.01);
            assert!(
                (actual.aspect_ratio() - w as f32 / h as f32).abs() < 0.001,
                "{w}x{h} painted at {actual:?}"
            );
        }
    }

    #[test]
    fn list_and_graph_cards_open_the_same_right_panel_without_changing_the_document() {
        for graph in [false, true] {
            let (_dir, ctx, mut app) = fixture();
            app.page = Page::Canvas;
            app.ui.story.graph = graph;
            let id = app.pm().add_concept(ConceptKind::Character);
            app.pm()
                .nodes
                .iter_mut()
                .find(|n| n.id == id)
                .unwrap()
                .title = "Harbour pilot".into();
            let saved = serde_json::to_value(app.p()).unwrap();
            let draw = |app: &mut App, events| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(581., 750.))),
                        ..Default::default()
                    },
                    |ctx| {
                        if app.has_inspector() {
                            app.inspector(ctx);
                        }
                        egui::CentralPanel::default().show(ctx, |ui| app.design_library(ui));
                    },
                )
            };
            let frame = draw(&mut app, vec![]);
            let point = frame
                .shapes
                .iter()
                .rev()
                .find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "Harbour pilot" => {
                        Some(t.pos + Vec2::splat(3.))
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_eq!(app.selected.as_deref(), Some(id.as_str()));
            assert_eq!(app.ui.story.graph, graph);
            assert_eq!(app.show_inspector, Some(true));
            draw(&mut app, vec![]);
            let frame = draw(&mut app, vec![]);
            let pos = |label| {
                frame
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::epaint::Shape::Text(t) if t.galley.text() == label => Some(t.pos),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"))
            };
            assert!(pos("Inspector").x > pos("Concepts").x + 100.);
            assert!(pos("Name").x > pos("Graph").x);
            app.toggle_inspector(581.);
            assert!(!app.inspector_visible(581.));
            assert_eq!(app.ui.story.graph, graph);
            assert_eq!(saved, serde_json::to_value(app.p()).unwrap());
        }
    }

    #[test]
    fn text_fields_and_areas_have_matching_insets_in_narrow_and_wide_panels() {
        for width in [236., 680.] {
            let ctx = egui::Context::default();
            install_style(&ctx);
            for multiline in [false, true] {
                let mut text = String::from("Klaus");
                let fill = Color32::from_rgb(25, 48, 67);
                let mut content = Rect::NOTHING;
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 300.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let editor = if multiline {
                                text_area(&mut text)
                            } else {
                                line_edit(&mut text)
                            };
                            let output = editor
                                .background_color(fill)
                                .desired_width(f32::INFINITY)
                                .show(ui);
                            content = output.response.rect;
                            assert!((content.min - output.galley_pos).length() < 1.);
                        });
                    },
                );
                let border = frame
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::epaint::Shape::Rect(r) if r.fill == fill => Some(r.rect),
                        _ => None,
                    })
                    .unwrap();
                let expected = border - INPUT_INSET;
                assert!((content.min - expected.min).length() < 1.);
                assert!((content.max - expected.max).length() < 1.);
                assert!(border.right() <= width);
            }
        }
    }

    #[test]
    fn settings_inputs_keep_the_design_inset_and_height_at_both_window_sizes() {
        for width in [620., 1022.] {
            let ctx = egui::Context::default();
            install_style(&ctx);
            let mut value = "https://api.example.org/v1/responses".to_string();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 480.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        settings_section(ui, "Connection", "", |ui| {
                            let label = input_label(ui, "Endpoint");
                            let field = form_input(&mut value).show(ui);
                            let rect = field.response.rect + INPUT_INSET;
                            assert!(rect.height() >= 42.);
                            assert!((field.galley_pos.x - rect.left() - 12.).abs() < 1.);
                            assert!(field.galley_pos.y - rect.top() >= 9.);
                            assert!(rect.width() >= 500. && rect.width() <= 590.1);
                            assert!((label.rect.left() - rect.left()).abs() < 1.);
                            assert!(ctx.screen_rect().contains_rect(rect));
                        });
                    });
                },
            );
        }
    }

    #[test]
    fn opening_and_closing_the_inspector_keeps_the_agent_open() {
        let (_dir, _ctx, mut app) = fixture();
        app.toggle_production_dock(ShotDockTab::Chat);
        assert!(app.ui.agent_open);
        app.open_production_details();
        assert!(app.show_inspector == Some(true) && app.ui.agent_open);
        app.toggle_production_dock(ShotDockTab::Regenerate);
        assert!(app.show_inspector == Some(false) && app.ui.agent_open);
        app.open_production_details();
        assert!(app.show_inspector == Some(true));
    }

    #[test]
    fn opening_a_concept_activates_the_shared_inspector_without_closing_agent() {
        let (_dir, _ctx, mut app) = fixture();
        let id = app.pm().add_concept(ConceptKind::Character);
        app.open_production_details();
        app.set_production_dock(ShotDockTab::Chat, true);
        assert!(app.ui.active_dock == ShotDockTab::Chat);

        app.open_concept_editor(&id);

        assert_eq!(app.selected.as_deref(), Some(id.as_str()));
        assert!(app.ui.active_dock == ShotDockTab::Regenerate);
        assert!(app.show_inspector == Some(true) && app.ui.agent_open);
    }

    #[test]
    fn empty_scene_counts_start_at_positive_zero() {
        let (_dir, ctx, mut app) = fixture();
        app.add_scene();
        let frame = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.storyboard_board(ui));
        });
        assert!(frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
            if t.galley.text() == "1 scene / 0 shots / 0.0 seconds")));
    }

    #[test]
    fn compact_dock_keeps_actions_in_view_and_preserves_the_shot_draft() {
        let (_dir, ctx, mut app) = fixture();
        install_style(&ctx);
        app.add_shot();
        app.set_production_dock(ShotDockTab::Chat, true);
        app.stage_shot_generation(0, Kind::Video);
        app.prompt = "An unfinished draft".into();
        let draw = |app: &mut App, width, height| {
            let mut labels = Vec::new();
            for _ in 0..2 {
                let frame = ctx.run(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                    ..Default::default()
                }, |ctx| {
                    app.header(ctx);
                    app.inspector(ctx);
                });
                labels = frame.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if s.clip_rect.contains_rect(t.visual_bounding_rect()) =>
                        Some(t.galley.text().to_owned()),
                    _ => None,
                }).collect();
            }
            labels
        };
        for (width, height) in [(1024., 640.), (800., 540.), (1280., 800.)] {
            let labels = draw(&mut app, width, height);
            assert!(labels.iter().any(|s| s == "Generate new take"), "{labels:?}");
            app.ui.active_dock = ShotDockTab::Chat;
            let labels = draw(&mut app, width, height);
            assert!(labels.iter().any(|s| s == "Send"), "{labels:?}");
            app.open_production_details();
            assert_eq!(app.prompt, "An unfinished draft");
        }
        let wide = draw(&mut app, 1440., 900.);
        assert!(wide.iter().any(|s| s == "Send") && wide.iter().any(|s| s == "Generate new take"));
    }

    #[test]
    fn both_workspace_panels_render_on_other_tabs() {
        for width in [880., 1440.] {
            let (_dir, ctx, mut app) = fixture();
            app.ui.agent_open = true;
            app.page = Page::Storyboard;
            app.add_shot();
            app.stage_shot_generation(0, Kind::Image);
            assert!(app.ui.regen.is_some());
            for page in [Page::Library, Page::Canvas, Page::Sequencer] {
                app.navigate_workspace(page);
                let draw = || egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 750.))),
                    ..Default::default()
                };
                let _ = ctx.run(draw(), |ctx| app.inspector(ctx));
                let frame = ctx.run(draw(), |ctx| app.inspector(ctx));
                let contains = |label| frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::epaint::Shape::Text(t) if t.galley.text() == label));
                assert!(contains("Agent") && contains("Inspector"));
                assert!(app.ui.agent_open && app.show_inspector == Some(true));
            }
        }
    }

    #[test]
    fn long_scene_titles_do_not_expand_the_outline_past_its_paint_bounds() {
        let (_dir, ctx, mut app) = fixture();
        install_style(&ctx);
        app.page = Page::Storyboard;
        app.ui.storyboard_view = StoryboardView::Generations;
        app.show_outline = Some(true);
        app.pm().scenes.push(Scene {
            id: "long-title".into(),
            title: "The ships approach as daylight breaks over the Baltic ".repeat(8),
            collection: "Contest cut".into(),
            ..Default::default()
        });
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1180., 650.))),
                ..Default::default()
            }, |ctx| {
                app.header(ctx);
                assert!(ctx.available_rect().left() <= 402.,
                    "title pushed the central workspace to {}", ctx.available_rect().left());
            });
        }
    }

    #[test]
    fn inspector_toggle_closes_the_visible_pinned_drawer() {
        let (_dir, _ctx, mut app) = fixture();
        let project = app.p().id.clone();
        app.ui.story.panel = Some(crate::storyworld::Panel::Brief(project, "shot".into()));
        assert!(app.inspector_visible(740.));
        app.toggle_inspector(740.);
        assert!(app.ui.story.panel.is_none());
        assert!(!app.inspector_visible(740.));
        app.toggle_inspector(740.);
        assert!(app.inspector_visible(740.));
    }

    #[test]
    fn scene_audio_opens_in_the_shared_inspector_without_a_selected_shot() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Storyboard;
        app.selected_shot = None;
        app.pm().scenes.push(Scene { id: "tavern".into(), title: "Tavern".into(), ..Default::default() });
        app.open_scene_audio_generation("tavern");
        assert_eq!(app.generation_audio_scene(None).unwrap().id, "tavern");
        let frame = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(950., 660.))),
            ..Default::default()
        }, |ctx| app.production_dock(ctx));
        let contains = |label: &str| frame.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::epaint::Shape::Text(text) if text.galley.text() == label));
        for label in ["Image", "Video", "Audio", "Tavern", "New scene audio concept"] {
            assert!(contains(label), "missing {label}");
        }
        assert!(!contains("ElevenLabs API key"));
        assert!(app.p().jobs.is_empty());
    }

    #[test]
    fn agent_settings_link_keeps_workspace_and_selects_agent_tab() {
        let (_dir, _ctx, mut app) = fixture();
        app.page = Page::Storyboard;
        app.open_agent_settings();
        assert!(app.ui.settings_open && app.ui.settings_tab == SettingsTab::Agent);
        assert!(app.page == Page::Storyboard);
        app.navigate_workspace(Page::Sequencer);
        assert!(!app.ui.settings_open && app.ui.settings_tab == SettingsTab::General);
        assert!(app.page == Page::Sequencer);
    }

    #[test]
    fn settings_switch_tabs_under_one_heading_and_escape_returns_to_workspace() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Storyboard;
        app.ui.settings_open = true;
        install_style(&ctx);
        let mut draw = |events| {
            ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 720.))),
                events,
                ..Default::default()
            }, |ctx| app.settings_drawer(ctx))
        };
        let frame = draw(Vec::new());
        let label = |frame: &egui::FullOutput, label: &str| {
            frame.shapes.iter().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label =>
                    Some(t.pos + t.galley.size() / 2.),
                _ => None,
            })
        };
        let position = label(&frame, "Agent").expect("Agent tab");
        assert!(label(&frame, "General").is_some());
        assert!(label(&frame, "Project").is_some());
        for pressed in [true, false] {
            draw(vec![egui::Event::PointerMoved(position), egui::Event::PointerButton {
                pos: position, button: egui::PointerButton::Primary, pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let frame = draw(Vec::new());
        assert!(label(&frame, "Settings").is_some());
        assert!(label(&frame, "Controller").is_some());
        assert!(label(&frame, "Project").is_none());
        draw(vec![egui::Event::Key {
            key: egui::Key::Escape, physical_key: None, pressed: true,
            repeat: false, modifiers: egui::Modifiers::NONE,
        }]);
        assert!(!app.ui.settings_open);
        assert!(app.page == Page::Storyboard);
    }

    #[test]
    fn saved_ui_zoom_multiplies_the_native_dpi_scale() {
        let (dir, _ctx, app) = fixture();
        assert_eq!(app.store.ui_scale_percent().unwrap(), 100);
        app.store.set_ui_scale_percent(85).unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        let mut input = egui::RawInput::default();
        input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(2.);
        let frame = ctx.run(input, |_| {});
        assert_eq!(app.store.ui_scale_percent().unwrap(), 85);
        assert!((frame.pixels_per_point - 1.7).abs() < 0.001);
    }

    #[test]
    fn reduced_motion_survives_restart_without_changing_project_json() {
        let (dir, _ctx, app) = fixture();
        let json = serde_json::to_value(&app.w).unwrap();
        assert!(!app.store.reduced_motion().unwrap());
        app.store.set_reduced_motion(true).unwrap();
        let other = crate::store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        assert!(other.reduced_motion().unwrap());
        assert_eq!(serde_json::to_value(&app.w).unwrap(), json);
    }

    fn outline_text(ctx: &egui::Context, app: &mut App) -> Vec<String> {
        fn collect(shape: &egui::epaint::Shape, text: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(shape) => text.push(shape.galley.text().into()),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, text);
                    }
                }
                _ => {}
            }
        }
        app.show_outline = Some(true);
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440., 900.))),
            ..Default::default()
        };
        let _ = ctx.run(input(), |ctx| app.header(ctx));
        let output = ctx.run(input(), |ctx| app.header(ctx));
        let mut text = vec![];
        for shape in output.shapes {
            collect(&shape.shape, &mut text);
        }
        text
    }

    #[test]
    fn deleting_a_shot_only_removes_its_scene_entry_and_local_bindings() {
        let (_dir, _ctx, mut app) = fixture();
        let first = app.add_scene();
        app.add_shot_in_scene(&first);
        let retained = app.selected_shot.clone().unwrap();
        let second = app.add_scene();
        app.add_shot_in_scene(&second);
        let removed = app.selected_shot.clone().unwrap();
        let node = app.pm().add_shot_node(&removed).unwrap();
        let board = serde_json::from_value(serde_json::json!({
            "id":id(), "title":"Production", "groups":[], "cards":[{
                "id":"video", "name":"Take", "kind":"video", "xy":[0,0],
                "local_shot":removed, "selected_asset":"studio-take"
            }]
        })).unwrap();
        app.pm().board_library.install(board).unwrap();
        app.ui.storyboard_view = StoryboardView::Generations;
        assert!(!app.delete_scene_shot(&first, &removed));
        assert!(app.delete_scene_shot(&second, &removed));
        let persisted = app.store.load().unwrap();
        let project = &persisted.projects[persisted.active];
        project.validate().unwrap();
        assert_eq!(project.shots.len(), 1);
        assert_eq!(project.shots[0].id, retained);
        assert!(project.scenes.iter().any(|s| s.id == second));
        assert!(!project.nodes.iter().any(|n| n.id == node));
        let card = &project.board_library.boards[0].cards[0];
        assert!(card.local_shot.is_none());
        assert_eq!(card.selected_asset.as_deref(), Some("studio-take"));
        assert!(app.ui.storyboard_view == StoryboardView::Board);
        assert_eq!(app.selected_scene.as_ref(), Some(&second));
    }

    #[test]
    fn add_menu_places_only_a_picture_shot_in_its_own_scene() {
        let (_dir, ctx, mut app) = fixture();
        let other = app.add_scene();
        let intended = app.add_scene();
        app.selected_scene = Some(other);
        let target = app.p().scenes.iter().find(|s| s.id == intended).unwrap().clone();
        let center = std::cell::Cell::new(Pos2::ZERO);
        let mut frame = |events| ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                center.set(app.scene_add_menu(ui, &target).rect.center());
            });
        });
        let click = |frame: &mut dyn FnMut(Vec<egui::Event>) -> egui::FullOutput, pos| {
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        };
        frame(vec![]);
        click(&mut frame, center.get());
        let open = frame(vec![]);
        let option = open.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == "Shot" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        }).expect("The open menu has a picture-shot action");
        click(&mut frame, option);
        assert_eq!(app.p().shots.len(), 1);
        assert_eq!(app.p().shots[0].scene, intended);
        assert!(app.p().edit_audio.is_empty());
    }

    #[test]
    fn intentional_black_gap_is_not_a_production_outline_shot() {
        let (_dir, ctx, mut app) = fixture();
        app.add_scene();
        let scene = app.visible_scenes()[0].id.clone();
        app.pm().shots.extend([
            Shot {
                id: "editorial-gap".into(),
                scene: scene.clone(),
                title: "Black gap".into(),
                duration: 1.,
                black_gap: true,
                ..Default::default()
            },
            Shot {
                id: "night".into(),
                scene,
                title: "Night exterior".into(),
                duration: 2.,
                ..Default::default()
            },
        ]);
        app.page = Page::Storyboard;
        app.show_outline = Some(true);
        let labels = outline_text(&ctx, &mut app);
        assert!(!labels.iter().any(|label| label == "Black gap"));
        assert!(labels.iter().any(|label| label == "Night exterior"));
    }

    #[test]
    fn library_card_import_button_keeps_horizontal_padding() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Library;
        install_style(&ctx);
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(610., 520.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.library(ui, false));
        });
        let text = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == "Import media" => Some(t),
            _ => None,
        }).expect("the Library header has Import media");
        let border = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Rect(r) if r.fill == CARD && r.rect.contains(text.pos) => Some(r.rect),
            _ => None,
        }).expect("the button border surrounds its text");
        assert!(border.right() - text.pos.x - text.galley.size().x >= 13.);
    }

    #[test]
    fn library_card_click_plays_inline_without_changing_page_or_shot() {
        let (_dir, ctx, mut app) = fixture();
        app.page = Page::Library;
        let asset = Asset {
            id: "library-clip".into(),
            name: "Library clip".into(),
            kind: Kind::Video,
            path: "fixture-offline.mp4".into(),
            ..Default::default()
        };
        app.pm().assets.push(asset.clone());
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(720., 560.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.library_card(ui, &asset, 320.));
                },
            );
        };
        let point = Pos2::new(90., 70.);
        draw(&mut app, vec![]);
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.page == Page::Library);
        assert!(app.selected_shot.is_none());
        assert!(app
            .ui
            .card_video
            .as_ref()
            .is_some_and(|playing| playing.project == app.p().id
                && playing.asset == asset.id
                && playing.surface == CardSurface::Library));
        app.close_card_video();
        assert!(app.ui.card_video.is_none());
    }

    #[test]
    fn storyboard_prefers_approved_video_above_anchor_and_click_keeps_board_open() {
        let (_dir, ctx, mut app) = fixture();
        let approved = Asset {
            id: "approved".into(),
            name: "Approved take".into(),
            kind: Kind::Video,
            path: "not-loaded-in-this-test.mp4".into(),
            ..Default::default()
        };
        let anchor = Asset {
            id: "anchor".into(),
            name: "Anchor".into(),
            kind: Kind::Image,
            ..Default::default()
        };
        let new_take = Asset {
            id: "new".into(),
            name: "New take".into(),
            kind: Kind::Video,
            ..Default::default()
        };
        let assets = [anchor, new_take, approved];
        let mut shot = Shot {
            id: "shot".into(),
            title: "At the quay".into(),
            video_asset: Some("approved".into()),
            anchor_asset: Some("anchor".into()),
            output_assets: vec!["approved".into(), "new".into()],
            ..Default::default()
        };
        assert_eq!(
            App::approved_shot_video(&shot, &assets).unwrap().id,
            "approved"
        );
        shot.video_asset = None;
        assert!(
            App::approved_shot_video(&shot, &assets).is_none(),
            "an unapproved take must not replace the anchor"
        );
        shot.video_asset = Some("approved".into());
        let mut run = |event: Option<bool>| {
            let point = Pos2::new(120., 75.);
            let events = event.map_or_else(Vec::new, |pressed| {
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            });
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.storyboard_card(ui, &shot, &assets, 0, 320.));
                },
            );
        };
        run(None);
        run(Some(true));
        run(Some(false));
        assert!(app.ui.storyboard_view == StoryboardView::Board);
        assert!(app.show_inspector == Some(true));
        assert_eq!(app.selected_shot.as_deref(), Some("shot"));
        assert!(matches!(&app.ui.card_video, Some(card)
            if card.asset == "approved" && card.surface == CardSurface::Storyboard("shot".into())));
        app.ui.storyboard_view = StoryboardView::Generations;
        app.close_hidden_card_video(1000.);
        assert!(app.ui.card_video.is_none());
    }

    #[test]
    fn library_activity_distinguishes_blocked_queued_running_and_history() {
        use LibraryJobState::*;
        let mut job = Job { status: "awaiting_agent".into(), ..Default::default() };
        assert_eq!(library_job_state(&job, false, false).0, Queued);
        job.download_error = "Studio connection unavailable".into();
        assert_eq!(library_job_state(&job, false, false), (Attention, "Studio request blocked"));
        assert_eq!(library_job_state(&job, false, true).0, Running);
        assert_eq!(library_job_state(&job, true, false).0, Running);
        job.status = "completed".into();
        assert_eq!(library_job_state(&job, false, false), (Attention, "Download failed"));
        job.download_error.clear();
        assert_eq!(library_job_state(&job, false, false).0, Queued);
        job.downloaded = true;
        assert_eq!(library_job_state(&job, false, false).0, History);
        job.downloaded = false;
        job.status = "processing".into();
        assert_eq!(library_job_state(&job, false, false).0, Running);
        job.status = "submission_unknown".into();
        assert_eq!(library_job_state(&job, false, false).0, Attention);
    }

    #[test]
    fn library_activity_collapses_history_and_exposes_counts_at_both_widths() {
        for width in [520., 1000.] {
            let (_dir, ctx, mut app) = fixture();
            app.pm().jobs = vec![
                Job { id: "run".into(), status: "running".into(), ..Default::default() },
                Job { id: "queue".into(), status: "queued".into(), ..Default::default() },
                Job { id: "blocked".into(), status: "awaiting_agent".into(), download_error: "Studio connection unavailable".into(), ..Default::default() },
                Job { id: "done".into(), status: "completed".into(), downloaded: true, ..Default::default() },
            ];
            let mut draw = |expanded| {
                ctx.run(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 650.))),
                    ..Default::default()
                }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let id = ui.make_persistent_id(("library_activity", &app.p().id));
                        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
                        state.set_open(expanded);
                        state.store(ctx);
                        app.library_generation_activity(ui);
                    });
                })
            };
            let contains = |frame: &egui::FullOutput, text: &str| frame.shapes.iter().any(|shape|
                matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == text));
            let frame = draw(false);
            assert!(contains(&frame, "Generation activity"));
            assert!(contains(&frame, "2 pending"));
            assert!(contains(&frame, "1 needs attention"));
            assert!(!contains(&frame, "Completed history"));
            for _ in 0..14 {
                let _ = draw(true);
            }
            let frame = draw(true);
            assert!(contains(&frame, "Studio request blocked"));
            assert!(contains(&frame, "Completed history"));
            assert!(!contains(&frame, "Request and receipt"));
        }
    }

    #[test]
    fn footer_margin_keeps_both_labels_vertically_centered() {
        let (_dir, ctx, mut app) = fixture();
        let frame = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 620.))),
            ..Default::default()
        }, |ctx| app.header(ctx));
        let footer = frame.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(r) if r.fill == PANEL && r.rect.width() > 890.
                && r.rect.top() > 550. => Some(r.rect),
            _ => None,
        }).expect("footer is painted");
        for label in ["STORYCRAFT", "0 assets  /  0 jobs"] {
            let center = frame.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == label =>
                    Some(t.pos.y + t.galley.size().y * 0.5),
                _ => None,
            }).expect("footer label visible");
            assert!((center - footer.center().y).abs() <= 1.5,
                "label {label} y={center}, footer={footer:?}");
        }
    }

    #[test]
    fn expanded_library_job_explains_the_error_once_and_keeps_recovery_first() {
        let (_dir, ctx, mut app) = fixture();
        app.pm().jobs.push(Job {
            id: "failed-take".into(), kind: Kind::Video, status: "completed".into(),
            download_error: "Studio permission is missing for this step. Check the connected account.".into(),
            ..Default::default()
        });
        let mut last = Vec::new();
        for _ in 0..14 {
            let frame = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(910., 620.))),
                ..Default::default()
            }, |ctx| egui::CentralPanel::default().show(ctx, |ui| {
                let id = ui.make_persistent_id(("library_activity", &app.p().id));
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, true);
                state.set_open(true);
                state.store(ctx);
                ui.data_mut(|data| data.insert_temp(id.with(("job_details", "failed-take", "")), true));
                app.library_generation_activity(ui);
            }).inner);
            last = frame.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos.y)),
                _ => None,
            }).collect();
        }
        let get = |label: &str| last.iter().find(|(text, _)| text == label).map(|(_, y)| *y);
        assert_eq!(last.iter().filter(|(text, _)| text.contains("Studio permission is missing")).count(), 1);
        assert!(get("Download failed").is_some());
        assert!(get("VIDEO / Download failed").is_none());
        assert!(get("Retry download").unwrap() < get("Request and receipt").unwrap());
        assert!(get("Hide details").is_some());
    }

    #[test]
    fn request_stages_follow_provider_receipts_and_import() {
        let mut job = Job {
            backend: Backend::BflStudio,
            ..Default::default()
        };
        for (status, label, active) in [
            ("awaiting_agent", "Waiting for Studio agent", true),
            ("queued", "Queued", true),
            ("running", "Generating", true),
            ("failed", "Generation failed", false),
            ("cancelled", "Cancelled", false),
            ("submission_unknown", "Submission unconfirmed", false),
            ("completed", "Waiting for media import", true),
        ] {
            job.status = status.into();
            assert_eq!(request_stage(&job, false), (label, active));
        }
        assert_eq!(request_stage(&job, true), ("Importing media", true));
        job.download_error = "Fixture import error".into();
        assert_eq!(request_stage(&job, false), ("Import failed", false));
        job.downloaded = true;
        assert_eq!(request_stage(&job, false), ("Take ready", false));
        job.detached_reason = Some("Fixture".into());
        assert_eq!(request_stage(&job, false), ("Detached request", false));
    }

    #[test]
    fn generation_tile_tracks_the_shot_without_switching_its_preview() {
        let (_dir, ctx, mut app) = fixture();
        app.add_scene();
        app.add_shot();
        let shot = app.selected_shot.clone().unwrap();
        app.ui.storyboard_view = StoryboardView::Generations;
        let original = Asset {
            id: "approved".into(),
            kind: Kind::Video,
            name: "Approved".into(),
            ..Default::default()
        };
        app.pm().assets.push(original);
        app.pm().shots[0].video_asset = Some("approved".into());
        app.ui.preview_output = Some((shot.clone(), "approved".into()));
        app.pm().jobs.push(Job {
            id: "local-test".into(),
            shot: Some(shot.clone()),
            kind: Kind::Video,
            backend: Backend::BflStudio,
            ..Default::default()
        });
        let labels = |app: &mut App| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820., 680.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.storyboard(ui));
                },
            );
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for reduced in [false, true] {
            app.ui.reduce_motion = reduced;
            for (status, label) in [
                ("awaiting_agent", "Waiting for Studio agent"),
                ("queued", "Queued"),
                ("running", "Generating"),
                ("failed", "Generation failed"),
                ("cancelled", "Cancelled"),
            ] {
                app.pm().jobs[0].status = status.into();
                let text = labels(&mut app);
                assert!(text.iter().any(|s| s == label), "{text:?}");
                assert!(text.iter().any(|s| s == "Take 1 · In cut"));
                assert_eq!(app.ui.preview_output.as_ref().unwrap().1, "approved");
            }
        }
        app.pm().jobs[0].status = "completed".into();
        let job = app.p().jobs[0].clone();
        app.pm().accept_output(&job, "/fixture/candidate.mp4", None);
        let text = labels(&mut app);
        assert!(!text.iter().any(|s| s == "New take"), "{text:?}");
        assert!(text.iter().any(|s| s == "Take 2 · Ready"), "{text:?}");
        assert_eq!(app.p().shots[0].video_asset.as_deref(), Some("approved"));
        assert_eq!(app.ui.preview_output.as_ref().unwrap().1, "approved");
    }

    #[test]
    fn empty_generations_message_stays_below_take_actions() {
        let (_dir, ctx, mut app) = fixture();
        app.add_scene();
        app.add_shot();
        app.ui.storyboard_view = StoryboardView::Generations;
        for width in [742., 1536.] {
            let input = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 620.))),
                ..Default::default()
            };
            let mut draw = |ctx: &egui::Context| {
                app.header(ctx);
                egui::CentralPanel::default().show(ctx, |ui| app.storyboard(ui));
            };
            let _ = ctx.run(input(), &mut draw);
            let output = ctx.run(input(), draw);
            let positions = |title: &str| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == title => Some(text.pos.y),
                    _ => None,
                })
            };
            let takes = positions("Takes").unwrap();
            let empty = positions("No takes yet. Generate one to preview it here.").unwrap();
            assert!(
                empty > takes && empty - takes < 55.,
                "take section must not leave a blank panel"
            );
        }
    }

    #[test]
    fn scene_name_query_keeps_a_matching_empty_scene_visible() {
        let (_directory, ctx, mut app) = fixture();
        app.pm().scenes.push(Scene {
            id: "harbour".into(),
            title: "Harbour".into(),
            ..Default::default()
        });
        app.ui.shot_search = "  HaRbOuR  ".into();
        let before = serde_json::to_value(&app.w).unwrap();
        let text = outline_text(&ctx, &mut app);
        assert!(
            text.iter().any(|text| text == "01  Harbour (0)"),
            "{text:?}"
        );
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    }

    #[test]
    fn scene_and_shot_queries_filter_real_outline_rows_without_editing_the_document() {
        let (_directory, ctx, mut app) = fixture();
        app.pm().scenes.push(Scene {
            id: "harbour".into(),
            title: "Harbour".into(),
            ..Default::default()
        });
        for title in ["Alpha", "Beta"] {
            app.pm().shots.push(Shot {
                id: title.into(),
                scene: "harbour".into(),
                title: title.into(),
                duration: 5.,
                ..Default::default()
            });
        }
        let before = serde_json::to_value(&app.w).unwrap();
        app.ui.shot_search = "harbour".into();
        let text = outline_text(&ctx, &mut app);
        assert!(
            text.iter().any(|text| text == "01  Harbour (2)"),
            "{text:?}"
        );
        assert!(text.iter().any(|text| text == "Alpha"), "{text:?}");
        assert!(text.iter().any(|text| text == "Beta"), "{text:?}");
        app.ui.shot_search = "beta".into();
        let text = outline_text(&ctx, &mut app);
        assert!(
            text.iter().any(|text| text == "01  Harbour (1)"),
            "{text:?}"
        );
        assert!(text.iter().any(|text| text == "B"), "{text:?}");
        assert!(text.iter().any(|text| text == "Beta"), "{text:?}");
        assert!(!text.iter().any(|text| text == "Alpha"), "{text:?}");
        assert_eq!(
            [shot_letter(0), shot_letter(25), shot_letter(26)],
            ["A", "Z", "AA"]
        );
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    }

    #[test]
    fn mcp_project_activation_clears_the_production_query() {
        let (_directory, _ctx, mut app) = fixture();
        let other = Project::new("Other");
        let project = other.id.clone();
        app.w.projects.push(other);
        app.ui.shot_search = "Only in the previous project".into();
        app.control_command(
            "projects.activate",
            serde_json::json!({"project_id":project,"operation_id":"production-query-activate"}),
        )
        .unwrap();
        assert_eq!(app.p().id, project);
        assert!(app.ui.shot_search.is_empty());
    }

    #[test]
    fn native_project_import_clears_query_only_when_it_changes_active_project() {
        for switched_while_pending in [false, true] {
            let (_directory, _ctx, mut app) = fixture();
            let original = app.p().id.clone();
            app.file_task = Some(file_ui::Pending {
                id: "production-import".into(),
                label: "Import project",
                target: file_ui::Target::Project { active: original },
            });
            if switched_while_pending {
                app.w.projects.push(Project::new("Other"));
                app.w.active = 1;
            }
            app.ui.shot_search = "Current project query".into();
            app.finish_file_task(
                "production-import",
                Ok(Some(file_tasks::Output::Project(Box::new(Project::new(
                    "Imported",
                ))))),
            );
            if switched_while_pending {
                assert_eq!(app.p().name, "Other");
                assert_eq!(app.ui.shot_search, "Current project query");
            } else {
                assert_eq!(app.p().name, "Imported");
                assert!(app.ui.shot_search.is_empty());
            }
        }
    }
}
