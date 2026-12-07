use super::*;
use std::ops::Range;

pub(super) fn handle(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    value.trim_matches('-').chars().take(32).collect()
}

pub(super) fn valid_handle(value: &str) -> bool {
    let mut bytes = value.bytes();
    !value.is_empty()
        && value.len() <= 32
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub(super) fn concept_handle(node: &Node) -> String {
    if node.reference_name.trim().is_empty() {
        handle(&node.title)
    } else {
        node.reference_name.clone()
    }
}

pub(super) fn matching_concept_tags(project: &Project, query: &str) -> Vec<(String, String, String)> {
    let query = query.trim().trim_start_matches('@').to_lowercase();
    let mut choices = project.nodes.iter().filter(|node| node.concept_kind.is_some())
        .filter_map(|node| {
            let handle = concept_handle(node);
            (node.title.to_lowercase().contains(&query) || handle.to_lowercase().contains(&query))
                .then(|| (node.id.clone(), node.title.clone(), handle))
        }).collect::<Vec<_>>();
    choices.sort_by_cached_key(|(id, title, handle)| (title.to_lowercase(), handle.clone(), id.clone()));
    choices
}

// Cursor offsets are characters; replacement ranges must be UTF-8 byte offsets.
pub(super) fn query(text: &str, cursor: usize) -> Option<(Range<usize>, String)> {
    let end = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(i, _)| i);
    let before = &text[..end];
    let start = before.rfind('@')?;
    if start > 0
        && before[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return None;
    }
    let value = &before[start + 1..];
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let tail = text[end..]
        .char_indices()
        .find(|(_, c)| !c.is_ascii_alphanumeric() && *c != '-' && *c != '_')
        .map_or(text.len(), |(i, _)| end + i);
    Some((start..tail, value.to_ascii_lowercase()))
}

pub(super) fn mention_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    text.char_indices().filter_map(move |(start, c)| {
        if c != '@'
            || (start > 0
                && text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_'))
        {
            return None;
        }
        let end = text[start + 1..]
            .char_indices()
            .find(|(_, c)| !c.is_alphanumeric() && *c != '-' && *c != '_')
            .map_or(text.len(), |(offset, _)| start + 1 + offset);
        Some(start..end)
    })
}

fn resolve_handle<'a>(project: &'a Project, word: &str) -> Result<&'a Node, String> {
    if !valid_handle(word) {
        return Err(format!("@{word} is not a valid concept handle. Choose a concept from autocomplete; handles use 1-32 lowercase letters, numbers, hyphens or underscores."));
    }
    let mut matching = project
        .nodes
        .iter()
        .filter(|n| n.concept_kind.is_some() && concept_handle(n) == word);
    let node=matching.next().ok_or_else(||format!("Unknown concept @{word}. Choose an existing concept from autocomplete or create it in Design canvas."))?;
    if matching.next().is_some() {
        return Err(format!(
            "The handle @{word} is ambiguous. Give these concepts different reference handles."
        ));
    }
    Ok(node)
}

pub(super) fn referenced<'a>(project: &'a Project, prompt: &str) -> Result<Vec<&'a Node>, String> {
    referenced_with_aliases(project, prompt, &[])
}

pub(super) fn referenced_with_aliases<'a>(
    project: &'a Project,
    prompt: &str,
    attached: &[&str],
) -> Result<Vec<&'a Node>, String> {
    let mut found = Vec::new();
    for range in mention_ranges(prompt) {
        let word = &prompt[range.start + 1..range.end];
        if attached.contains(&word) {
            continue;
        }
        let node = if concept_audio::is_alias(word) {
            project.concept_audio_reference(word)?.0
        } else {
            resolve_handle(project, word)?
        };
        if !found.iter().any(|n: &&Node| n.id == node.id) {
            found.push(node);
        }
    }
    Ok(found)
}

pub(super) fn image_prompt(prompt: &str, names: &[&str]) -> String {
    let mut rewritten = String::new();
    let mut offset = 0;
    for range in mention_ranges(prompt) {
        rewritten.push_str(&prompt[offset..range.start]);
        let alias = &prompt[range.start + 1..range.end];
        if let Some(index) = names.iter().position(|name| *name == alias) {
            let prefix = &prompt[..range.start];
            let word = prefix
                .split_whitespace()
                .last()
                .unwrap_or("")
                .to_ascii_lowercase();
            let determiner = prefix.ends_with(char::is_whitespace)
                && [
                    "the", "a", "an", "this", "that", "these", "those", "my", "your", "its",
                    "their",
                ]
                .contains(&word.as_str());
            if !determiner {
                rewritten.push_str("the ");
            }
            rewritten.push_str(&alias.replace(['-', '_'], " "));
            rewritten.push_str(&format!(" from image {}", index + 1));
        } else {
            rewritten.push_str(&prompt[range.clone()]);
        }
        offset = range.end;
    }
    rewritten.push_str(&prompt[offset..]);
    rewritten
}

pub(super) fn insert_mention(text: &mut String, range: Range<usize>, name: &str) -> usize {
    let suffix = &text[range.end..];
    let replacement = if suffix.starts_with(char::is_whitespace) {
        format!("@{name}")
    } else {
        format!("@{name} ")
    };
    let mut cursor = text[..range.start].chars().count() + replacement.chars().count();
    if suffix.starts_with(char::is_whitespace) {
        cursor += 1;
    }
    text.replace_range(range, &replacement);
    cursor
}

