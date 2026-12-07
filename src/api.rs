use crate::model::{Job, Kind};
use anyhow::{anyhow, bail, Result};
use reqwest::{multipart, Client};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};
#[derive(Clone)]
pub struct Api {
    client: Client,
    base: String,
    token: String,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub kind: Kind,
    pub model: String,
    pub prompt: String,
    pub size: String,
    pub seconds: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_options: Option<crate::model::StudioOptions>,
    pub lyrics: String,
    pub reference: Option<PathBuf>,
    pub submission_id: String,
    pub aspect_ratio: String,
    pub resolution: String,
    pub anchor_asset_id: Option<String>,
    pub media_refs: Vec<crate::inputs::ReferenceInput>,
    pub first_frame: Option<crate::inputs::ReferenceInput>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timed_keyframes: Vec<crate::inputs::TimedKeyframe>,
    pub library_bindings: Vec<crate::bfl::LibraryBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_sheet: Option<crate::character_sheet::Options>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_envelope: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_identity: Option<crate::bfl::LibraryIdentity>,
}
impl Api {
    pub fn new(base: &str, token: &str) -> Result<Self> {
        let url = reqwest::Url::parse(base)?;
        if url.scheme() != "https"
            && !(url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
        {
            bail!("Use HTTPS, or HTTP on localhost only");
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            bail!("URL must not contain credentials, queries or fragments");
        }
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(120))
                .build()?,
            base: base.trim_end_matches('/').into(),
            token: token.into(),
        })
    }
    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.client
            .get(format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }
    pub async fn models(&self) -> Result<Value> {
        Self::json(self.get("/v1/models").send().await?).await
    }
    async fn json(r: reqwest::Response) -> Result<Value> {
        let status = r.status();
        let text = r.text().await?;
        if !status.is_success() {
            bail!(
                "HTTP {}: {}",
                status,
                text.chars().take(1000).collect::<String>()
            );
        }
        Ok(serde_json::from_str(&text)?)
    }
    async fn file(path: &PathBuf, expected: Option<&str>) -> Result<multipart::Part> {
        let meta = tokio::fs::metadata(path).await?;
        if meta.len() > 32 * 1024 * 1024 {
            bail!("Reference exceeds 32 MiB");
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => bail!("Reference must be PNG, JPEG or WebP"),
        };
        let bytes = tokio::fs::read(path).await?;
        if let Some(expected) = expected {
            use tokio::io::AsyncWriteExt;
            let mut child = tokio::process::Command::new("sha256sum")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .kill_on_drop(true)
                .spawn()?;
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| anyhow!("Could not verify the reference image"))?;
            stdin.write_all(&bytes).await?;
            drop(stdin);
            let result = child.wait_with_output().await?;
            if !result.status.success()
                || String::from_utf8_lossy(&result.stdout)
                    .split_whitespace()
                    .next()
                    != Some(expected)
            {
                bail!("The reference image changed after review. Review the generation again.");
            }
        }
        Ok(multipart::Part::bytes(bytes)
            .file_name(format!("reference.{ext}"))
            .mime_str(mime)?)
    }
    pub async fn submit(&self, r: Request) -> Result<Value> {
        if r.character_sheet.is_some() {
            bail!("Character Sheet requires BFL Studio");
        }
        let mut r = r;
        if r.first_frame.is_some() || !r.timed_keyframes.is_empty() {
            bail!("This Easel adapter has no verified explicit FLUX first-frame contract");
        }
        if r.media_refs.len() > 1 {
            bail!("This Easel adapter accepts one image reference");
        }
        if let Some(reference) = r.media_refs.first() {
            if r.reference.is_some() {
                bail!("Choose one reference image for this Easel request");
            }
            r.reference = Some(reference.path.clone());
        }
        if r.prompt.trim().is_empty() {
            bail!("Prompt is required");
        }
        let expected = r.media_refs.first().and_then(|r| r.sha256.as_deref());
        let (path,body)=match r.kind {
 Kind::Image=>{ if let Some(ref p)=r.reference {let f=multipart::Form::new().text("model",r.model).text("prompt",r.prompt).text("size",r.size).text("response_format","url").part("image",Self::file(p,expected).await?);("/v1/images/edits",self.client.post(format!("{}/v1/images/edits",self.base)).multipart(f))} else {("/v1/images/generations",self.client.post(format!("{}/v1/images/generations",self.base)).json(&json!({"model":r.model,"prompt":r.prompt,"size":r.size,"n":1,"response_format":"url"})))} },
 Kind::Video=>{let mut f=multipart::Form::new().text("model",r.model.clone()).text("prompt",r.prompt).text("size",r.size);if r.model=="minimax-h3"{f=f.text("frames","124");}else{f=f.text("seconds",r.seconds.to_string());}
if let Some(ref p)=r.reference{f=f.part("input_reference",Self::file(p,expected).await?);} ("/v1/videos",self.client.post(format!("{}/v1/videos",self.base)).multipart(f))},
 Kind::Audio=>("/v1/audio/generations",self.client.post(format!("{}/v1/audio/generations",self.base)).json(&json!({"model":"yue2","style":r.prompt,"lyrics":r.lyrics,"max_duration_seconds":r.seconds,"seed":0}))),
 Kind::Text=>bail!("Text nodes are local; no text generation contract has been verified")};
        let _ = path;
        // Generation POST is intentionally sent once. A transport error is ambiguous, never retried.
        Self::json(
            body.bearer_auth(&self.token)
                .header("Prefer", "respond-async")
                .send()
                .await?,
        )
        .await
    }
    pub fn job_path(kind: &Kind, id: &str) -> Result<String> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            bail!("Invalid job ID");
        }
        Ok(match kind {
            Kind::Image => format!("/v1/images/jobs/{id}"),
            Kind::Video => format!("/v1/videos/{id}"),
            Kind::Audio => format!("/v1/audio/jobs/{id}"),
            Kind::Text => bail!("No remote text jobs"),
        })
    }
    pub async fn poll(&self, job: &Job) -> Result<Value> {
        Self::json(
            self.get(&Self::job_path(&job.kind, &job.id)?)
                .send()
                .await?,
        )
        .await
    }
    pub async fn download(&self, job: &Job, dir: &std::path::Path) -> Result<PathBuf> {
        let path = format!(
            "{}/content{}",
            Self::job_path(&job.kind, &job.id)?,
            if job.kind == Kind::Image { "/0" } else { "" }
        );
        let mut response = self.get(&path).send().await?.error_for_status()?;
        let ext = match job.kind {
            Kind::Image => "png",
            Kind::Video => "mp4",
            Kind::Audio => "flac",
            Kind::Text => bail!("No content"),
        };
        let destination = dir.join(format!("{}.{}", job.id, ext));
        let tmp = destination.with_extension("part");
        let result: Result<()> = async {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::File::create(&tmp).await?;
            let mut total = 0usize;
            while let Some(chunk) = response.chunk().await? {
                total += chunk.len();
                if total > 512 * 1024 * 1024 {
                    return Err(anyhow!("Output exceeds 512 MiB limit"));
                }
                f.write_all(&chunk).await?;
            }
            f.sync_all().await?;
            tokio::fs::rename(&tmp, &destination).await?;
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        result?;
        Ok(destination)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_reference_digest_is_checked_against_the_uploaded_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("reference.png");
        std::fs::write(&path, b"abc").unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            assert!(Api::file(
                &path,
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            )
            .await
            .is_ok());
            std::fs::write(&path, b"changed").unwrap();
            let error = Api::file(
                &path,
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            )
            .await
            .err()
            .unwrap();
            assert!(error.to_string().contains("changed after review"));
        });
    }
    #[test]
    fn mock_image_lifecycle_and_bearer_contract() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            thread,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (expected, body) in [
                (
                    "POST /v1/images/generations",
                    r#"{"id":"img_test","status":"queued"}"#,
                ),
                (
                    "GET /v1/images/jobs/img_test ",
                    r#"{"id":"img_test","status":"completed"}"#,
                ),
                (
                    "GET /v1/images/jobs/img_test/content/0 ",
                    "test-image-bytes",
                ),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buf = [0; 4096];
                loop {
                    let n = socket.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                        let header = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                        let length = header
                            .lines()
                            .find_map(|l| {
                                l.strip_prefix("content-length: ")
                                    .and_then(|v| v.parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if bytes.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let request = String::from_utf8_lossy(&bytes);
                assert!(request.starts_with(expected), "{request}");
                assert!(request
                    .to_lowercase()
                    .contains("authorization: bearer test-only"));
                if expected.starts_with("POST") {
                    assert!(request.to_lowercase().contains("prefer: respond-async"));
                    assert!(request.contains("mock prompt"));
                }
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let api = Api::new(&base, "test-only").unwrap();
            let receipt = api
                .submit(Request {
                    kind: Kind::Image,
                    model: "test-model".into(),
                    prompt: "mock prompt".into(),
                    size: "1024x1024".into(),
                    seconds: 4,
                    lyrics: String::new(),
                    reference: None,
                    submission_id: String::new(),
                    aspect_ratio: "16:9".into(),
                    resolution: "hd".into(),
                    anchor_asset_id: None,
                    ..Default::default()
                })
                .await
                .unwrap();
            assert_eq!(receipt["status"], "queued");
            let job = Job {
                id: "img_test".into(),
                kind: Kind::Image,
                status: "queued".into(),
                prompt: String::new(),
                session: String::new(),
                node: None,
                downloaded: false,
                detail: String::new(),
                base,
                backend: crate::model::Backend::Easel,
                submission_id: String::new(),
                shot: None,
                model: String::new(),
                download_error: String::new(),
                anchor_asset_id: None,
                ..Default::default()
            };
            assert_eq!(api.poll(&job).await.unwrap()["status"], "completed");
            let d = tempfile::tempdir().unwrap();
            let file = api.download(&job, d.path()).await.unwrap();
            assert_eq!(std::fs::read(file).unwrap(), b"test-image-bytes");
        });
        server.join().unwrap();
    }
    #[test]
    fn paths_cannot_escape() {
        assert!(Api::job_path(&Kind::Image, "../../secret").is_err());
        assert_eq!(
            Api::job_path(&Kind::Video, "video_123").unwrap(),
            "/v1/videos/video_123"
        );
    }
    #[test]
    fn reject_insecure_remote() {
        assert!(Api::new("http://example.com", "").is_err());
        assert!(Api::new("https://example.com", "").is_ok());
    }
    #[test]
    fn no_credentials_in_base() {
        assert!(Api::new("https://user:password@example.com", "").is_err());
    }
}
