use serde::{Deserialize, Serialize};
use uuid::Uuid;
pub fn id() -> String {
    Uuid::new_v4().to_string()
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum Kind {
    #[default]
    Image,
    Video,
    Audio,
    Text,
}
impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Video => "VIDEO",
            Self::Audio => "AUDIO",
            Self::Text => "TEXT",
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum ConceptKind {
    Character,
    Prop,
    Location,
    Style,
    Moodboard,
}
impl ConceptKind {
    pub fn default_category_id(self) -> &'static str {
        match self {
            Self::Character => "characters",
            Self::Prop => "props",
            Self::Location => "locations",
            Self::Style => "styles",
            Self::Moodboard => "moods",
        }
    }
    pub const ALL: [Self; 5] = [
        Self::Character,
        Self::Prop,
        Self::Location,
        Self::Style,
        Self::Moodboard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Character => "Character",
            Self::Prop => "Prop",
            Self::Location => "Location",
            Self::Style => "Style",
            Self::Moodboard => "Moodboard",
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum DesignRole {
    Generator,
    References,
    Prompt,
    Style,
    Output,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum GeneratorTask {
    Image,
    CharacterSheet,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct DesignWorkflow {
    pub nodes: Vec<Node>,
    pub edges: Vec<(String, String)>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct DesignCategory {
    pub id: String,
    pub name: String,
    pub kind: ConceptKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<DesignWorkflow>,
}
impl DesignRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Generator => "Image generator",
            Self::References => "References",
            Self::Prompt => "Prompt input",
            Self::Style => "Style input",
            Self::Output => "Concept output",
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum ConceptWorkflow {
    Blank,
    Simple,
    CharacterSheet,
    CategoryDefault,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub prompt: String,
    pub x: f32,
    pub y: f32,
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept_kind: Option<ConceptKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reference_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_prompt_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bfl_library: Vec<crate::bfl::LibraryBinding>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference_consent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_role: Option<DesignRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator_task: Option<GeneratorTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_sheet_options: Option<crate::character_sheet::Options>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_variant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_position: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub concept_category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_assets: Vec<crate::concept_audio::Variant>,
}
impl Node {
    pub fn selected_image_id(&self) -> Option<&str> {
        self.selected_variant
            .as_deref()
            .or(self.asset.as_deref())
            .or_else(|| self.reference_assets.first().map(String::as_str))
    }
    pub fn reference_asset_ids(&self) -> Vec<&str> {
        let mut ids = Vec::new();
        for id in self.asset.iter().chain(&self.reference_assets) {
            if !ids.contains(&id.as_str()) {
                ids.push(id.as_str());
            }
        }
        ids
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub session: String,
    #[serde(default)]
    pub remote_asset_id: Option<String>,
    #[serde(default)]
    pub backend: Backend,
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_info: Option<crate::continuity::VideoInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_provenance: Option<crate::continuity::FrameProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_generation: Option<crate::elevenlabs::Metadata>,
}
impl Asset {
    pub fn preview_path(&self) -> Option<std::path::PathBuf> {
        let path = std::path::PathBuf::from(&self.path);
        match self.kind {
            Kind::Image => Some(path),
            Kind::Video => {
                let preview = path.with_extension("preview.jpg");
                preview.is_file().then_some(preview)
            }
            _ => None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Shot {
    pub id: String,
    pub scene: String,
    pub title: String,
    pub description: String,
    pub duration: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub camera: String,
    /// An editorial picture gap, not unrendered or missing footage.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub black_gap: bool,
    pub asset: Option<String>,
    #[serde(default)]
    pub prompt_ids: Vec<String>,
    #[serde(default)]
    pub generation: Generation,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub source_status: String,
    #[serde(default)]
    pub anchor_prompt: String,
    #[serde(default)]
    pub anchor_asset: Option<String>,
    #[serde(default)]
    pub video_asset: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_image_outputs: Vec<String>,
    #[serde(default)]
    pub use_anchor: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<crate::continuity::ShotEdit>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub take_edits: std::collections::BTreeMap<String, crate::continuity::ShotEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity: Option<crate::continuity::BoundaryReference>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub concept_variants: std::collections::BTreeMap<String, String>,
}
impl Shot {
    fn carries_shot_content(&self) -> bool {
        self.asset.is_some()
            || self.anchor_asset.is_some()
            || self.video_asset.is_some()
            || !self.output_assets.is_empty()
            || !self.prompt_ids.is_empty()
            || self.use_anchor
            || self.edit.is_some()
            || !self.take_edits.is_empty()
            || self.continuity.is_some()
            || !self.concept_variants.is_empty()
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Scene {
    pub id: String,
    pub title: String,
    pub collection: String,
    pub description: String,
    #[serde(default)]
    pub location_ids: Vec<String>,
    /// Untimed editorial references. Never included in generation implicitly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<crate::scene_locator::SceneLocator>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Generation {
    pub model: String,
    pub aspect_ratio: String,
    pub resolution: String,
    pub seconds: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_options: Option<StudioOptions>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_upsampling: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate_audio: Option<bool>,
}
impl Default for Generation {
    fn default() -> Self {
        Self {
            model: "flux-3-omni".into(),
            aspect_ratio: "16:9".into(),
            resolution: "hd".into(),
            seconds: 5,
            studio_options: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PromptRecord {
    pub id: String,
    pub title: String,
    pub category: String,
    pub kind: Kind,
    pub text: String,
    pub sources: Vec<String>,
    pub needs_references: bool,
    pub generation: Generation,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Default, Debug)]
pub enum Backend {
    #[default]
    Easel,
    BflStudio,
}
impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Easel => "Easel",
            Self::BflStudio => "BFL Studio MCP",
        }
    }
    pub fn default_model(self, kind: &Kind) -> &'static str {
        match (self, kind) {
            (Self::BflStudio, Kind::Image) => "flux-3-1-image",
            (Self::BflStudio, Kind::Video) => "flux-3-omni",
            (_, Kind::Image) => "qwen-image-2.1",
            (_, Kind::Video) => "ltx-2.5",
            _ => "suno",
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Job {
    pub id: String,
    pub kind: Kind,
    pub status: String,
    pub prompt: String,
    pub session: String,
    pub node: Option<String>,
    pub downloaded: bool,
    pub detail: String,
    pub base: String,
    #[serde(default)]
    pub backend: Backend,
    #[serde(default)]
    pub submission_id: String,
    #[serde(default)]
    pub shot: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub download_error: String,
    #[serde(default)]
    pub anchor_asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_snapshot: Option<crate::inputs::CompiledInputs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_sheet: Option<crate::character_sheet::Options>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<Box<crate::control_mcp::McpJob>>,
}
impl Job {
    pub fn status_label(&self) -> &str {
        if self.status == "awaiting_agent" {
            if self.mcp.as_ref().is_some_and(|m| m.desktop) { "Confirmed for Studio" } else { "Waiting for MCP agent" }
        } else if self.backend == Backend::BflStudio
            && self.status == "completed"
            && !self.downloaded
        {
            "Waiting for MCP media import"
        } else {
            &self.status
        }
    }
    pub fn ready_for_studio_import(&self) -> bool {
        self.status == "completed" && !self.downloaded && self.mcp.as_ref().and_then(|m| m.receipt.as_ref())
            .is_some_and(|r| r.state == "completed" && r.request_id.is_some() && !r.output_ids.is_empty())
    }
    pub fn reserves_target(&self) -> bool {
        self.detached_reason.is_none()
            && (!self.terminal()
                || self.status == "submission_unknown"
                || (self.status == "completed" && !self.downloaded && !self.ready_for_studio_import()))
    }
    pub fn terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            "completed" | "failed" | "cancelled" | "submission_unknown" | "expired" | "not_found"
        )
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<(String, String)>,
    pub assets: Vec<Asset>,
    pub shots: Vec<Shot>,
    pub sessions: Vec<String>,
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub prompts: Vec<PromptRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub design_categories: Vec<DesignCategory>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub story_links: Vec<crate::storyworld::StoryLink>,
    #[serde(default, skip_serializing_if = "crate::story_canvas::StoryCanvas::is_empty")]
    pub story_canvas: crate::story_canvas::StoryCanvas,
    #[serde(default, skip_serializing_if = "crate::board_library::BoardLibrary::is_empty")]
    pub board_library: crate::board_library::BoardLibrary,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub scene_revisions: std::collections::BTreeMap<String, Vec<crate::storyworld::SceneRevision>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edit_audio: Vec<crate::sequence::AudioPlacement>,
}
impl Project {
    pub fn new(name: &str) -> Self {
        Self {
            id: id(),
            name: name.into(),
            notes: String::new(),
            nodes: vec![],
            edges: vec![],
            assets: vec![],
            shots: vec![],
            sessions: vec!["Session 1".into()],
            jobs: vec![],
            scenes: vec![],
            prompts: vec![],
            design_categories: vec![],
            story_links: vec![],
            story_canvas: Default::default(),
            board_library: Default::default(),
            scene_revisions: Default::default(),
            edit_audio: Vec::new(),
        }
    }
    pub fn normalize_scenes(&mut self) {
        if !self.scenes.is_empty() {
            return;
        }
        for shot in &mut self.shots {
            let title = if shot.scene.is_empty() {
                "Scene 1"
            } else {
                &shot.scene
            };
            let key = if let Some(scene) = self.scenes.iter().find(|s| s.title == title) {
                scene.id.clone()
            } else {
                let scene = Scene {
                    id: id(),
                    title: title.into(),
                    collection: "Storyboard".into(),
                    ..Default::default()
                };
                let key = scene.id.clone();
                self.scenes.push(scene);
                key
            };
            shot.scene = key;
        }
    }
    /// The old Klaus bridge wrote an assetless synthetic "Black" shot for a
    /// null source span. Migrate only the documented conform footprint, never
    /// assume a file, a shot name, or dark pixels mean intentional empty time.
    pub fn normalize_black_gaps(&mut self) {
        // Stable UUIDv5 used by selected-cut/replay.py. It survives project
        // renames and review-note edits but never appears in ordinary projects.
        const KLAUS_CONFORM_SCENE: &str = "7cc23d09-401e-53c1-b8d9-0e9ae860710e";
        if !self
            .scenes
            .iter()
            .any(|scene| scene.id == KLAUS_CONFORM_SCENE)
        {
            return;
        }
        for shot in &mut self.shots {
            let null_source_id = shot.unit.parse::<u64>().ok().and_then(|unit| {
                use sha1::{Digest, Sha1};
                let zero_based = unit.checked_sub(1)?;
                let mut hash = Sha1::new();
                hash.update(Uuid::NAMESPACE_URL.as_bytes());
                hash.update(format!("urn:klaus:selected-cut:conform/{zero_based}/None"));
                let bytes: [u8; 16] = hash.finalize()[..16].try_into().ok()?;
                Some(uuid::Builder::from_sha1_bytes(bytes).into_uuid())
            });
            if shot.black_gap
                || shot.title != "Black"
                || shot.description != "Black"
                || !matches!(shot.anchor_prompt.as_str(), "" | "Black")
                || shot.carries_shot_content()
                || shot.scene != KLAUS_CONFORM_SCENE
                || Uuid::parse_str(&shot.id)
                    .ok()
                    .zip(null_source_id)
                    .is_none_or(|(actual, synthetic)| actual != synthetic)
                || self
                    .jobs
                    .iter()
                    .any(|job| job.shot.as_deref() == Some(&shot.id))
                || self
                    .nodes
                    .iter()
                    .any(|node| node.shot_id.as_deref() == Some(&shot.id))
            {
                continue;
            }
            let frames = shot
                .source_status
                .strip_prefix("FilmCraft frames ")
                .and_then(|value| value.strip_suffix(" (exclusive)"))
                .and_then(|value| value.split_once(" to "))
                .and_then(|(start, end)| end.parse::<u64>().ok()?.checked_sub(start.parse().ok()?));
            if frames.is_some_and(|frames| {
                frames > 0
                    && (frames as f64 / crate::sequence::FPS - f64::from(shot.duration)).abs()
                        < 0.0001
            }) {
                shot.black_gap = true;
                shot.anchor_prompt.clear();
            }
        }
    }

    pub fn scene_title(&self, key: &str) -> &str {
        self.scenes
            .iter()
            .find(|s| s.id == key)
            .map(|s| s.title.as_str())
            .unwrap_or("Unassigned scene")
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        self.board_library.validate().map_err(anyhow::Error::msg)?;
        use std::collections::HashSet;
        let scenes: HashSet<_> = self.scenes.iter().map(|s| s.id.as_str()).collect();
        let prompts: HashSet<_> = self.prompts.iter().map(|p| p.id.as_str()).collect();
        let shots: HashSet<_> = self.shots.iter().map(|s| s.id.as_str()).collect();
        if scenes.len() != self.scenes.len()
            || prompts.len() != self.prompts.len()
            || shots.len() != self.shots.len()
        {
            anyhow::bail!("Duplicate scene, shot or prompt IDs");
        }
        for s in &self.shots {
            if s.camera.chars().count() > 500 {
                anyhow::bail!("Shot {} camera direction exceeds 500 characters", s.title);
            }
            if !scenes.contains(s.scene.as_str()) {
                anyhow::bail!("Shot {} has an unknown scene", s.title);
            }
            if !s.duration.is_finite() || s.duration <= 0. {
                anyhow::bail!("Shot {} has invalid duration", s.title);
            }
            if s.black_gap
                && (crate::sequence::frames(f64::from(s.duration)) == 0
                    || s.carries_shot_content()
                    || !s.anchor_prompt.is_empty()
                    || !s.camera.is_empty()
                    || self
                        .nodes
                        .iter()
                        .any(|node| node.shot_id.as_deref() == Some(&s.id))
                    || self
                        .jobs
                        .iter()
                        .any(|job| job.shot.as_deref() == Some(&s.id)))
            {
                anyhow::bail!(
                    "Black gap {} must be a timed span without shot content",
                    s.title
                );
            }
            if s.prompt_ids.iter().any(|p| !prompts.contains(p.as_str())) {
                anyhow::bail!("Shot {} has missing prompt history", s.title);
            }
            if s.output_assets.iter().any(|id| {
                !self
                    .assets
                    .iter()
                    .any(|asset| &asset.id == id && matches!(asset.kind, Kind::Image | Kind::Video))
            }) {
                anyhow::bail!("Shot {} has missing or invalid output history", s.title);
            }
        }
        for scene in &self.scenes {
            if scene
                .location_ids
                .iter()
                .any(|p| !prompts.contains(p.as_str()))
            {
                anyhow::bail!("Scene {} has an unknown location prompt", scene.title);
            }
        }
        crate::sequence::validate_audio(self)?;
        self.validate_storyworld().map_err(anyhow::Error::msg)?;
        self.validate_canvas().map_err(anyhow::Error::msg)?;
        crate::continuity::validate_project(self)?;
        Ok(())
    }
    pub fn add_node(&mut self, kind: Kind) -> String {
        let key = id();
        let n = self.nodes.len();
        self.nodes.push(Node {
            id: key.clone(),
            title: format!("{} {}", kind.label(), n + 1),
            kind,
            prompt: String::new(),
            x: 40. + (n % 3) as f32 * 270.,
            y: 40. + (n / 3) as f32 * 220.,
            asset: None,
            concept_kind: None,
            reference_assets: vec![],
            reference_name: String::new(),
            source_prompt_ids: Vec::new(),
            bfl_library: Vec::new(),
            reference_consent: false,
            shot_id: None,
            graph_scope: None,
            design_role: None,
            generator_task: None,
            character_sheet_options: None,
            selected_variant: None,
            audio_assets: Vec::new(),
            graph_position: None,
            concept_category: String::new(),
        });
        key
    }
    pub fn add_concept(&mut self, kind: ConceptKind) -> String {
        let global_index = self
            .nodes
            .iter()
            .filter(|node| node.graph_scope.is_none())
            .count();
        let number = self
            .nodes
            .iter()
            .filter(|n| n.concept_kind == Some(kind))
            .count()
            + 1;
        let key = self.add_node(Kind::Image);
        let node = self.nodes.last_mut().unwrap();
        node.title = format!("{} {number}", kind.label());
        node.reference_name = format!("{}-{}", kind.label().to_ascii_lowercase(), &key[..8]);
        node.concept_kind = Some(kind);
        node.x = 40. + (global_index % 3) as f32 * 300.;
        node.y = 40. + (global_index / 3) as f32 * 220.;
        key
    }
    pub fn concept_categories(&self) -> Vec<DesignCategory> {
        let mut categories: Vec<_> = [
            (ConceptKind::Character, "Characters"),
            (ConceptKind::Prop, "Props"),
            (ConceptKind::Location, "Locations"),
            (ConceptKind::Style, "Styles"),
            (ConceptKind::Moodboard, "Moods"),
        ]
        .into_iter()
        .map(|(kind, name)| DesignCategory {
            id: kind.default_category_id().into(),
            name: name.into(),
            kind,
            workflow: None,
        })
        .collect();
        for category in &self.design_categories {
            if let Some(existing) = categories.iter_mut().find(|c| c.id == category.id) {
                *existing = category.clone();
            } else {
                categories.push(category.clone());
            }
        }
        categories
    }
    pub fn concept_category_id<'a>(&self, node: &'a Node) -> &'a str {
        if node.concept_category.is_empty() {
            node.concept_kind
                .map(ConceptKind::default_category_id)
                .unwrap_or("")
        } else {
            &node.concept_category
        }
    }
    pub fn concept_category_name(&self, node: &Node) -> String {
        let id = self.concept_category_id(node);
        self.concept_categories()
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name)
            .unwrap_or_else(|| {
                node.concept_kind
                    .map(|k| k.label().into())
                    .unwrap_or_default()
            })
    }
    pub fn upsert_design_category(&mut self, category: DesignCategory) -> Result<(), String> {
        if category.id.trim().is_empty() || category.name.trim().is_empty() {
            return Err("Give the category a name".into());
        }
        if self
            .concept_categories()
            .iter()
            .any(|c| c.id != category.id && c.name.eq_ignore_ascii_case(category.name.trim()))
        {
            return Err("A category already uses this name".into());
        }
        if let Some(existing) = self
            .design_categories
            .iter_mut()
            .find(|c| c.id == category.id)
        {
            *existing = category;
        } else {
            self.design_categories.push(category);
        }
        Ok(())
    }
    pub fn add_concept_in_category(&mut self, category_id: &str) -> Result<String, String> {
        let category = self
            .concept_categories()
            .into_iter()
            .find(|c| c.id == category_id)
            .ok_or("That category no longer exists")?;
        let count = self
            .nodes
            .iter()
            .filter(|n| self.concept_category_id(n) == category_id)
            .count()
            + 1;
        let key = self.add_concept(category.kind);
        let node = self.nodes.last_mut().unwrap();
        node.concept_category = category.id;
        node.title = format!("{} {count}", category.name);
        Ok(key)
    }
    pub fn save_concept_workflow(&mut self, concept_id: &str) -> Result<(), String> {
        let output = self
            .nodes
            .iter()
            .find(|n| n.id == concept_id && n.concept_kind.is_some())
            .ok_or("Choose a concept graph")?;
        let category_id = self.concept_category_id(output).to_string();
        let mut category = self
            .concept_categories()
            .into_iter()
            .find(|c| c.id == category_id)
            .ok_or("Choose a category for this concept")?;
        let mut nodes: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| n.graph_scope.as_deref() == Some(concept_id))
            .cloned()
            .collect();
        if !nodes
            .iter()
            .any(|n| n.design_role == Some(DesignRole::Generator))
            || !self.edges.iter().any(|(from, to)| {
                to == concept_id
                    && nodes
                        .iter()
                        .any(|n| &n.id == from && n.design_role == Some(DesignRole::Generator))
            })
        {
            return Err(
                "Connect an image generator to the concept output before saving this workflow"
                    .into(),
            );
        }
        let ids: std::collections::HashSet<_> = nodes.iter().map(|n| n.id.clone()).collect();
        let edges = self
            .edges
            .iter()
            .filter(|(a, b)| ids.contains(a) && (ids.contains(b) || b == concept_id))
            .map(|(a, b)| {
                (
                    a.clone(),
                    if b == concept_id {
                        "$output".into()
                    } else {
                        b.clone()
                    },
                )
            })
            .collect();
        for node in &mut nodes {
            node.graph_scope = None;
            node.selected_variant = None;
            if node.design_role == Some(DesignRole::Generator) {
                node.asset = None;
                node.reference_assets.clear();
            }
        }
        category.workflow = Some(DesignWorkflow { nodes, edges });
        self.upsert_design_category(category)
    }
    pub fn add_shot_node(&mut self, shot_id: &str) -> Result<String, String> {
        let title = self
            .shots
            .iter()
            .find(|s| s.id == shot_id && !s.black_gap)
            .ok_or_else(|| "That storyboard shot no longer exists".to_string())?
            .title
            .clone();
        if let Some(node) = self
            .nodes
            .iter()
            .find(|n| n.shot_id.as_deref() == Some(shot_id))
        {
            return Ok(node.id.clone());
        }
        let key = self.add_node(Kind::Video);
        let node = self.nodes.last_mut().unwrap();
        node.title = title;
        node.shot_id = Some(shot_id.into());
        Ok(key)
    }
    pub fn reference_assets_for_node(&self, node_id: &str) -> Result<Vec<&Asset>, String> {
        let node = self
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .ok_or_else(|| "That canvas node no longer exists".to_string())?;
        node.reference_asset_ids()
            .into_iter()
            .map(|id| {
                let asset = self.assets.iter().find(|a| a.id == id).ok_or_else(|| {
                    format!("{} has a missing reference image ({id})", node.title)
                })?;
                if asset.kind != Kind::Image
                    && (node.concept_kind.is_some()
                        || node.graph_scope.is_some()
                        || asset.kind == Kind::Text)
                {
                    return Err(format!(
                        "{} is not an image; choose an image reference",
                        asset.name
                    ));
                }
                Ok(asset)
            })
            .collect()
    }
    pub fn concepts_for_shot(&self, shot_id: &str) -> Vec<&Node> {
        if !self.shots.iter().any(|s| s.id == shot_id) {
            return vec![];
        }
        let Some(target) = self
            .nodes
            .iter()
            .find(|n| n.shot_id.as_deref() == Some(shot_id))
        else {
            return vec![];
        };
        let mut concepts = Vec::new();
        for (from, to) in &self.edges {
            if to == &target.id {
                if let Some(node) = self
                    .nodes
                    .iter()
                    .find(|n| &n.id == from && n.concept_kind.is_some() && n.shot_id.is_none())
                {
                    if !concepts.iter().any(|n: &&Node| n.id == node.id) {
                        concepts.push(node);
                    }
                }
            }
        }
        concepts
    }
    pub fn bind_concept(&mut self, concept_id: &str, shot_id: &str) -> Result<(), String> {
        let source = self
            .nodes
            .iter()
            .find(|n| n.id == concept_id)
            .ok_or_else(|| "That concept no longer exists".to_string())?;
        if source.concept_kind.is_none() || source.shot_id.is_some() {
            return Err("Choose a character, prop, location, style or moodboard".into());
        }
        self.reference_assets_for_node(concept_id)?;
        let target = self.add_shot_node(shot_id)?;
        self.connect(concept_id, &target);
        Ok(())
    }
    pub fn ensure_concept_graph(&mut self, concept_id: &str) -> Result<(), String> {
        self.create_concept_graph(concept_id, ConceptWorkflow::CategoryDefault)
    }
    pub fn create_concept_graph(
        &mut self,
        concept_id: &str,
        workflow_kind: ConceptWorkflow,
    ) -> Result<(), String> {
        let output = self
            .nodes
            .iter()
            .find(|n| n.id == concept_id && n.concept_kind.is_some() && n.graph_scope.is_none())
            .ok_or("Choose a concept output")?;
        if output.design_role == Some(DesignRole::Output) {
            return Ok(());
        }
        let kind = output.concept_kind.unwrap();
        let workflow = if workflow_kind == ConceptWorkflow::CategoryDefault {
            self.concept_categories()
                .into_iter()
                .find(|c| c.id == self.concept_category_id(output))
                .and_then(|c| c.workflow)
        } else {
            None
        };
        let existing = self
            .nodes
            .iter()
            .any(|n| n.graph_scope.as_deref() == Some(concept_id));
        let output = self.nodes.iter_mut().find(|n| n.id == concept_id).unwrap();
        output.design_role = Some(DesignRole::Output);
        output.graph_position = Some([1060., 240.]);
        if existing || workflow_kind == ConceptWorkflow::Blank {
            return Ok(());
        }
        if let Some(workflow) = workflow {
            let mut ids = std::collections::HashMap::new();
            for mut node in workflow.nodes {
                let old = node.id.clone();
                node.id = id();
                node.graph_scope = Some(concept_id.into());
                ids.insert(old, node.id.clone());
                self.nodes.push(node);
            }
            for (from, to) in workflow.edges {
                if let Some(from) = ids.get(&from) {
                    let target = if to == "$output" {
                        Some(concept_id.to_string())
                    } else {
                        ids.get(&to).cloned()
                    };
                    if let Some(to) = target {
                        self.connect(from, &to);
                    }
                }
            }
            return Ok(());
        }
        let references = self.add_design_node(concept_id, DesignRole::References, "References")?;
        let style = self.add_design_node(concept_id, DesignRole::Style, "Style")?;
        let prompt = self.add_design_node(concept_id, DesignRole::Prompt, "Prompt")?;
        for (id, y) in [(&references, 20.), (&style, 240.), (&prompt, 460.)] {
            let n = self.nodes.iter_mut().find(|n| &n.id == id).unwrap();
            n.x = 40.;
            n.y = y;
        }
        let sheet_workflow =
            kind == ConceptKind::Character && workflow_kind != ConceptWorkflow::Simple;
        let stages: Vec<(&str, &str)> = if sheet_workflow {
            vec![("Character","Create a character reference using the connected appearance and visual direction."),
                 ("Clothes","Create an outfit reference on a neutral background, using the connected visual direction."),
                 ("Accessories","Create a clear accessory reference using the connected visual direction.")]
        } else {
            vec![(kind.label(),"Create a clear concept reference using the connected references and visual direction.")]
        };
        let mut generators = Vec::new();
        for (i, (title, instruction)) in stages.into_iter().enumerate() {
            let key = self.add_design_node(concept_id, DesignRole::Generator, title)?;
            let node = self.nodes.iter_mut().find(|n| n.id == key).unwrap();
            node.x = 370.;
            node.y = 20. + i as f32 * 240.;
            node.prompt = instruction.into();
            self.connect(&references, &key);
            self.connect(&style, &key);
            self.connect(&prompt, &key);
            generators.push(key);
        }
        let final_stage = if sheet_workflow {
            let composed =
                self.add_design_node(concept_id, DesignRole::Generator, "Composed character")?;
            let n = self.nodes.iter_mut().find(|n| n.id == composed).unwrap();
            n.x = 710.;
            n.y = 240.;
            n.prompt = "Create one full-body character image combining the connected character, clothing and accessories. Preserve the selected identity, outfit and materials.".into();
            for key in &generators {
                self.connect(key, &composed);
            }
            let sheet =
                self.add_design_node(concept_id, DesignRole::Generator, "Character sheet")?;
            let n = self.nodes.iter_mut().find(|n| n.id == sheet).unwrap();
            n.x = 1040.;
            n.y = 240.;
            n.prompt = "Preserve the selected identity, outfit and materials.".into();
            n.generator_task = Some(GeneratorTask::CharacterSheet);
            n.character_sheet_options = Some(crate::character_sheet::Options {
                instruction: n.prompt.clone(),
                ..Default::default()
            });
            self.connect(&composed, &sheet);
            self.nodes
                .iter_mut()
                .find(|n| n.id == concept_id)
                .unwrap()
                .graph_position = Some([1370., 240.]);
            sheet
        } else {
            generators.remove(0)
        };
        self.connect(&final_stage, concept_id);
        Ok(())
    }
    pub fn add_design_node(
        &mut self,
        concept_id: &str,
        role: DesignRole,
        title: &str,
    ) -> Result<String, String> {
        if role == DesignRole::Output
            || !self
                .nodes
                .iter()
                .any(|n| n.id == concept_id && n.concept_kind.is_some() && n.graph_scope.is_none())
        {
            return Err("Choose a concept graph before adding an input or generator".into());
        }
        let count = self
            .nodes
            .iter()
            .filter(|n| n.graph_scope.as_deref() == Some(concept_id))
            .count();
        let key = self.add_node(if role == DesignRole::Prompt {
            Kind::Text
        } else {
            Kind::Image
        });
        let n = self.nodes.last_mut().unwrap();
        n.title = title.into();
        n.graph_scope = Some(concept_id.into());
        n.design_role = Some(role);
        n.x = 40. + (count % 3) as f32 * 330.;
        n.y = 40. + (count / 3) as f32 * 240.;
        Ok(key)
    }
    pub fn node_in_graph(&self, node: &Node, scope: Option<&str>) -> bool {
        match scope {
            Some(id) => {
                node.graph_scope.as_deref() == Some(id)
                    || (node.id == id && node.concept_kind.is_some())
                    || (node.concept_kind.is_some()
                        && node.graph_scope.is_none()
                        && self.edges.iter().any(|(from, to)| {
                            from == &node.id
                                && self
                                    .nodes
                                    .iter()
                                    .any(|n| &n.id == to && n.graph_scope.as_deref() == Some(id))
                        }))
            }
            None => node.graph_scope.is_none(),
        }
    }
    fn design_edge_allowed(&self, from: &Node, to: &Node) -> bool {
        match (from.graph_scope.as_deref(), to.graph_scope.as_deref()) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            (Some(a), None) => to.id == a && to.concept_kind.is_some(),
            (None, Some(_)) => {
                from.concept_kind.is_some() && to.design_role == Some(DesignRole::Generator)
            }
        }
    }
    fn depends_on(
        &self,
        node: &str,
        ancestor: &str,
        seen: &mut std::collections::HashSet<String>,
    ) -> bool {
        if node == ancestor {
            return true;
        }
        if !seen.insert(node.into()) {
            return false;
        }
        self.edges
            .iter()
            .filter(|(_, to)| to == node)
            .any(|(from, _)| self.depends_on(from, ancestor, seen))
    }
    pub fn upstream_reference_nodes(&self, node_id: &str) -> Result<Vec<&Node>, String> {
        fn visit(
            p: &Project,
            id: &str,
            active: &mut std::collections::HashSet<String>,
            done: &mut std::collections::HashSet<String>,
        ) -> Result<(), String> {
            if done.contains(id) {
                return Ok(());
            }
            if !active.insert(id.into()) {
                return Err("The production graph contains a dependency cycle".into());
            }
            let target = p
                .nodes
                .iter()
                .find(|n| n.id == id)
                .ok_or("A graph input is missing")?;
            for (from, _) in p.edges.iter().filter(|(_, to)| to == id) {
                let source = p
                    .nodes
                    .iter()
                    .find(|n| &n.id == from)
                    .ok_or("A graph input is missing")?;
                if !p.design_edge_allowed(source, target) {
                    return Err("A generator is wired across different concept graphs".into());
                }
                visit(p, from, active, done)?;
            }
            active.remove(id);
            done.insert(id.into());
            Ok(())
        }
        visit(
            self,
            node_id,
            &mut Default::default(),
            &mut Default::default(),
        )?;
        let mut result = Vec::new();
        for (from, _) in self.edges.iter().filter(|(_, to)| to == node_id) {
            let source = self.nodes.iter().find(|n| &n.id == from).unwrap();
            if !result.iter().any(|n: &&Node| n.id == source.id) {
                result.push(source);
            }
        }
        Ok(result)
    }
    pub fn selected_concept_variant(
        &self,
        concept_id: &str,
        shot_id: Option<&str>,
    ) -> Result<Option<&Asset>, String> {
        let concept = self
            .nodes
            .iter()
            .find(|n| n.id == concept_id && n.concept_kind.is_some())
            .ok_or("That concept no longer exists")?;
        let override_id = if let Some(shot_id) = shot_id {
            Some(
                self.shots
                    .iter()
                    .find(|s| s.id == shot_id)
                    .ok_or("That storyboard shot no longer exists")?,
            )
            .and_then(|s| s.concept_variants.get(concept_id).map(String::as_str))
        } else {
            None
        };
        let Some(id) = override_id.or_else(|| concept.selected_image_id()) else {
            return Ok(None);
        };
        if !concept.reference_asset_ids().contains(&id) {
            return Err(format!(
                "The selected variant for {} is no longer available",
                concept.title
            ));
        }
        self.assets
            .iter()
            .find(|a| a.id == id && a.kind == Kind::Image)
            .map(Some)
            .ok_or_else(|| format!("{} needs a valid selected image variant", concept.title))
    }
    pub fn bind_concept_variant(
        &mut self,
        concept_id: &str,
        shot_id: &str,
        asset_id: &str,
    ) -> Result<(), String> {
        let concept = self
            .nodes
            .iter()
            .find(|n| n.id == concept_id && n.concept_kind.is_some())
            .ok_or("Choose a concept")?;
        if !concept.reference_asset_ids().contains(&asset_id)
            || !self
                .assets
                .iter()
                .any(|a| a.id == asset_id && a.kind == Kind::Image)
        {
            return Err("Choose an existing image variant belonging to this concept".into());
        }
        self.bind_concept(concept_id, shot_id)?;
        self.shots
            .iter_mut()
            .find(|s| s.id == shot_id)
            .unwrap()
            .concept_variants
            .insert(concept_id.into(), asset_id.into());
        Ok(())
    }
    pub fn register_generator_output(
        &mut self,
        node_id: &str,
        asset_id: &str,
    ) -> Result<(), String> {
        if !self
            .assets
            .iter()
            .any(|a| a.id == asset_id && a.kind == Kind::Image)
        {
            return Err("The generator output must be an existing image asset".into());
        }
        let node = self
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.design_role == Some(DesignRole::Generator))
            .ok_or("The generator no longer exists")?;
        let scope = node.graph_scope.clone();
        let mut outputs = vec![node_id.to_string()];
        outputs.extend(
            self.edges
                .iter()
                .filter(|(from, to)| {
                    from == node_id
                        && scope.as_ref() == Some(to)
                        && self
                            .nodes
                            .iter()
                            .any(|n| &n.id == to && n.concept_kind.is_some())
                })
                .map(|(_, to)| to.clone()),
        );
        for id in outputs {
            let n = self.nodes.iter_mut().find(|n| n.id == id).unwrap();
            if n.asset.is_none() {
                n.asset = Some(asset_id.into());
            } else if !n.reference_asset_ids().contains(&asset_id) {
                n.reference_assets.push(asset_id.into());
            }
            n.selected_variant = Some(asset_id.into());
        }
        Ok(())
    }
    pub fn validate_canvas(&self) -> Result<(), String> {
        use std::collections::HashSet;
        let categories = self.concept_categories();
        let mut category_ids = HashSet::new();
        for category in &self.design_categories {
            if category.id.trim().is_empty()
                || category.name.trim().is_empty()
                || !category_ids.insert(&category.id)
            {
                return Err("Concept categories need unique IDs and nonempty names".into());
            }
            if let Some(workflow) = &category.workflow {
                let mut template = Project::new("Workflow validation");
                template.assets = self.assets.clone();
                template.add_concept(category.kind);
                template.nodes[0].id = "$output".into();
                for mut node in workflow.nodes.clone() {
                    node.graph_scope = Some("$output".into());
                    template.nodes.push(node);
                }
                template.edges = workflow.edges.clone();
                template.validate_canvas()?;
            }
        }
        let mut node_ids = HashSet::new();
        let mut graph_shots = HashSet::new();
        for node in &self.nodes {
            if !node_ids.insert(node.id.as_str()) {
                return Err("Duplicate canvas node IDs".into());
            }
            if !node.concept_category.is_empty()
                && !categories.iter().any(|c| c.id == node.concept_category)
            {
                return Err(format!("{} has an unknown concept category", node.title));
            }
            if !node.x.is_finite() || !node.y.is_finite() {
                return Err(format!("{} has an invalid canvas position", node.title));
            }
            if let Some(scope) = &node.graph_scope {
                if node.concept_kind.is_some()
                    || node.shot_id.is_some()
                    || !self.nodes.iter().any(|n| {
                        &n.id == scope && n.concept_kind.is_some() && n.graph_scope.is_none()
                    })
                {
                    return Err(format!("{} has an invalid concept graph", node.title));
                }
            }
            if node
                .graph_position
                .is_some_and(|p| !p[0].is_finite() || !p[1].is_finite())
            {
                return Err("Invalid concept output position".into());
            }
            if !node.audio_assets.is_empty() {
                self.concept_audio_assets(node)?;
            }
            if node.selected_variant.as_deref().is_some_and(|id| {
                !node.reference_asset_ids().contains(&id)
                    || !self
                        .assets
                        .iter()
                        .any(|a| a.id == id && a.kind == Kind::Image)
            }) {
                return Err(format!("{} has an invalid selected image", node.title));
            }
            if let Some(shot_id) = node.shot_id.as_deref() {
                if node.concept_kind.is_some() || !self.shots.iter().any(|s| s.id == shot_id) {
                    return Err(format!(
                        "{} points to an invalid storyboard shot",
                        node.title
                    ));
                }
                if !graph_shots.insert(shot_id) {
                    return Err("A storyboard shot can appear only once on the canvas".into());
                }
            }
            if node.concept_kind.is_some() || !node.reference_assets.is_empty() {
                self.reference_assets_for_node(&node.id)?;
            } else if node
                .asset
                .as_ref()
                .is_some_and(|id| !self.assets.iter().any(|a| &a.id == id))
            {
                return Err(format!("{} has a missing asset", node.title));
            }
        }
        if self.edges.iter().any(|(from, to)| {
            from == to || !node_ids.contains(from.as_str()) || !node_ids.contains(to.as_str())
        }) {
            return Err("A canvas connection has a missing or identical endpoint".into());
        }
        for (from, to) in &self.edges {
            let a = self.nodes.iter().find(|n| &n.id == from).unwrap();
            let b = self.nodes.iter().find(|n| &n.id == to).unwrap();
            if !self.design_edge_allowed(a, b) {
                return Err("A connection crosses incompatible concept graph scopes".into());
            }
        }
        for node in self.nodes.iter().filter(|n| n.graph_scope.is_some()) {
            self.upstream_reference_nodes(&node.id)?;
        }
        for shot in &self.shots {
            for concept in self.concepts_for_shot(&shot.id) {
                if shot.concept_variants.contains_key(&concept.id) {
                    self.selected_concept_variant(&concept.id, Some(&shot.id))?;
                }
            }
        }
        Ok(())
    }
    pub fn connect(&mut self, a: &str, b: &str) -> bool {
        if a == b
            || !self.nodes.iter().any(|n| n.id == a)
            || !self.nodes.iter().any(|n| n.id == b)
            || self.edges.iter().any(|e| e.0 == a && e.1 == b)
        {
            return false;
        }
        let from = self.nodes.iter().find(|n| n.id == a).unwrap();
        let to = self.nodes.iter().find(|n| n.id == b).unwrap();
        if !self.design_edge_allowed(from, to)
            || ((from.graph_scope.is_some() || to.graph_scope.is_some())
                && self.depends_on(a, b, &mut Default::default()))
        {
            return false;
        }
        self.edges.push((a.into(), b.into()));
        true
    }
    pub fn remove_node(&mut self, key: &str) {
        let removed: std::collections::HashSet<_> = self
            .nodes
            .iter()
            .filter(|n| n.id == key || n.graph_scope.as_deref() == Some(key))
            .map(|n| n.id.clone())
            .collect();
        let unbound: Vec<_> = self
            .edges
            .iter()
            .filter(|(a, b)| removed.contains(a) || removed.contains(b))
            .filter_map(|(a, b)| {
                self.nodes
                    .iter()
                    .find(|n| &n.id == b)
                    .and_then(|n| n.shot_id.clone())
                    .map(|shot| (a.clone(), shot))
            })
            .collect();
        for shot in &mut self.shots {
            shot.concept_variants.remove(key);
            for (concept, target) in &unbound {
                if &shot.id == target {
                    shot.concept_variants.remove(concept);
                }
            }
        }
        self.story_canvas.forget_concepts(&removed);
        self.story_links
            .retain(|e| !removed.contains(&e.from) && !removed.contains(&e.to));
        self.nodes.retain(|n| !removed.contains(&n.id));
        self.edges
            .retain(|(a, b)| !removed.contains(a) && !removed.contains(b));
    }
    pub fn disconnect(&mut self, from: &str, to: &str) -> bool {
        let before = self.edges.len();
        self.edges.retain(|(a, b)| a != from || b != to);
        if self.edges.len() != before {
            let shot = self
                .nodes
                .iter()
                .find(|n| n.id == to)
                .and_then(|n| n.shot_id.clone());
            if let Some(shot) = shot.and_then(|id| self.shots.iter_mut().find(|s| s.id == id)) {
                shot.concept_variants.remove(from);
            }
        }
        self.edges.len() != before
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub projects: Vec<Project>,
    pub active: usize,
    pub easel: String,
    #[serde(default)]
    pub backend: Backend,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            projects: vec![Project::new("Untitled film")],
            active: 0,
            easel: "https://easel.ait4x.org".into(),
            backend: Backend::Easel,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concept_creation_workflow_is_explicit_and_opening_preserves_the_choice() {
        let mut p = Project::new("test");
        let blank = p.add_concept(ConceptKind::Character);
        p.create_concept_graph(&blank, ConceptWorkflow::Blank)
            .unwrap();
        assert_eq!(
            p.nodes
                .iter()
                .filter(|n| n.graph_scope.as_deref() == Some(&blank))
                .count(),
            0
        );
        p.ensure_concept_graph(&blank).unwrap();
        assert_eq!(p.nodes.len(), 1);
        let simple = p.add_concept(ConceptKind::Character);
        p.create_concept_graph(&simple, ConceptWorkflow::Simple)
            .unwrap();
        assert_eq!(
            p.nodes
                .iter()
                .filter(|n| n.graph_scope.as_deref() == Some(&simple)
                    && n.design_role == Some(DesignRole::Generator))
                .count(),
            1
        );
        let sheet = p.add_concept(ConceptKind::Character);
        p.create_concept_graph(&sheet, ConceptWorkflow::CharacterSheet)
            .unwrap();
        assert_eq!(
            p.nodes
                .iter()
                .filter(|n| n.graph_scope.as_deref() == Some(&sheet)
                    && n.design_role == Some(DesignRole::Generator))
                .count(),
            5
        );
        assert!(p.validate_canvas().is_ok());
    }
    #[test]
    fn production_graph_metadata_survives_round_trip() {
        let value = serde_json::json!({
            "id":"generator", "title":"Character sheet", "kind":"Image", "prompt":"Keep the outfit consistent",
            "x":40., "y":80., "asset":"front", "reference_assets":["profile"],
            "graph_scope":"klaus", "design_role":"Generator", "selected_variant":"profile"
        });
        let node: Node = serde_json::from_value(value.clone()).unwrap();
        let saved = serde_json::to_value(node).unwrap();
        assert_eq!(saved["graph_scope"], value["graph_scope"]);
        assert_eq!(saved["design_role"], value["design_role"]);
        assert_eq!(saved["selected_variant"], value["selected_variant"]);
    }
    #[test]
    fn custom_categories_and_saved_workflows_reuse_structure_without_copying_generated_takes() {
        let mut p = Project::new("Custom workflows");
        let names: Vec<_> = p.concept_categories().into_iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            vec!["Characters", "Props", "Locations", "Styles", "Moods"]
        );
        p.upsert_design_category(DesignCategory {
            id: "vehicles".into(),
            name: "Vehicles".into(),
            kind: ConceptKind::Prop,
            workflow: None,
        })
        .unwrap();
        let first = p.add_concept_in_category("vehicles").unwrap();
        p.ensure_concept_graph(&first).unwrap();
        let custom = p
            .add_design_node(&first, DesignRole::Generator, "Paint finish")
            .unwrap();
        p.nodes.iter_mut().find(|n| n.id == custom).unwrap().prompt =
            "Weathered painted wood".into();
        p.assets.push(Asset {
            id: "take".into(),
            ..Default::default()
        });
        p.register_generator_output(&custom, "take").unwrap();
        p.save_concept_workflow(&first).unwrap();
        let second = p.add_concept_in_category("vehicles").unwrap();
        p.ensure_concept_graph(&second).unwrap();
        let copied = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(second.as_str()) && n.title == "Paint finish"
            })
            .unwrap();
        assert_ne!(copied.id, custom);
        assert_eq!(copied.prompt, "Weathered painted wood");
        assert!(copied.asset.is_none());
        assert!(copied.reference_assets.is_empty());
        assert_eq!(
            p.concept_category_name(p.nodes.iter().find(|n| n.id == second).unwrap()),
            "Vehicles"
        );
        let saved = serde_json::to_string(&p).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.design_categories[0].name, "Vehicles");
    }
    #[test]
    fn concept_graph_scopes_keep_global_bindings_and_open_idempotently() {
        let mut p = Project::new("Scopes");
        p.shots.push(Shot {
            id: "shot".into(),
            ..Default::default()
        });
        let character = p.add_concept(ConceptKind::Character);
        let location = p.add_concept(ConceptKind::Location);
        p.bind_concept(&character, "shot").unwrap();
        let global_before: Vec<_> = p.nodes.iter().map(|n| (n.id.clone(), n.x, n.y)).collect();
        p.ensure_concept_graph(&character).unwrap();
        p.ensure_concept_graph(&location).unwrap();
        let count = p.nodes.len();
        p.ensure_concept_graph(&character).unwrap();
        assert_eq!(p.nodes.len(), count);
        assert_eq!(p.concepts_for_shot("shot")[0].id, character);
        for (id, x, y) in global_before {
            let n = p.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!((n.x, n.y), (x, y));
        }
        let own: Vec<_> = p
            .nodes
            .iter()
            .filter(|n| p.node_in_graph(n, Some(&character)))
            .collect();
        assert!(own.iter().any(|n| n.id == character));
        assert!(own
            .iter()
            .any(|n| n.design_role == Some(DesignRole::Generator)));
        assert!(own
            .iter()
            .all(|n| n.id != location && n.graph_scope.as_deref() != Some(location.as_str())));
        assert!(p
            .nodes
            .iter()
            .filter(|n| p.node_in_graph(n, None))
            .all(|n| n.graph_scope.is_none()));
        let saved = serde_json::to_string(&p).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            loaded
                .nodes
                .iter()
                .filter(|n| loaded.node_in_graph(n, Some(&character)))
                .count(),
            own.len()
        );
    }
    #[test]
    fn variant_choice_is_one_real_image_and_shot_overrides_stay_independent() {
        let mut p = Project::new("Variants");
        p.shots = vec![
            Shot {
                id: "first".into(),
                ..Default::default()
            },
            Shot {
                id: "second".into(),
                ..Default::default()
            },
        ];
        for id in ["front", "profile"] {
            p.assets.push(Asset {
                id: id.into(),
                ..Default::default()
            });
        }
        let concept = p.add_concept(ConceptKind::Character);
        let n = p.nodes.iter_mut().find(|n| n.id == concept).unwrap();
        n.asset = Some("front".into());
        n.reference_assets = vec!["profile".into()];
        assert_eq!(
            p.selected_concept_variant(&concept, None)
                .unwrap()
                .unwrap()
                .id,
            "front"
        );
        p.bind_concept_variant(&concept, "first", "profile")
            .unwrap();
        p.bind_concept_variant(&concept, "second", "front").unwrap();
        p.nodes
            .iter_mut()
            .find(|n| n.id == concept)
            .unwrap()
            .selected_variant = Some("profile".into());
        assert_eq!(
            p.selected_concept_variant(&concept, None)
                .unwrap()
                .unwrap()
                .id,
            "profile"
        );
        assert_eq!(
            p.selected_concept_variant(&concept, Some("first"))
                .unwrap()
                .unwrap()
                .id,
            "profile"
        );
        assert_eq!(
            p.selected_concept_variant(&concept, Some("second"))
                .unwrap()
                .unwrap()
                .id,
            "front"
        );
        assert!(p
            .bind_concept_variant(&concept, "second", "missing")
            .is_err());
        assert_eq!(
            p.shots[1]
                .concept_variants
                .get(&concept)
                .map(String::as_str),
            Some("front")
        );
    }
    #[test]
    fn generator_outputs_retain_variants_and_only_publish_directly_connected_output() {
        let mut p = Project::new("Outputs");
        for id in ["old", "new", "input"] {
            p.assets.push(Asset {
                id: id.into(),
                ..Default::default()
            });
        }
        let concept = p.add_concept(ConceptKind::Character);
        p.ensure_concept_graph(&concept).unwrap();
        let sheet = p
            .edges
            .iter()
            .find_map(|(from, to)| (to == &concept).then_some(from.clone()))
            .unwrap();
        let input = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(concept.as_str())
                    && n.design_role == Some(DesignRole::Generator)
                    && n.id != sheet
            })
            .unwrap()
            .id
            .clone();
        p.register_generator_output(&input, "input").unwrap();
        assert!(p
            .selected_concept_variant(&concept, None)
            .unwrap()
            .is_none());
        p.register_generator_output(&sheet, "old").unwrap();
        p.register_generator_output(&sheet, "new").unwrap();
        let output = p.nodes.iter().find(|n| n.id == concept).unwrap();
        assert_eq!(output.reference_asset_ids(), vec!["old", "new"]);
        assert_eq!(
            p.selected_concept_variant(&concept, None)
                .unwrap()
                .unwrap()
                .id,
            "new"
        );
        assert!(p.register_generator_output(&sheet, "missing").is_err());
    }
    #[test]
    fn upstream_inputs_are_ordered_scoped_and_reject_cycles() {
        let mut p = Project::new("Inputs");
        let one = p.add_concept(ConceptKind::Character);
        let two = p.add_concept(ConceptKind::Location);
        p.ensure_concept_graph(&one).unwrap();
        p.ensure_concept_graph(&two).unwrap();
        let generator = p
            .add_design_node(&one, DesignRole::Generator, "Custom")
            .unwrap();
        let references = p
            .add_design_node(&one, DesignRole::References, "References")
            .unwrap();
        let prompt = p
            .add_design_node(&one, DesignRole::Prompt, "Prompt")
            .unwrap();
        assert!(p.connect(&references, &generator));
        assert!(p.connect(&prompt, &generator));
        assert_eq!(
            p.upstream_reference_nodes(&generator)
                .unwrap()
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            vec![references.as_str(), prompt.as_str()]
        );
        let foreign = p
            .nodes
            .iter()
            .find(|n| n.graph_scope.as_deref() == Some(two.as_str()))
            .unwrap()
            .id
            .clone();
        assert!(!p.connect(&foreign, &generator));
        assert!(!p.connect(&generator, &references));
        p.edges.push((foreign, generator.clone()));
        assert!(p.upstream_reference_nodes(&generator).is_err());
    }
    #[test]
    fn concept_metadata_survives_node_round_trip() {
        let value = serde_json::json!({
            "id": "concept-klaus", "title": "Klaus", "kind": "Image",
            "prompt": "Blue wool coat", "x": 40., "y": 80., "asset": "front",
            "concept_kind": "Character", "reference_assets": ["profile"],
            "reference_name": "klaus", "shot_id": null
        });
        let node: Node = serde_json::from_value(value.clone()).unwrap();
        let saved = serde_json::to_value(&node).unwrap();
        assert_eq!(saved["concept_kind"], value["concept_kind"]);
        assert_eq!(saved["reference_assets"], value["reference_assets"]);
        assert_eq!(saved["reference_name"], value["reference_name"]);
    }
    #[test]
    fn legacy_nodes_load_with_empty_concept_fields() {
        let value = serde_json::json!({
            "id": "legacy", "title": "Harbor", "kind": "Image",
            "prompt": "Wide harbor", "x": 40., "y": 80., "asset": "front"
        });
        let node: Node = serde_json::from_value(value).unwrap();
        assert_eq!(node.concept_kind, None);
        assert!(node.reference_assets.is_empty());
        assert!(node.reference_name.is_empty());
        assert!(node.shot_id.is_none());
        assert_eq!(node.reference_asset_ids(), vec!["front"]);
    }
    #[test]
    fn reference_order_deduplicates_primary_and_additional_images() {
        let mut p = Project::new("References");
        let key = p.add_concept(ConceptKind::Character);
        let node = p.nodes.iter_mut().find(|n| n.id == key).unwrap();
        node.asset = Some("front".into());
        node.reference_assets = vec![
            "profile".into(),
            "front".into(),
            "detail".into(),
            "profile".into(),
        ];
        assert_eq!(
            node.reference_asset_ids(),
            vec!["front", "profile", "detail"]
        );
    }
    #[test]
    fn a_concept_binds_two_shots_once_in_edge_order() {
        let mut p = Project::new("Bindings");
        p.shots = vec![
            Shot {
                id: "first".into(),
                title: "Opening".into(),
                ..Default::default()
            },
            Shot {
                id: "second".into(),
                title: "Escape".into(),
                ..Default::default()
            },
        ];
        let character = p.add_concept(ConceptKind::Character);
        let location = p.add_concept(ConceptKind::Location);
        p.bind_concept(&location, "first").unwrap();
        p.bind_concept(&character, "first").unwrap();
        p.bind_concept(&character, "first").unwrap();
        p.bind_concept(&character, "second").unwrap();
        assert_eq!(
            p.concepts_for_shot("first")
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            vec![location.as_str(), character.as_str()]
        );
        assert_eq!(
            p.concepts_for_shot("second")
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            vec![character.as_str()]
        );
        assert_eq!(
            p.nodes
                .iter()
                .filter(|n| n.shot_id.as_deref() == Some("first"))
                .count(),
            1
        );
        assert_eq!(p.edges.len(), 3);
        let saved = serde_json::to_string(&p).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            loaded.concepts_for_shot("first")[0].concept_kind,
            Some(ConceptKind::Location)
        );
    }
    #[test]
    fn disconnect_and_node_delete_remove_bindings_without_changing_shots_or_jobs() {
        let mut p = Project::new("Bindings");
        p.shots.push(Shot {
            id: "shot".into(),
            title: "Keep me".into(),
            ..Default::default()
        });
        p.jobs.push(Job {
            id: "job".into(),
            shot: Some("shot".into()),
            status: "completed".into(),
            ..Default::default()
        });
        let concept = p.add_concept(ConceptKind::Prop);
        p.bind_concept(&concept, "shot").unwrap();
        let graph_shot = p.add_shot_node("shot").unwrap();
        assert!(p.disconnect(&concept, &graph_shot));
        assert!(p.concepts_for_shot("shot").is_empty());
        p.bind_concept(&concept, "shot").unwrap();
        p.remove_node(&concept);
        assert!(p.concepts_for_shot("shot").is_empty());
        assert_eq!(p.shots[0].title, "Keep me");
        assert_eq!(p.jobs[0].status, "completed");
        assert_eq!(p.jobs[0].shot.as_deref(), Some("shot"));
    }
    #[test]
    fn invalid_bindings_preserve_the_graph() {
        let mut p = Project::new("Validation");
        p.shots.push(Shot {
            id: "shot".into(),
            ..Default::default()
        });
        let note = p.add_node(Kind::Text);
        let concept = p.add_concept(ConceptKind::Style);
        assert!(p.bind_concept(&note, "shot").is_err());
        assert!(p.bind_concept("missing", "shot").is_err());
        assert!(p.bind_concept(&concept, "missing").is_err());
        assert!(p.add_shot_node("missing").is_err());
        p.nodes
            .iter_mut()
            .find(|n| n.id == concept)
            .unwrap()
            .reference_assets
            .push("missing-image".into());
        assert!(p.bind_concept(&concept, "shot").is_err());
        assert!(p.edges.is_empty());
        assert_eq!(p.nodes.len(), 2);
    }
    #[test]
    fn concept_references_require_existing_image_assets() {
        let mut p = Project::new("Validation");
        let key = p.add_concept(ConceptKind::Moodboard);
        p.assets.push(Asset {
            id: "video".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        p.nodes.iter_mut().find(|n| n.id == key).unwrap().asset = Some("video".into());
        assert!(p.reference_assets_for_node(&key).is_err());
        p.assets.push(Asset {
            id: "front".into(),
            name: "Front".into(),
            ..Default::default()
        });
        p.nodes.iter_mut().find(|n| n.id == key).unwrap().asset = Some("front".into());
        assert_eq!(p.reference_assets_for_node(&key).unwrap()[0].id, "front");
        assert!(p.reference_assets_for_node("missing").is_err());
    }
    #[test]
    fn canvas_validation_rejects_dangling_shots_assets_and_edges() {
        let mut p = Project::new("Validation");
        p.shots.push(Shot {
            id: "shot".into(),
            ..Default::default()
        });
        let concept = p.add_concept(ConceptKind::Character);
        let graph_shot = p.add_shot_node("shot").unwrap();
        p.bind_concept(&concept, "shot").unwrap();
        assert!(p.validate_canvas().is_ok());
        p.nodes.iter_mut().find(|n| n.id == concept).unwrap().asset = Some("missing".into());
        assert!(p.validate_canvas().is_err());
        p.nodes.iter_mut().find(|n| n.id == concept).unwrap().asset = None;
        let removed = p.shots.pop().unwrap();
        assert!(p.validate_canvas().is_err());
        assert!(p.concepts_for_shot("shot").is_empty());
        p.shots.push(removed);
        let mut duplicate = p.nodes.iter().find(|n| n.id == graph_shot).unwrap().clone();
        duplicate.id = "duplicate".into();
        p.nodes.push(duplicate);
        assert!(p.validate_canvas().is_err());
        p.nodes.pop();
        p.edges.push((concept, "missing".into()));
        assert!(p.validate_canvas().is_err());
    }
    #[test]
    fn connections_are_valid_and_deleted_with_node() {
        let mut p = Project::new("p");
        let a = p.add_node(Kind::Text);
        let b = p.add_node(Kind::Image);
        assert!(!p.connect(&a, &a));
        assert!(p.connect(&a, &b));
        assert!(!p.connect(&a, &b));
        p.remove_node(&a);
        assert!(p.edges.is_empty());
    }
    #[test]
    fn disconnect_removes_only_the_selected_edge() {
        let mut p = Project::new("p");
        let a = p.add_node(Kind::Image);
        let b = p.add_node(Kind::Video);
        let c = p.add_node(Kind::Text);
        assert!(p.connect(&a, &b));
        assert!(p.connect(&a, &c));
        assert!(p.disconnect(&a, &b));
        assert_eq!(p.edges, vec![(a.clone(), c.clone())]);
        assert!(!p.disconnect(&a, &b));
        assert_eq!(p.edges, vec![(a, c)]);
    }
    #[test]
    fn unknown_submission_is_never_polled_or_retried() {
        let j = Job {
            id: id(),
            kind: Kind::Image,
            status: "submission_unknown".into(),
            prompt: String::new(),
            session: String::new(),
            node: None,
            downloaded: false,
            detail: String::new(),
            base: String::new(),
            backend: Backend::Easel,
            submission_id: String::new(),
            shot: None,
            model: String::new(),
            download_error: String::new(),
            anchor_asset_id: None,
            ..Default::default()
        };
        assert!(j.terminal());
    }
}