fn prompt_layout(
    project: &Project,
    text: &str,
    font_id: egui::FontId,
    color: Color32,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let normal = egui::text::TextFormat::simple(font_id, color);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut offset = 0;
    for range in mention_ranges(text) {
        if offset < range.start {
            job.append(&text[offset..range.start], 0., normal.clone());
        }
        let mut format = normal.clone();
        let name = &text[range.start + 1..range.end];
        let resolved = if concept_audio::is_alias(name) {
            project.concept_audio_reference(name).is_ok()
        } else {
            resolve_handle(project, name).is_ok()
        };
        if resolved {
            format.color = Color32::from_rgb(111, 196, 255);
            format.background = Color32::from_rgb(13, 47, 70);
        } else {
            format.color = Color32::from_rgb(231, 166, 155);
            format.background = Color32::from_rgb(58, 29, 28);
            format.underline = Stroke::new(1.0_f32, format.color);
        }
        job.append(&text[range.clone()], 0., format);
        offset = range.end;
    }
    job.append(&text[offset..], 0., normal);
    job
}

fn highlighted_prompt_editor(
    ui: &mut egui::Ui,
    project: &Project,
    text: &mut String,
    editor_id: egui::Id,
) -> egui::text_edit::TextEditOutput {
    let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
        let font = egui::FontSelection::Default.resolve(ui.style());
        let color = ui
            .visuals()
            .override_text_color
            .unwrap_or_else(|| ui.visuals().widgets.inactive.text_color());
        let job = prompt_layout(project, text, font, color, wrap_width);
        ui.fonts(|fonts| fonts.layout_job(job))
    };
    interface::text_area(text)
        .id(editor_id)
        .min_size(Vec2::new(0., 230.))
        .desired_width(f32::INFINITY)
        .desired_rows(12)
        .hint_text("Describe the shot. Type @ to attach a concept image...")
        .layouter(&mut layouter)
        .show(ui)
}

#[derive(Clone)]
struct Suggestions {
    rect: egui::Rect,
    selected: usize,
    search: String,
}

fn suggestion_cursor(output: &egui::text_edit::TextEditOutput) -> Option<usize> {
    output
        .cursor_range
        .map(|range| range.primary.ccursor.index)
        .or_else(|| {
            output
                .state
                .cursor
                .char_range()
                .map(|range| range.primary.index)
        })
}

fn suggestion_keys(ui: &mut egui::Ui, active: bool) -> (bool, bool, bool, bool) {
    if active {
        ui.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    || input.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
            )
        })
    } else {
        (false, false, false, false)
    }
}

fn suggestion_anchor(output: &egui::text_edit::TextEditOutput, clip: Rect) -> Rect {
    let cursor = output.cursor_range.map(|range| range.primary).or_else(|| {
        output.state.cursor.char_range().map(|range| output.galley.from_ccursor(range.primary))
    });
    let bounds = output.text_clip_rect.intersect(clip);
    if let Some(cursor) = cursor.filter(|_| bounds.is_positive()) {
        let caret = output.galley.pos_from_cursor(&cursor).translate(output.galley_pos.to_vec2());
        let x = caret.left().clamp(bounds.left(), bounds.right());
        return Rect::from_min_max(
            Pos2::new(x, caret.top().clamp(bounds.top(), bounds.bottom())),
            Pos2::new(x, caret.bottom().clamp(bounds.top(), bounds.bottom())),
        );
    }
    output.response.rect.intersect(clip)
}

fn suggestion_area(
    ui: &egui::Ui,
    popup_id: egui::Id,
    output: &egui::text_edit::TextEditOutput,
) -> (egui::Area, egui::Frame, f32, f32) {
    let ctx = ui.ctx();
    let screen = ctx.screen_rect().shrink(4.);
    let mut anchor = suggestion_anchor(output, ui.clip_rect());
    if let Some(transform) = ctx.layer_transform_to_global(ui.layer_id()) {
        anchor = transform * anchor;
    }
    let below = (screen.bottom() - anchor.bottom() - 4.).max(0.);
    let above = (anchor.top() - screen.top() - 4.).max(0.);
    let opens_below = below >= 190. || below >= above;
    let (position, pivot, available_height) = if opens_below {
        (
            anchor.left_bottom() + Vec2::new(0., 4.),
            egui::Align2::LEFT_TOP,
            below,
        )
    } else {
        (
            anchor.left_top() - Vec2::new(0., 4.),
            egui::Align2::LEFT_BOTTOM,
            above,
        )
    };
    let frame = egui::Frame::popup(ui.style());
    let margins = frame.total_margin().sum();
    let width = output.response.rect.width().clamp(280., 360.).min(screen.width());
    let inner_width = (width - margins.x).max(0.);
    let list_height = (available_height
        - margins.y
        - ui.text_style_height(&egui::TextStyle::Small)
        - ui.spacing().item_spacing.y)
        .clamp(0., 150.);
    let area = egui::Area::new(popup_id)
        .kind(egui::UiKind::Popup)
        .order(egui::Order::Foreground)
        .movable(false)
        .sense(egui::Sense::hover())
        .fixed_pos(position)
        .pivot(pivot)
        .default_width(width)
        .constrain_to(screen);
    (area, frame, inner_width, list_height)
}

