use super::{clock, Actions, Transport};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use std::time::Duration;

const INK: Color32 = Color32::from_rgb(244, 246, 248);
const ACCENT: Color32 = Color32::from_rgb(111, 196, 255);
const IDLE_SECONDS: f64 = 2.25;
pub(super) const BAR_HEIGHT: f32 = 30.;

#[derive(Default)]
pub(super) struct Overlay {
    last_interaction: Option<f64>,
    hovered: bool,
    seek_id: Option<egui::Id>,
}

pub(super) struct Status<'a> {
    pub loading: bool,
    pub error: Option<&'a str>,
    pub muted: bool,
    pub audio_available: bool,
    pub timeline: bool,
}

#[derive(Default)]
pub(super) struct Result {
    pub actions: Actions,
    pub muted: Option<bool>,
    pub retry: bool,
}

struct Geometry {
    scrim: Rect,
    seek: Rect,
    play: Rect,
    restart: Rect,
    mute: Rect,
    clock: Rect,
}

impl Geometry {
    fn new(rect: Rect) -> Self {
        let width = rect.width();
        let padding = (width * 0.025).clamp(3., 10.).min(width / 10.);
        let button = (if width < 220. { 18_f32 } else { 24_f32 })
            .min(width / 5.)
            .min(rect.height() * 0.75);
        let gap = (width * 0.02).clamp(2., 6.).min(width / 14.);
        let bottom = rect.bottom() - (rect.height() / 20.).min(3.);
        let top = bottom - button;
        let play = Rect::from_min_size(Pos2::new(rect.left() + padding, top), Vec2::splat(button));
        let mute = Rect::from_min_size(
            Pos2::new(rect.right() - padding - button, top),
            Vec2::splat(button),
        );
        let restart = if width >= 120. {
            play.translate(Vec2::new(button + gap, 0.))
        } else {
            Rect::NOTHING
        };
        let clock_width = if width >= 280. {
            102.
        } else if width >= 155. {
            68.
        } else {
            0.
        };
        let clock = if clock_width > 0. {
            Rect::from_min_size(
                Pos2::new(mute.left() - gap - clock_width, top),
                Vec2::new(clock_width, button),
            )
        } else {
            Rect::NOTHING
        };
        let seek_start = if restart.is_positive() {
            restart.right()
        } else {
            play.right()
        };
        let seek_end = if clock.is_positive() {
            clock.left()
        } else {
            mute.left()
        };
        Self {
            scrim: Rect::from_min_max(Pos2::new(rect.left(), (top - 8.).max(rect.top())), rect.max),
            seek: Rect::from_min_max(
                Pos2::new(seek_start + gap, top),
                Pos2::new(seek_end - gap, bottom),
            ),
            play,
            restart,
            mute,
            clock,
        }
    }
}

#[cfg(test)]
pub(super) fn seek_rect(rect: Rect) -> Rect {
    Geometry::new(rect).seek
}

impl Overlay {
    pub fn reset(&mut self) {
        self.last_interaction = None;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        transport: Transport,
        status: Status<'_>,
    ) -> Result {
        self.draw(ui, rect, transport, status, false)
    }

