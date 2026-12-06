use crate::{api::Request, model::Job};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::path::PathBuf;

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
    pub async fn models(&self) -> Result<Value> {
        let catalogue = crate::studio_mcp::catalog();
        Ok(
            json!({"data":catalogue["models"],"endpoint":crate::studio_mcp::ENDPOINT,"workspace":self.root,"auth":"agent_owned","catalogue":"snapshot; verify with the connected Studio MCP before generation"}),
        )
    }
    pub async fn submit(&self, _request: Request) -> Result<Value> {
        bail!("Studio generation is queued through the native MCP owner for the connected agent")
    }
    pub async fn poll(&self, _job: &Job) -> Result<Value> {
        bail!(
            "The connected Studio MCP agent records provider status; no browser transport is used"
        )
    }
    pub async fn download(&self, _job: &Job) -> Result<PathBuf> {
        bail!("Download through the connected Studio MCP and import the local result with its receipt")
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