pub(super) enum CanvasPromptReference {
    Card(String),
    Concept { id: String, range: Range<usize> },
}

pub(super) fn canvas_prompt_editor(
    ui: &mut egui::Ui,
    text: &mut String,
    editor_id: egui::Id,
    choices: &[(String, String, String)],
    concepts: &[(String, String, String)],
) -> Option<CanvasPromptReference> {
    let popup_id = editor_id.with("canvas_mentions");
    let previous = ui.data_mut(|d| d.get_temp::<Suggestions>(popup_id));
    let focused = ui.memory(|m| m.has_focus(editor_id));
    let (accept, escape, down, up) = suggestion_keys(ui, previous.is_some() && focused);
    let mut output = interface::text_area(text)
        .id(editor_id)
        .desired_rows(12)
        .desired_width(f32::INFINITY)
        .show(ui);
    let over = previous.as_ref().is_some_and(|p| {
        ui.ctx()
            .pointer_hover_pos()
            .is_some_and(|pos| p.rect.contains(pos))
    });
    let query = suggestion_cursor(&output).and_then(|cursor| query(text, cursor));
    if escape || !(output.response.has_focus() || over) || query.is_none() {
        if escape {
            output.response.surrender_focus();
        }
        ui.data_mut(|d| d.remove::<Suggestions>(popup_id));
        return None;
    }
    let (range, search) = query.unwrap();
    let mut matching: Vec<_> = choices
        .iter()
        .map(|choice| (choice, false))
        .chain(concepts.iter().map(|choice| (choice, true)))
        .filter(|((_, name, alias), _)| {
            alias.to_lowercase().contains(&search) || name.to_lowercase().contains(&search)
        })
        .collect();
    matching.sort_by_key(|((_, _, alias), _)| (!alias.eq_ignore_ascii_case(&search), !alias.to_lowercase().starts_with(&search)));
    let count = matching.len();
    let mut selected = previous
        .filter(|p| p.search == search)
        .map_or(0, |p| p.selected)
        .min(count.saturating_sub(1));
    if down && count > 0 {
        selected = (selected + 1) % count;
    }
    if up && count > 0 {
        selected = (selected + count - 1) % count;
    }
    let (area, frame, width, height) = suggestion_area(ui, popup_id, &output);
    let mut picked = None;
    let panel = area.show(ui.ctx(), |ui| {
        frame.show(ui, |ui| {
            ui.set_width(width);
            if count == 0 {
                ui.weak("No matching canvas references. Choose a Studio image on the concept to make it available here.");
                return;
            }
            ui.small("Attach canvas reference");
            egui::ScrollArea::vertical()
                .max_height(height)
                .show(ui, |ui| {
                    for (index, ((id, name, alias), is_concept)) in matching.into_iter().enumerate() {
                        let label = if is_concept { format!("@{alias} / {name} / Add to canvas") } else { format!("@{alias} / {name}") };
                        let row =
                            ui.selectable_label(index == selected, label);
                        if index == selected && (up || down) {
                            row.scroll_to_me(Some(egui::Align::Center));
                        }
                        if row.clicked() || (accept && index == selected) {
                            picked = Some((id, alias, is_concept));
                        }
                    }
                });
        })
    });
    ui.data_mut(|d| {
        d.insert_temp(
            popup_id,
            Suggestions {
                rect: panel.response.rect,
                selected,
                search,
            },
        )
    });
    let (id, alias, is_concept) = picked?;
    ui.data_mut(|d| d.remove::<Suggestions>(popup_id));
    if is_concept {
        return Some(CanvasPromptReference::Concept { id: id.clone(), range });
    }
    let cursor = insert_mention(text, range, alias);
    output
        .state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(cursor),
        )));
    output.state.store(ui.ctx(), editor_id);
    output.response.request_focus();
    Some(CanvasPromptReference::Card(id.clone()))
}

