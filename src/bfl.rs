use crate::{api::Request, model::Job};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::io::AsyncWriteExt;

pub const BASE: &str = "https://bfl-studio.preview.bfl.ai";

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LibraryBinding {
    pub status: String,
    pub concept_id: String,
    pub variant_asset_id: String,
    pub sha256: String,
    pub asset_id: Option<String>,
    pub element_id: Option<String>,
    pub revision: Option<u64>,
    pub handle: Option<String>,
    pub message: Option<String>,
    pub asset_title: Option<String>,
    pub identity: Option<LibraryIdentity>,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LibraryIdentity {
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
}

#[derive(Clone)]
pub struct Bfl {
    pub root: PathBuf,
}
impl Bfl {
    async fn run(&self, mut input: Value) -> Result<Value> {
        if std::env::var_os("STORYCRAFT_OFFLINE_QA").is_some()
            && matches!(input["action"].as_str(), Some("submit" | "sync"))
        {
            bail!("Remote writes are disabled in this isolated test workspace");
        }
        let timeout = match input["action"].as_str() {
            Some("sync") => Duration::from_secs(1200),
            Some("submit") => Duration::from_secs(900),
            _ => Duration::from_secs(240),
        };
        input["root"] = json!(self.root);
        let mut child = tokio::process::Command::new("node")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/scripts/bfl-studio.mjs"
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Could not start the BFL bridge (Node.js is required)")?;
        let mut stdin = child.stdin.take().context("BFL bridge stdin unavailable")?;
        stdin.write_all(&serde_json::to_vec(&input)?).await?;
        drop(stdin);
        let output = tokio::time::timeout(timeout, child.wait_with_output()).await??;
        let value: Value =
            serde_json::from_slice(&output.stdout).context("Invalid BFL bridge response")?;
        if value["ok"] != true {
            bail!("{}", value["error"].as_str().unwrap_or("BFL bridge failed"));
        }
        Ok(value)
    }
    pub async fn models(&self) -> Result<Value> {
        self.run(json!({"action":"models"})).await
    }
    pub async fn sync_library(
        &self,
        inputs: &crate::inputs::CompiledInputs,
    ) -> Result<Vec<LibraryBinding>> {
        let value = self.run(json!({"action":"sync","inputs":inputs})).await?;
        Ok(serde_json::from_value(value["bindings"].clone())?)
    }
    pub async fn submit(&self, request: Request) -> Result<Value> {
        if request.reference.is_some() {
            bail!("Import the reference into the workspace and bind it in the design canvas first");
        }
        let mut value = serde_json::to_value(request)?;
        value["action"] = json!("submit");
        self.run(value).await
    }
    pub async fn prepare_request(&self, request: &Request) -> Result<Value> {
        let mut value = serde_json::to_value(request)?;
        value["action"] = json!("prepare");
        self.run(value).await
    }
    pub async fn poll(&self, job: &Job) -> Result<Value> {
        self.run(json!({"action":"poll","submission_id":job.submission_id}))
            .await
    }
    pub async fn download(&self, job: &Job) -> Result<PathBuf> {
        let value = self
            .run(json!({"action":"download","submission_id":job.submission_id,"kind":job.kind}))
            .await?;
        let path = PathBuf::from(value["path"].as_str().context("BFL output path missing")?);
        if job.kind == crate::model::Kind::Video {
            let _ = tokio::time::timeout(
                Duration::from_secs(20),
                tokio::process::Command::new("ffmpeg")
                    .args(["-nostdin", "-v", "error", "-y", "-i"])
                    .arg(&path)
                    .args(["-frames:v", "1", "-vf", "scale=640:-2"])
                    .arg(path.with_extension("preview.jpg"))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .status(),
            )
            .await;
        }
        Ok(path)
    }
}

#[derive(Clone)]
pub enum Client {
    Easel(crate::api::Api),
    Studio(Bfl),
}
impl Client {
    pub async fn models(&self) -> Result<Value> {
        match self {
            Self::Easel(api) => api.models().await,
            Self::Studio(api) => api.models().await,
        }
    }
    pub async fn submit(&self, request: Request) -> Result<Value> {
        match self {
            Self::Easel(api) => api.submit(request).await,
            Self::Studio(api) => api.submit(request).await,
        }
    }
    pub async fn poll(&self, job: &Job) -> Result<Value> {
        match self {
            Self::Easel(api) => api.poll(job).await,
            Self::Studio(api) => api.poll(job).await,
        }
    }
    pub async fn download(&self, job: &Job, dir: &std::path::Path) -> Result<PathBuf> {
        match self {
            Self::Easel(api) => api.download(job, dir).await,
            Self::Studio(api) => api.download(job).await,
        }
    }
}