    pub fn show_bar(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        transport: Transport,
        status: Status<'_>,
    ) -> Result {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, BAR_HEIGHT), egui::Sense::hover());
        let error = status.error;
        let mut result = self.draw(ui, rect, transport, status, true);
        if let Some(error) = error {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Preview unavailable: {error}"));
                result.retry = ui.small_button("Retry preview").clicked();
            });
        }
        result
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        transport: Transport,
        status: Status<'_>,
        bar: bool,
    ) -> Result {
        let transport = transport.sanitized();
        let geometry = Geometry::new(rect);
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("video-overlay")
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        overlay.set_clip_rect(ui.clip_rect().intersect(rect));
        let id = overlay.id();
        let enabled = (status.timeline || !status.loading && status.error.is_none())
            && transport.duration > 0.;
        let background = (!bar).then(|| {
            let response = overlay.interact(rect, id.with("background"), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    enabled,
                    if transport.playing {
                        "Pause video"
                    } else {
                        "Play video"
                    },
                )
            });
            response
        });
        let (now, hovered, moved, pointer_down) = overlay.input(|input| {
            (
                input.time,
                input
                    .pointer
                    .hover_pos()
                    .is_some_and(|pos| rect.contains(pos)),
                input.pointer.delta() != Vec2::ZERO,
                input.pointer.any_down(),
            )
        });
        let focused = overlay.memory(|memory| {
            ["background", "play", "restart", "seek", "mute", "retry"]
                .iter()
                .any(|key| memory.has_focus(id.with(key)))
                || self.seek_id.is_some_and(|id| memory.has_focus(id))
        });
        if self.last_interaction.is_none()
            || hovered && (!self.hovered || moved || pointer_down)
            || focused
        {
            self.last_interaction = Some(now);
        }
        self.hovered = hovered;
        let visible = bar
            || !transport.playing
            || status.loading
            || status.error.is_some()
            || focused
            || now - self.last_interaction.unwrap_or(now) < IDLE_SECONDS;
        let mut result = Result::default();
        if visible {
            if !bar {
                paint_scrim(overlay.painter(), geometry.scrim);
            }
            if icon_button(
                &mut overlay,
                geometry.play,
                id.with("play"),
                if transport.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                if transport.playing { "Pause" } else { "Play" },
                enabled,
            )
            .clicked()
            {
                result.actions.toggle(transport);
            }
            if geometry.restart.is_positive()
                && icon_button(
                    &mut overlay,
                    geometry.restart,
                    id.with("restart"),
                    Icon::Restart,
                    "Restart from beginning",
                    enabled,
                )
                .clicked()
            {
                result.actions.seek = Some(0.);
            }
            let time = format!(
                "{} / {}",
                clock(transport.position),
                clock(transport.duration)
            );
            if geometry.clock.is_positive() {
                let font = egui::FontId::monospace(if rect.width() < 280. { 10. } else { 11. });
                overlay
                    .painter()
                    .with_clip_rect(geometry.clock.intersect(rect))
                    .text(
                        geometry.clock.right_center(),
                        egui::Align2::RIGHT_CENTER,
                        time,
                        font,
                        INK,
                    );
            }
            if icon_button(
                &mut overlay,
                geometry.mute,
                id.with("mute"),
                if status.muted {
                    Icon::Muted
                } else {
                    Icon::Volume
                },
                if status.muted { "Unmute" } else { "Mute" },
                status.audio_available,
            )
            .clicked()
            {
                result.muted = Some(!status.muted);
            }
            let mut position = transport.position;
            // A native slider retains keyboard and accessibility value actions.
            let mut seek_ui = overlay.new_child(
                egui::UiBuilder::new()
                    .id_salt("seek-control")
                    .max_rect(geometry.seek)
                    .layout(egui::Layout::centered_and_justified(
                        egui::Direction::TopDown,
                    )),
            );
            seek_ui.spacing_mut().slider_width = geometry.seek.width();
            seek_ui.spacing_mut().slider_rail_height = 3.;
            seek_ui.spacing_mut().interact_size.y = geometry.seek.height();
            seek_ui.spacing_mut().icon_width = 11.;
            seek_ui.visuals_mut().selection.bg_fill = ACCENT;
            seek_ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(180);
            let seek = seek_ui.add_enabled(
                enabled,
                egui::Slider::new(&mut position, 0.0..=transport.duration.max(0.01))
                    .show_value(false)
                    .trailing_fill(true),
            );
            self.seek_id = Some(seek.id);
            seek.widget_info(|| egui::WidgetInfo::slider(enabled, position, "Video position"));
            let seeking = seek.dragged() || seek.has_focus() || seek.is_pointer_button_down_on();
            if enabled && seek.changed() {
                result.actions.seek = Some(position);
            }
            seek.on_hover_text("Seek video (Left / Right arrows when focused)");
            if seeking {
                self.last_interaction = Some(now);
            }
        }

        if status.loading && !bar {
            overlay.painter().text(
                rect.center() - Vec2::new(0., geometry.scrim.height() * 0.25),
                egui::Align2::CENTER_CENTER,
                "Loading preview...",
                egui::FontId::proportional(14.),
                INK,
            );
        }
        let mut error_rect = Rect::NOTHING;
        if let Some(error) = status.error.filter(|_| !bar) {
            error_rect = rect.shrink(8.);
            let text = overlay.painter().layout(
                format!("Preview unavailable\n{error}"),
                egui::FontId::proportional(13.),
                INK,
                (error_rect.width().min(460.) - 20.).max(1.),
            );
            let height = (text.size().y + 46.).min(error_rect.height());
            let panel = Rect::from_center_size(
                error_rect.center(),
                Vec2::new(error_rect.width().min(460.), height),
            );
            overlay
                .painter()
                .rect_filled(panel, 6., Color32::from_black_alpha(220));
            let retry = Rect::from_center_size(
                Pos2::new(panel.center().x, panel.bottom() - 18.),
                Vec2::new(112_f32.min(panel.width() - 8.), 28.),
            );
            let text_rect = Rect::from_min_max(
                panel.min + Vec2::new(10., 7.),
                Pos2::new(panel.right() - 10., retry.top() - 4.),
            );
            overlay
                .painter()
                .with_clip_rect(text_rect)
                .galley(text_rect.min, text, INK);
            let response = overlay.interact(retry, id.with("retry"), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Retry preview")
            });
            overlay.painter().rect_filled(
                retry,
                5.,
                if response.hovered() || response.has_focus() {
                    Color32::from_rgb(27, 96, 143)
                } else {
                    Color32::from_rgb(12, 76, 119)
                },
            );
            overlay.painter().text(
                retry.center(),
                egui::Align2::CENTER_CENTER,
                "Retry preview",
                egui::FontId::proportional(13.),
                INK,
            );
            result.retry = response
                .on_hover_text(format!("{error}\n\nReload this video preview"))
                .clicked();
        }
        if let Some(background) = background {
            if enabled
                && background.clicked()
                && background.interact_pointer_pos().is_none_or(|pos| {
                    !(visible && geometry.scrim.contains(pos) || error_rect.contains(pos))
                })
            {
                result.actions.toggle(transport);
            }
            if background.has_focus() {
                overlay.painter().rect_stroke(
                    rect.shrink(1.),
                    5.,
                    Stroke::new(1.5_f32, ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if !bar && transport.playing && visible && !focused {
            overlay
                .ctx()
                .request_repaint_after(Duration::from_millis(100));
        }
        result
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Restart,
    Volume,
    Muted,
}

fn icon_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter()
            .rect_filled(rect, 5., Color32::from_white_alpha(35));
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                5.,
                Stroke::new(1.5_f32, ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }
    let color = if enabled {
        INK
    } else {
        Color32::from_gray(130)
    };
    let point = |x: f32, y: f32| rect.center() + Vec2::new(x, y) * (rect.width() / 30.);
    let stroke = Stroke::new(1.5_f32, color);
    let line = |a: (f32, f32), b: (f32, f32)| {
        ui.painter()
            .line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
    };
    match icon {
        Icon::Play => {
            line((-4., -7.), (7., 0.));
            line((7., 0.), (-4., 7.));
            line((-4., 7.), (-4., -7.));
        }
        Icon::Pause => {
            line((-4., -7.), (-4., 7.));
            line((4., -7.), (4., 7.));
        }
        Icon::Restart => {
            line((-6., -6.), (-6., 6.));
            line((7., -6.), (-2., 0.));
            line((-2., 0.), (7., 6.));
            line((7., 6.), (7., -6.));
        }
        Icon::Volume | Icon::Muted => {
            for (a, b) in [
                ((-8., -3.), (-4., -3.)),
                ((-4., -3.), (1., -7.)),
                ((1., -7.), (1., 7.)),
                ((1., 7.), (-4., 3.)),
                ((-4., 3.), (-8., 3.)),
                ((-8., 3.), (-8., -3.)),
            ] {
                line(a, b);
            }
            if matches!(icon, Icon::Muted) {
                line((5., -4.), (11., 4.));
                line((11., -4.), (5., 4.));
            } else {
                line((5., -4.), (8., 0.));
                line((8., 0.), (5., 4.));
                line((8., -7.), (12., 0.));
                line((12., 0.), (8., 7.));
            }
        }
    }
    response.on_hover_text(label)
}

fn paint_scrim(painter: &egui::Painter, rect: Rect) {
    let mut mesh = egui::epaint::Mesh::default();
    for (pos, alpha) in [
        (rect.left_top(), 0),
        (rect.right_top(), 0),
        (rect.left_bottom(), 235),
        (rect.right_bottom(), 235),
    ] {
        mesh.colored_vertex(pos, Color32::from_black_alpha(alpha));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        ctx: egui::Context,
        overlay: Overlay,
        transport: Transport,
        loading: bool,
        error: Option<String>,
        time: f64,
        rect: Rect,
        size: Vec2,
        editor: egui::Id,
        text: String,
        background: egui::Id,
    }

    impl Fixture {
        fn new() -> Self {
            let mut fixture = Self {
                ctx: egui::Context::default(),
                overlay: Overlay::default(),
                transport: Transport {
                    position: 4.,
                    duration: 180.,
                    playing: false,
                },
                loading: false,
                error: None,
                time: 0.,
                rect: Rect::NOTHING,
                size: Vec2::new(320., 180.),
                editor: egui::Id::new("overlay-test-editor"),
                text: "Prompt".into(),
                background: egui::Id::NULL,
            };
            fixture.frame(vec![]);
            fixture
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> (Result, egui::FullOutput) {
            self.time += 0.1;
            let mut result = Result::default();
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    events,
                    time: Some(self.time),
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.text).id(self.editor));
                        self.rect = ui.allocate_exact_size(self.size, egui::Sense::hover()).0;
                        let cursor = ui.next_widget_position();
                        result = self.overlay.show(
                            ui,
                            self.rect,
                            self.transport,
                            Status {
                                loading: self.loading,
                                error: self.error.as_deref(),
                                muted: false,
                                audio_available: true,
                                timeline: false,
                            },
                        );
                        assert_eq!(
                            cursor,
                            ui.next_widget_position(),
                            "an overlay must not move its parent's layout cursor"
                        );
                        // Child UI IDs use the same stable parent + salt construction.
                        self.background = ui
                            .new_child(egui::UiBuilder::new().id_salt("video-overlay"))
                            .id()
                            .with("background");
                    });
                },
            );
            (result, output)
        }

        fn click(&mut self, pos: Pos2) -> Result {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }])
            .0
        }
    }

    #[test]
    fn narrow_square_preview_keeps_the_complete_clock_readable() {
        let mut fixture = Fixture::new();
        fixture.size = Vec2::splat(155.);
        let (_, output) = fixture.frame(vec![]);
        let clock = Geometry::new(fixture.rect).clock;
        let text = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "0:04 / 3:00" => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("elapsed and total time must be drawn");
        assert!(
            clock.contains_rect(text),
            "clock {text:?} is clipped by {clock:?}"
        );
    }

    #[test]
    fn every_transport_control_stays_inside_the_image() {
        for size in [
            Vec2::new(640., 360.),
            Vec2::new(320., 180.),
            Vec2::new(240., 135.),
        ] {
            let rect = Rect::from_min_size(Pos2::new(31., 47.), size);
            let geometry = Geometry::new(rect);
            for control in [
                geometry.scrim,
                geometry.seek,
                geometry.play,
                geometry.restart,
                geometry.mute,
                geometry.clock,
            ] {
                assert!(
                    rect.contains_rect(control),
                    "control {control:?} leaves image {rect:?}"
                );
            }
        }
    }

    #[test]
    fn controls_and_scrubber_share_a_compact_row() {
        for width in [92., 120., 145., 155., 240., 640.] {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, width * 9. / 16.));
            let g = Geometry::new(rect);
            assert!(g.scrim.height() <= 36.);
            assert!(g.seek.width() >= 12.);
            let controls = [g.play, g.restart, g.seek, g.clock, g.mute];
            let active: Vec<_> = controls.into_iter().filter(|r| r.is_positive()).collect();
            for control in &active {
                assert!(rect.contains_rect(*control));
                assert_eq!(control.center().y, g.seek.center().y);
            }
            for pair in active.windows(2) {
                assert!(pair[0].right() < pair[1].left());
            }
        }
    }

    #[test]
    fn overlay_buttons_and_video_background_toggle_once() {
        let mut fixture = Fixture::new();
        let geometry = Geometry::new(fixture.rect);
        assert_eq!(
            fixture.click(geometry.play.center()).actions,
            Actions {
                playing: Some(true),
                seek: None
            }
        );
        assert_eq!(
            fixture.click(geometry.restart.center()).actions,
            Actions {
                playing: None,
                seek: Some(0.)
            }
        );
        let mute = fixture.click(geometry.mute.center());
        assert_eq!(mute.muted, Some(true));
        assert_eq!(mute.actions, Actions::default());
        assert_eq!(
            fixture.click(fixture.rect.center()).actions,
            Actions {
                playing: Some(true),
                seek: None
            }
        );
    }

    #[test]
    fn overlay_seek_uses_the_supplied_transport_duration() {
        let mut fixture = Fixture::new();
        let seek = Geometry::new(fixture.rect).seek;
        let position = fixture
            .click(Pos2::new(
                seek.left() + seek.width() * 0.75,
                seek.center().y,
            ))
            .actions
            .seek;
        assert!(
            position.is_some_and(|position| position > 120. && position < 150.),
            "whole-cut seek must use the 180s transport: {position:?}"
        );
    }

    #[test]
    fn loading_and_errors_disable_transport_but_keep_retry_available() {
        let mut fixture = Fixture::new();
        fixture.loading = true;
        fixture.frame(vec![]);
        let geometry = Geometry::new(fixture.rect);
        for pos in [
            geometry.play.center(),
            geometry.restart.center(),
            geometry.seek.center(),
            fixture.rect.center(),
        ] {
            assert_eq!(fixture.click(pos).actions, Actions::default());
        }
        fixture.loading = false;
        fixture.error = Some("The video file is missing. Download the output again.".into());
        let (_, output) = fixture.frame(vec![]);
        let retry = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "Retry preview" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("recovery must be drawn within the video");
        assert!(fixture.rect.contains(retry));
        assert!(fixture.click(retry).retry);
        assert_eq!(
            fixture.click(geometry.play.center()).actions,
            Actions::default()
        );
    }

    #[test]
    fn compact_errors_keep_retry_inside_the_image_and_separate_from_diagnostic() {
        for width in [320., 180.] {
            let mut fixture = Fixture::new();
            fixture.size = Vec2::new(width, 100.);
            fixture.error = Some("The video file is missing. Download the output again.".into());
            let (_, output) = fixture.frame(vec![]);
            let retry = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::epaint::Shape::Rect(shape)
                        if shape.fill == Color32::from_rgb(12, 76, 119) =>
                    {
                        Some(shape.rect)
                    }
                    _ => None,
                })
                .expect("retry must be drawn");
            assert!(
                fixture.rect.contains_rect(retry),
                "retry {retry:?} leaves {:?}",
                fixture.rect
            );
            assert!(retry.height() >= 26.);
            let diagnostic = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::epaint::Shape::Text(text)
                        if text.galley.text().starts_with("Preview unavailable") =>
                    {
                        Some(text.visual_bounding_rect().intersect(clipped.clip_rect))
                    }
                    _ => None,
                })
                .expect("diagnostic must be drawn");
            assert!(diagnostic.height() >= 13.);
            assert!(
                diagnostic.bottom() <= retry.top(),
                "diagnostic overlaps retry"
            );
            assert!(fixture.click(retry.center()).retry);
        }
    }

    #[test]
    fn keyboard_playback_requires_player_focus() {
        let mut fixture = Fixture::new();
        let space = || egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        fixture
            .ctx
            .memory_mut(|memory| memory.request_focus(fixture.editor));
        let result = fixture
            .frame(vec![space(), egui::Event::Text(" ".into())])
            .0;
        assert_eq!(result.actions, Actions::default());
        assert!(fixture.text.contains(' '));
        fixture.frame(vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        fixture
            .ctx
            .memory_mut(|memory| memory.request_focus(fixture.background));
        assert_eq!(fixture.frame(vec![space()]).0.actions.playing, Some(true));
    }

    #[test]
    fn playing_controls_hide_after_idle_and_reveal_on_pointer_movement() {
        let mut fixture = Fixture::new();
        fixture.transport.playing = true;
        fixture.time += 3.;
        let (_, hidden) = fixture.frame(vec![]);
        let clock_visible = |output: &egui::FullOutput| {
            output.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::epaint::Shape::Text(text) if text.galley.text() == "0:04 / 3:00"))
        };
        assert!(!clock_visible(&hidden));
        let center = fixture.rect.center();
        let (_, visible) = fixture.frame(vec![egui::Event::PointerMoved(center)]);
        assert!(clock_visible(&visible));
    }
}