impl App {
    pub(super) fn concept_prompt_editor(
        &mut self,
        ui: &mut egui::Ui,
        text: &mut String,
        shot: Option<&str>,
        editor_id: egui::Id,
    ) {
        let popup_id = editor_id.with("concept_suggestions");
        let previous = ui
            .ctx()
            .data_mut(|data| data.get_temp::<Suggestions>(popup_id));
        let focused =
            !self.ui.settings_open && ui.ctx().memory(|memory| memory.has_focus(editor_id));
        let (accept, escape, move_down, move_up) =
            suggestion_keys(ui, previous.is_some() && focused);
        let mut output = highlighted_prompt_editor(ui, self.p(), text, editor_id);
        // Keep the choices alive between pointer press and release, when the editor loses focus.
        let over_suggestions = previous.as_ref().is_some_and(|state| {
            ui.ctx()
                .pointer_hover_pos()
                .is_some_and(|point| state.rect.contains(point))
        });
        if self.ui.settings_open || escape || !(output.response.has_focus() || over_suggestions) {
            if escape {
                output.response.surrender_focus();
            }
            ui.ctx()
                .data_mut(|data| data.remove::<Suggestions>(popup_id));
            return;
        }
        let cursor = suggestion_cursor(&output);
        let Some((range, search)) = cursor.and_then(|cursor| query(text, cursor)) else {
            ui.ctx()
                .data_mut(|data| data.remove::<Suggestions>(popup_id));
            return;
        };
        let mut concepts: Vec<_> = self
            .p()
            .nodes
            .iter()
            .filter(|n| {
                n.concept_kind.is_some()
                    && (concept_handle(n).to_ascii_lowercase().contains(&search)
                        || n.title.to_ascii_lowercase().contains(&search)
                        || self.p().concept_audio_assets(n).is_ok_and(|assets| {
                            assets.iter().any(|asset| {
                                asset.name.to_ascii_lowercase().contains(&search)
                                    || n.audio_assets
                                        .iter()
                                        .any(|variant| variant.alias.contains(&search))
                            })
                        }))
            })
            .cloned()
            .collect();
        concepts.reverse();
        concepts.sort_by_key(|node| {
            let handle = concept_handle(node).to_ascii_lowercase();
            (handle != search, !(handle.starts_with(&search) || node.title.to_ascii_lowercase().starts_with(&search)))
        });
        concepts.truncate(8);
        let mut picked = None;
        let mut row = 0usize;
        let count = concepts
            .iter()
            .map(|n| {
                self.p()
                    .reference_assets_for_node(&n.id)
                    .map_or(0, |images| images.len())
                    + self
                        .p()
                        .concept_audio_assets(n)
                        .map_or(0, |audio| audio.len())
            })
            .sum::<usize>();
        let mut selected = previous
            .as_ref()
            .filter(|state| state.search == search)
            .map_or(0, |state| state.selected)
            .min(count.saturating_sub(1));
        if count > 0 && move_down {
            selected = (selected + 1) % count;
        }
        if count > 0 && move_up {
            selected = (selected + count - 1) % count;
        }
        // A foreground area escapes any ScrollArea clipping the prompt editor.
        let ctx = ui.ctx().clone();
        let (area, frame, inner_width, list_height) =
            suggestion_area(ui, popup_id, &output);
        let panel = area
            .show(&ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_min_width(inner_width);
                    ui.set_max_width(inner_width);
                    if concepts.is_empty() {
                        ui.label(
                            RichText::new("No matching concepts. Create one in Design canvas.")
                                .small(),
                        );
                        return;
                    }
                    ui.label(RichText::new("Attach concept media").small());
                    egui::ScrollArea::vertical()
                        .id_salt(editor_id.with("suggestions"))
                        .min_scrolled_height(0.)
                        .max_height(list_height)
                        .show(ui, |ui| {
                            for concept in concepts {
                                let handle = concept_handle(&concept);
                                let images: Vec<_> =
                                    match self.p().reference_assets_for_node(&concept.id) {
                                        Ok(images) => images.into_iter().cloned().collect(),
                                        Err(error) => {
                                            ui.colored_label(
                                                Color32::from_rgb(231, 166, 155),
                                                error,
                                            );
                                            vec![]
                                        }
                                    };
                                let audio = self.p().concept_audio_assets(&concept)
                                    .map(|assets| assets.into_iter().cloned().collect::<Vec<_>>())
                                    .unwrap_or_default();
                                if images.is_empty() && audio.is_empty()
                                    && ui
                                        .button(format!("@{handle} / Edit concept images"))
                                        .clicked()
                                {
                                    self.open_concept_editor(&concept.id);
                                }
                                for (i, image) in images.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let available = valid_handle(&handle)
                                            && std::path::Path::new(&image.path).is_file();
                                        let thumbnail = ui.add_enabled(
                                            available,
                                            egui::Image::from_uri(format!("file://{}", image.path))
                                                .fit_to_exact_size(Vec2::new(44., 32.))
                                                .sense(egui::Sense::click()),
                                        );
                                        let response = ui.add_enabled(
                                            available,
                                            egui::Button::new(format!(
                                                "@{handle} / {} / Variant {}",
                                                concept.title,
                                                i + 1
                                            ))
                                            .wrap()
                                            .selected(row == selected),
                                        );
                                        if available
                                            && (thumbnail.clicked()
                                                || response.clicked()
                                                || (accept && row == selected))
                                        {
                                            picked = Some((concept.clone(), image.id.clone(), handle.clone(), Kind::Image));
                                        }
                                        if row == selected && (move_down || move_up) {
                                            response.scroll_to_me(Some(egui::Align::Center));
                                        }
                                        if !available {
                                            response.on_hover_text("Choose a valid lowercase handle and import this image in the concept panel.");
                                        }
                                        row += 1;
                                    });
                                }
                                for asset in audio {
                                    let Some(variant) = concept.audio_assets.iter().find(|variant| variant.asset_id == asset.id) else { continue };
                                    let alias = variant.alias.clone();
                                    let available = self.p().concept_audio_reference(&alias).is_ok()
                                        && std::path::Path::new(&asset.path).is_file();
                                    let response = ui.add_enabled(available,
                                        egui::Button::new(format!("{} / {} / Audio", concept.title, asset.name))
                                            .wrap().selected(row == selected));
                                    if available && (response.clicked() || (accept && row == selected)) {
                                        picked = Some((concept.clone(), asset.id, alias, Kind::Audio));
                                    }
                                    if row == selected && (move_down || move_up) {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    row += 1;
                                }
                            }
                        });
                });
            });
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                popup_id,
                Suggestions {
                    rect: panel.response.rect,
                    selected,
                    search,
                },
            )
        });
        if let Some((concept, asset, alias, kind)) = picked {
            if kind == Kind::Image {
                if let Some(shot) = shot {
                    self.checkpoint();
                    if let Err(error) = self.pm().bind_concept_variant(&concept.id, shot, &asset) {
                        self.notice = error;
                        return;
                    }
                } else {
                    self.generation_variants.insert(concept.id.clone(), asset);
                }
            }
            let cursor = insert_mention(text, range, &alias);
            output
                .state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(cursor),
                )));
            output.state.store(ui.ctx(), output.response.id);
            output.response.request_focus();
            ui.ctx()
                .data_mut(|data| data.remove::<Suggestions>(popup_id));
        }
    }

    pub(super) fn shot_concept_inputs(&mut self, ui: &mut egui::Ui, index: usize) {
        let shot = self.p().shots[index].id.clone();
        let concepts: Vec<_> = self
            .p()
            .concepts_for_shot(&shot)
            .into_iter()
            .cloned()
            .collect();
        ui.add_space(8.);
        ui.strong(format!("Concepts · {}", concepts.len()));
        for concept in concepts {
            let resolved = self.p().selected_concept_variant(&concept.id, Some(&shot));
            let error = resolved.as_ref().err().cloned();
            let current = resolved.ok().flatten().cloned();
            ui.horizontal_wrapped(|ui| {
                if let Some(image) = &current {
                    interface::reference_preview(ui, &image.path, Vec2::new(84., 56.));
                }
                if interface::control_chip(ui, &format!("@{}", concept_handle(&concept)), false)
                    .on_hover_text("Open the concept editor")
                    .clicked()
                {
                    self.open_concept_editor(&concept.id);
                }
                ui.menu_button("Variant", |ui| {
                    let images: Vec<_> = self
                        .p()
                        .reference_assets_for_node(&concept.id)
                        .unwrap_or_default()
                        .into_iter()
                        .cloned()
                        .collect();
                    for (position, image) in images.iter().enumerate() {
                        if ui
                            .selectable_label(
                                current.as_ref().is_some_and(|a| a.id == image.id),
                                format!("{} / {}", position + 1, image.name),
                            )
                            .clicked()
                        {
                            self.checkpoint();
                            if let Err(error) =
                                self.pm()
                                    .bind_concept_variant(&concept.id, &shot, &image.id)
                            {
                                self.notice = error;
                            }
                            ui.close_menu();
                        }
                    }
                    if ui.button("Remove from shot").clicked() {
                        self.checkpoint();
                        if let Some(target) = self
                            .p()
                            .nodes
                            .iter()
                            .find(|n| n.shot_id.as_deref() == Some(&shot))
                            .map(|n| n.id.clone())
                        {
                            self.pm().disconnect(&concept.id, &target);
                        }
                        if let Some(shot) = self.pm().shots.iter_mut().find(|s| s.id == shot) {
                            shot.concept_variants.remove(&concept.id);
                        }
                        ui.close_menu();
                    }
                });
            });
            if current.is_none() {
                ui.colored_label(
                    Color32::from_rgb(231, 166, 155),
                    "Generate or import a concept image before using it.",
                );
            }
            if let Some(error) = error {
                ui.colored_label(Color32::from_rgb(231, 166, 155), error);
            }
        }
        ui.menu_button("Attach concept", |ui| {
            for concept in self
                .p()
                .nodes
                .iter()
                .filter(|n| n.concept_kind.is_some())
                .cloned()
                .collect::<Vec<_>>()
            {
                if ui.button(&concept.title).clicked() {
                    self.checkpoint();
                    if let Err(error) = self.pm().bind_concept(&concept.id, &shot) {
                        self.notice = error;
                    }
                    ui.close_menu();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AutocompleteFixture {
        _directory: tempfile::TempDir,
        app: App,
        ctx: egui::Context,
        editor: egui::Id,
        text: String,
        shot: String,
        concept: String,
        images: Vec<String>,
    }

    impl AutocompleteFixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let (tx, rx) = ui_channel::channel(&ctx);
            let mut w = Workspace::default();
            let project = &mut w.projects[0];
            let mut concept = String::new();
            let mut images = vec![];
            for (handle, title, variants) in [
                ("erik-mecklenburg", "Erik Mecklenburg", 1),
                ("klaus-age-14", "Klaus age 14", 2),
            ] {
                let id = project.add_concept(ConceptKind::Character);
                let mut image_ids = vec![];
                for index in 0..variants {
                    let image = model::id();
                    let path = directory.path().join(format!("{image}.png"));
                    std::fs::write(&path, b"fixture").unwrap();
                    project.assets.push(Asset {
                        id: image.clone(),
                        name: format!("{title} {index}"),
                        path: path.to_string_lossy().into(),
                        kind: Kind::Image,
                        ..Default::default()
                    });
                    image_ids.push(image);
                }
                let node = project.nodes.iter_mut().find(|n| n.id == id).unwrap();
                node.reference_name = handle.into();
                node.title = title.into();
                node.reference_assets = image_ids.clone();
                if handle.starts_with("klaus") {
                    concept = id;
                    images = image_ids;
                }
            }
            let shot = model::id();
            project.shots.push(Shot {
                id: shot.clone(),
                ..Default::default()
            });
            let app = App {
                #[cfg(target_os = "linux")]
                wayland_pinch: None,
                chat: Default::default(),
                store: store::Store::open(std::path::Path::new(":memory:")).unwrap(),
                w,
                root: directory.path().into(),
                page: Page::Storyboard,
                ui: Default::default(),
                design: Default::default(),
                preview: Default::default(),
                selected: None,
                selected_shot: Some(shot.clone()),
                selected_scene: None,
                collection: String::new(),
                prompt_category: String::new(),
                generation_shot: None,
                generation_node: None,
                aspect_ratio: "16:9".into(),
                resolution: "1MP".into(),
                selected_edge: None,
                show_inspector: None,
                show_outline: None,
                asset_filter: None,
                pan: Vec2::ZERO,
                zoom: 1.,
                session: 0,
                kind: Kind::Image,
                prompt: String::new(),
                camera: String::new(),
                lyrics: String::new(),
                model: "flux-3-1-image".into(),
                size: String::new(),
                seconds: 5,
                studio_options: None,
                reference: None,
                token: String::new(),
                notice: String::new(),
                models: vec![],
                runtime: app_runtime::BackgroundRuntime::new().unwrap(),
                tx,
                rx,
                busy: HashSet::new(),
                auto_downloads: HashSet::new(),
                anchor_asset_id: None,
                last_poll: Instant::now(),
                last_save: Instant::now(),
                last_doc: String::new(),
                undo: vec![],
                redo: vec![],
                confirm: false,
                prepared: None,
                preparing: None,
                generation_variants: Default::default(),
                link_from: None,
                search: String::new(),
                play: false,
                playhead: 0.,
                sequence_scope: String::new(),
                sequence_seek: false,
                sequence_editor: Default::default(),
                last_frame: Instant::now(),
                control_generations: Default::default(),
                control_boundaries: Default::default(),
                controller: None,
                file_task: None,
                concept_audio: Default::default(),
            };
            let editor = egui::Id::new("clipped-mention-editor");
            let mut state = egui::text_edit::TextEditState::default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(3),
                )));
            state.store(&ctx, editor);
            ctx.memory_mut(|memory| memory.request_focus(editor));
            Self {
                _directory: directory,
                app,
                ctx,
                editor,
                text: "@kl".into(),
                shot,
                concept,
                images,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, egui::Rect) {
            let mut clip = egui::Rect::NOTHING;
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(480., 360.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_width(300.);
                        ui.add_space(30.);
                        clip = egui::ScrollArea::vertical()
                            .max_height(150.)
                            .show(ui, |ui| {
                                self.app.concept_prompt_editor(
                                    ui,
                                    &mut self.text,
                                    Some(&self.shot),
                                    self.editor,
                                );
                            })
                            .inner_rect;
                    });
                },
            );
            (output, clip)
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    #[test]
    fn canvas_accepts_the_exact_provider_alias_and_source_id_by_keyboard_and_mouse() {
        for mouse in [false, true] {
            let ctx = egui::Context::default();
            let editor_id = egui::Id::new("canvas prompt input");
            let mut text = String::new();
            let mut bound = None;
            let cards = vec![
                ("ship-id".into(), "Ship".into(), "ship-ref".into()),
                ("rig-id".into(), "Rigging".into(), "ship-rig".into()),
            ];
            ctx.memory_mut(|m| m.request_focus(editor_id));
            let mut frame = |events| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 600.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if let Some(CanvasPromptReference::Card(id)) = canvas_prompt_editor(ui, &mut text, editor_id, &cards, &[])
                            {
                                bound = Some(id);
                            }
                        });
                    },
                )
            };
            let key = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![]);
            frame(vec![egui::Event::Text("@shi".into())]);
            frame(vec![]);
            let output = frame(vec![]);
            if mouse {
                let point = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::epaint::Shape::Text(t)
                            if t.galley.text().contains("@ship-rig / Rigging") =>
                        {
                            Some(t.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
                    .unwrap();
                frame(vec![egui::Event::PointerMoved(point)]);
                for pressed in [true, false] {
                    frame(vec![egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
            } else {
                frame(vec![key(egui::Key::ArrowDown)]);
                frame(vec![key(egui::Key::Enter)]);
            }
            assert_eq!(text, "@ship-rig ");
            assert_eq!(bound.as_deref(), Some("rig-id"));
        }
    }

    #[test]
    fn autocomplete_anchor_follows_the_typing_position_not_the_editor_bottom() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("test-caret");
        let mut text = "Heading\nA long line before @mar".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(780., 600.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let output = interface::text_area(&mut text).id(id)
                    .cursor_at_end(true).desired_rows(12).show(ui);
                let anchor = suggestion_anchor(&output, ui.clip_rect());
                assert!(anchor.left() > output.response.rect.left() + 80.);
                assert!(anchor.top() > output.galley_pos.y);
                assert!(anchor.bottom() < output.response.rect.bottom() - 80.);
            });
        });
    }

    #[test]
    fn autocomplete_popup_escapes_the_prompt_scroll_clip() {
        let mut fixture = AutocompleteFixture::new();
        fixture.frame(vec![]);
        let (output, parent_clip) = fixture.frame(vec![]);
        let variant = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    if text.galley.text().contains("@klaus-age-14")
                        && text.galley.text().contains("Variant 1")
                    {
                        return Some((shape.clip_rect, text.visual_bounding_rect()));
                    }
                }
                None
            })
            .expect("the first variant must be painted");
        assert!(
            variant.0.intersects(variant.1),
            "variant must be visible, not just present in accessibility state"
        );
        assert!(
            variant.0.bottom() > parent_clip.bottom(),
            "popup must escape the outer prompt scroll clip"
        );
        let popup = fixture
            .ctx
            .data_mut(|data| {
                data.get_temp::<Suggestions>(fixture.editor.with("concept_suggestions"))
            })
            .unwrap();
        assert!(
            popup.rect.contains_rect(variant.1.intersect(variant.0)),
            "pointer handling must remember the full popup"
        );
        assert!(fixture.ctx.screen_rect().contains_rect(popup.rect));
        assert!(
            fixture.app.p().shots[0].concept_variants.is_empty(),
            "opening suggestions must not choose a variant"
        );
    }

    #[test]
    fn autocomplete_keyboard_prefers_prefix_matches_and_binds_the_chosen_variant() {
        let mut fixture = AutocompleteFixture::new();
        fixture.frame(vec![]);
        fixture.frame(vec![]);
        fixture.key(egui::Key::ArrowDown);
        fixture.key(egui::Key::Enter);
        assert_eq!(fixture.text, "@klaus-age-14 ");
        assert_eq!(
            fixture.app.p().shots[0]
                .concept_variants
                .get(&fixture.concept),
            Some(&fixture.images[1])
        );
        assert!(fixture
            .ctx
            .memory(|memory| memory.has_focus(fixture.editor)));
    }

    #[test]
    fn autocomplete_popup_click_survives_focus_loss_and_binds_only_on_release() {
        let mut fixture = AutocompleteFixture::new();
        fixture.frame(vec![]);
        let (output, _) = fixture.frame(vec![]);
        let point = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    if text.galley.text().contains("@klaus-age-14")
                        && text.galley.text().contains("Variant 2")
                    {
                        return Some(text.visual_bounding_rect().center());
                    }
                }
                None
            })
            .expect("the second variant must be visible and clickable");
        fixture.frame(vec![egui::Event::PointerMoved(point)]);
        fixture.frame(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(fixture.app.p().shots[0].concept_variants.is_empty());
        assert_eq!(fixture.text, "@kl");
        fixture
            .ctx
            .memory_mut(|memory| memory.surrender_focus(fixture.editor));
        fixture.frame(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(fixture.text, "@klaus-age-14 ");
        assert_eq!(
            fixture.app.p().shots[0]
                .concept_variants
                .get(&fixture.concept),
            Some(&fixture.images[1])
        );
        assert!(fixture
            .ctx
            .memory(|memory| memory.has_focus(fixture.editor)));
        assert!(fixture
            .ctx
            .data_mut(
                |data| data.get_temp::<Suggestions>(fixture.editor.with("concept_suggestions"))
            )
            .is_none());
    }

    #[test]
    fn native_autocomplete_inserts_the_exact_audio_variant_without_binding_an_image() {
        let mut fixture = AutocompleteFixture::new();
        let concept = fixture.concept.clone();
        let mut aliases = Vec::new();
        for (index, label) in ["First Voice", "Second Voice"].into_iter().enumerate() {
            let asset_id = model::id();
            let alias = format!("aud-{:028}", index + 1);
            let path = fixture._directory.path().join(format!("{asset_id}.mp3"));
            std::fs::write(&path, b"UI fixture").unwrap();
            let project = fixture.app.pm();
            project.assets.push(Asset {
                id: asset_id.clone(),
                name: label.into(),
                path: path.to_string_lossy().into(),
                kind: Kind::Audio,
                ..Default::default()
            });
            let node = project.nodes.iter_mut().find(|n| n.id == concept).unwrap();
            node.asset = None;
            node.reference_assets.clear();
            node.audio_assets.push(concept_audio::Variant {
                asset_id,
                alias: alias.clone(),
            });
            aliases.push(alias);
        }
        fixture.frame(vec![]);
        let (output, _) = fixture.frame(vec![]);
        assert!(output.shapes.iter().any(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => text.galley.text().contains("Second Voice"),
            _ => false,
        }));
        fixture.key(egui::Key::ArrowDown);
        fixture.key(egui::Key::Enter);
        assert_eq!(fixture.text, format!("@{} ", aliases[1]));
        assert!(fixture.app.p().shots[0].concept_variants.is_empty());
    }

    #[test]
    fn image_mentions_expand_in_actual_attachment_order_and_keep_authored_input() {
        let authored = "@young-klaus carries the @tray past @room. mail@room";
        assert_eq!(image_prompt(authored,&["room","young-klaus","tray"]),"the young klaus from image 2 carries the tray from image 3 past the room from image 1. mail@room");
        assert_eq!(
            authored,
            "@young-klaus carries the @tray past @room. mail@room"
        );
    }

    #[test]
    fn highlighting_preserves_unicode_and_wraps_without_tagging_email_or_valid_prefixes() {
        let mut project = Project::new("highlighting");
        let concept = project.add_concept(ConceptKind::Character);
        project
            .nodes
            .iter_mut()
            .find(|n| n.id == concept)
            .unwrap()
            .reference_name = "klaus".into();
        let text = "Caf\u{e9} \u{738b} @klaus,\nmail@klaus @missing @klaus\u{e9}";
        let font = egui::FontId::proportional(14.);
        let job = prompt_layout(&project, text, font.clone(), Color32::WHITE, 110.);
        assert_eq!(job.text, text);
        assert_eq!(job.wrap.max_width, 110.);
        assert!(job.break_on_newline);
        let tags: Vec<_> = job
            .sections
            .iter()
            .filter(|s| s.format.background != Color32::TRANSPARENT)
            .collect();
        assert_eq!(
            tags.iter()
                .map(|s| &job.text[s.byte_range.clone()])
                .collect::<Vec<_>>(),
            vec!["@klaus", "@missing", "@klaus\u{e9}"]
        );
        assert_ne!(tags[0].format.color, Color32::WHITE);
        assert_ne!(tags[0].format.color, tags[1].format.color);
        assert_eq!(tags[1].format.color, tags[2].format.color);
        assert!(tags[1].format.underline.width > 0.);
        let mut offset = 0;
        for section in &job.sections {
            assert_eq!(section.byte_range.start, offset);
            assert!(text.is_char_boundary(section.byte_range.start));
            assert!(text.is_char_boundary(section.byte_range.end));
            assert_eq!(section.format.font_id, font);
            offset = section.byte_range.end;
        }
        assert_eq!(offset, text.len());
    }

    #[test]
    fn ambiguous_invalid_and_unfinished_handles_use_unresolved_highlighting() {
        let mut project = Project::new("ambiguous highlighting");
        for kind in [ConceptKind::Character, ConceptKind::Prop] {
            let concept = project.add_concept(kind);
            project
                .nodes
                .iter_mut()
                .find(|n| n.id == concept)
                .unwrap()
                .reference_name = "klaus".into();
        }
        let job = prompt_layout(
            &project,
            "@klaus @missing @Klaus @",
            egui::FontId::proportional(14.),
            Color32::WHITE,
            200.,
        );
        let tags: Vec<_> = job
            .sections
            .iter()
            .filter(|s| s.format.background != Color32::TRANSPARENT)
            .collect();
        assert_eq!(tags.len(), 4);
        assert!(tags
            .iter()
            .all(|s| s.format.color == tags[0].format.color && s.format.underline.width > 0.));
        assert!(referenced(&project, "@klaus").is_err());
    }

    #[test]
    fn autocomplete_replaces_the_whole_handle_without_corrupting_unicode_or_email() {
        let text = "Caf\u{e9} @kl-old walks";
        let (range, value) = query(text, 8).unwrap();
        assert_eq!(value, "kl");
        let mut edited = text.to_owned();
        let cursor = insert_mention(&mut edited, range, "klaus");
        assert_eq!(edited, "Caf\u{e9} @klaus walks");
        assert_eq!(cursor, 12);
        assert!(query("mail@example", 12).is_none());
        assert!(query("@klaus walks", 12).is_none());
    }

    #[test]
    fn mentions_require_exact_valid_handles_without_matching_unicode_prefixes() {
        let mut project = Project::new("mentions");
        let concept = project.add_concept(ConceptKind::Character);
        project
            .nodes
            .iter_mut()
            .find(|n| n.id == concept)
            .unwrap()
            .reference_name = "klaus".into();
        assert!(referenced(&project, "mail@klaus").unwrap().is_empty());
        assert_eq!(
            referenced(&project, "@klaus, then @klaus.").unwrap().len(),
            1
        );
        assert!(referenced(&project, "@klaus\u{e9}").is_err());
        for invalid in ["", "_klaus", "-klaus", "Klaus", "klaus.name", "klaus name"] {
            assert!(!valid_handle(invalid));
        }
        assert!(valid_handle(&"a".repeat(32)));
        assert!(!valid_handle(&"a".repeat(33)));
    }

    #[test]
    fn autocomplete_keeps_the_cursor_after_clicking_out_of_the_editor() {
        let ctx = egui::Context::default();
        let project = Project::new("highlighted editor focus");
        let editor = egui::Id::new("mention-focus");
        let mut text = "@klaus".to_string();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut output = highlighted_prompt_editor(ui, &project, &mut text, editor);
                output
                    .state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(6),
                    )));
                output.state.store(ctx, editor);
                output.response.request_focus();
            });
        });
        let mut cursor = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.memory_mut(|memory| memory.surrender_focus(editor));
            egui::CentralPanel::default().show(ctx, |ui| {
                let output = highlighted_prompt_editor(ui, &project, &mut text, editor);
                assert!(output.cursor_range.is_none());
                cursor = suggestion_cursor(&output);
            });
        });
        assert_eq!(
            cursor,
            Some(6),
            "a suggestion click must retain its original mention range"
        );
    }
}
