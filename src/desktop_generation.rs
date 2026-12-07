use super::*;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};

pub(super) fn studio_sign_in_required(job: &Job) -> bool {
    job.status == "awaiting_agent"
        && !job.downloaded
        && job.detached_reason.is_none()
        && job.mcp.as_ref().is_some_and(|m| m.desktop && m.receipt.is_none() && !m.legacy_import_only)
        && [
            "The production Studio connection needs sign-in.",
            "Studio sign-in did not complete.",
            "The Studio connection is unavailable.",
        ]
        .iter()
        .any(|prefix| job.download_error.starts_with(prefix))
}

impl App {
    pub(super) fn start_studio_worker(&mut self, project: &str, prep: &str, confirm: bool) {
        self.run_studio_worker(project, prep, confirm, None);
    }

    pub(super) fn run_studio_worker(
        &mut self,
        project: &str,
        prep: &str,
        confirm: bool,
        ctx: Option<egui::Context>,
    ) {
        if self.controller.is_none() {
            self.notice = "The native document owner is unavailable.".into();
            return;
        }
        let busy = format!("studio:{prep}");
        if !self.busy.insert(busy) {
            return;
        }
        let root = self.root.clone();
        let project = project.to_owned();
        let prep = prep.to_owned();
        let tx = self.tx.clone();
        self.notice = if confirm {
            "Submitting the confirmed Studio request…"
        } else {
            "Checking the saved Studio operation…"
        }
        .into();
        self.runtime.spawn(async move {
            let mut cmd = tokio::process::Command::new("node");
            cmd.arg(platform::resource("scripts/desktop-generation.mjs"))
                .arg(root)
                .arg(&project)
                .arg(&prep)
                .arg(if confirm { "confirm" } else { "recover" })
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            if ctx.is_some() {
                cmd.arg("--authorize");
            }
            let output = async {
                let mut child = cmd.spawn()?;
                let mut lines = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
                let authorization = tokio::spawn(async move {
                    while let Ok(Some(line)) = lines.next_line().await {
                        if let Some(ctx) = &ctx {
                            if line.starts_with("https://bfl-studio.preview.bfl.ai/oauth/authorize?") {
                                ctx.open_url(egui::OpenUrl::new_tab(line));
                                ctx.request_repaint();
                            }
                        }
                    }
                });
                let output = child.wait_with_output().await;
                let _ = authorization.await;
                output
            }
            .await;
            let result = match output {
                Ok(out) if out.status.success() => Ok(()),
                Ok(out) => {
                    let msg = String::from_utf8_lossy(&out.stderr);
                    let msg = msg.trim();
                    Err(if msg.is_empty() || msg.len()>400 || msg.contains(['\r','\n']) {
                        "The Studio helper stopped. Use Recover / import to check this operation.".into()
                    } else { msg.to_owned() })
                }
                Err(_) => Err("Could not start the bundled Studio helper. Check the Node installation and retry this job.".into()),
            };
            let _ = tx.send(Event::DesktopGenerationFinished(project,prep,result));
        });
    }
    pub(super) fn finish_studio_worker(
        &mut self,
        project: &str,
        prep: &str,
        result: Result<(), String>,
    ) {
        self.busy.remove(&format!("studio:{prep}"));
        if let Some(j) = self
            .w
            .projects
            .iter_mut()
            .find(|p| p.id == project)
            .and_then(|p| p.jobs.iter_mut().find(|j| j.submission_id == prep))
        {
            j.download_error = result.err().unwrap_or_default();
            self.notice = if j.download_error.is_empty() {
                if j.downloaded {
                    "Studio output imported.".into()
                } else {
                    format!("Studio request is {}.", j.status)
                }
            } else {
                j.download_error.clone()
            };
            self.save();
        }
    }
    pub(super) fn resume_studio_workers(&mut self) {
        let jobs: Vec<_> = self
            .w
            .projects
            .iter()
            .flat_map(|p| {
                p.jobs
                    .iter()
                    .filter(|j| {
                        j.mcp.as_ref().is_some_and(|m| m.desktop)
                            && (j.reserves_target() || j.ready_for_studio_import())
                            && j.download_error.is_empty()
                    })
                    .map(|j| {
                        (
                            p.id.clone(),
                            j.submission_id.clone(),
                            j.mcp.as_ref().unwrap().receipt.is_none(),
                        )
                    })
            })
            .collect();
        for (project, prep, confirm) in jobs {
            self.start_studio_worker(&project, &prep, confirm);
        }
    }
    pub(super) fn studio_job_action(&mut self, ui: &mut egui::Ui, project: &str, job: &Job) {
        let Some(mcp) = &job.mcp else {
            return;
        };
        if job.downloaded || matches!(job.status.as_str(), "failed" | "cancelled") {
            return;
        }
        if !mcp.desktop && mcp.call.is_none() && mcp.receipt.is_none() {
            return;
        }
        let initial = mcp.desktop && mcp.receipt.is_none() && job.status == "awaiting_agent";
        if self.busy.contains(&format!("studio:{}", job.submission_id)) {
            ui.weak("Working with Studio…");
        } else if job.ready_for_studio_import() {
            let asset = &mcp.receipt.as_ref().unwrap().output_ids[0];
            if ui
                .add_enabled(
                    !self.ui.canvas_media.busy(),
                    egui::Button::new(if self.ui.canvas_media.downloading(asset) {
                        "Waiting for Studio media…"
                    } else {
                        "Import from Studio"
                    }),
                )
                .clicked()
                && self.ui.canvas_media.download_for_shot(
                    ui.ctx(),
                    &self.root,
                    asset,
                    project,
                    &job.submission_id,
                )
            {
                self.notice = "Downloading the Studio take…".into();
            }
        } else if ui
            .button(if initial {
                "Continue confirmed request"
            } else {
                "Recover / import"
            })
            .clicked()
        {
            self.run_studio_worker(project, &job.submission_id, initial, Some(ui.ctx().clone()));
        }
        if initial
            && mcp.call.is_none()
            && !self.busy.contains(&format!("studio:{}", job.submission_id))
            && ui.small_button("Cancel queued request").clicked()
        {
            let result=self.control_mcp("generation.mcp_cancel", serde_json::json!({"operation_id":format!("cancel-{}",job.submission_id),"project_id":project,"preparation_id":job.submission_id,"confirm":true}));
            self.notice = match result {
                Ok(_) => "Cancelled before Studio submission.".into(),
                Err(e) => e,
            };
        }
    }
}
