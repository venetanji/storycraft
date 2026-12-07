use serde_json::{json, Value};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command};

pub(super) struct Bridge {
    pub root: PathBuf,
    pub project: String,
}

pub(super) fn tools() -> Value {
    json!([
        {"type":"function","name":"find_storycraft_tools","description":"Find live Storycraft MCP tools and their exact argument schemas. Search with a short query such as concepts_create, nodes_connect, generation_prepare, or canvas_quote_batch.","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false},"strict":false},
        {"type":"function","name":"call_storycraft_tool","description":"Execute a named Storycraft MCP tool with its discovered arguments. The pinned project and a mutation operation ID are supplied when omitted. Use saved IDs when recovering earlier work.","parameters":{"type":"object","properties":{"tool":{"type":"string"},"arguments":{"type":"object","additionalProperties":true}},"required":["tool","arguments"],"additionalProperties":false},"strict":false}
    ])
}

impl Bridge {
    pub(super) async fn call(&self, name: &str, args: Value, operation_id: &str) -> Value {
        match tokio::time::timeout(
            Duration::from_secs(110),
            self.invoke(name, args, operation_id),
        )
        .await
        {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => json!({"error":error}),
            Err(_) => {
                json!({"error":"Tool call timed out. Inspect or recover the operation before making another mutation."})
            }
        }
    }

    async fn invoke(
        &self,
        name: &str,
        args: Value,
        operation_id: &str,
    ) -> Result<Value, &'static str> {
        let payload =
            json!({"name":name,"args":args,"project_id":self.project,"operation_id":operation_id})
                .to_string();
        let mut child = Command::new("node")
            .arg(crate::platform::resource("scripts/storycraft-mcp.mjs"))
            .arg("--socket")
            .arg(self.root.join("storycraft.sock"))
            .arg("--agent-tool")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Could not start the bundled Storycraft MCP helper.")?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or("The MCP helper input is unavailable.")?;
        stdin
            .write_all(payload.as_bytes())
            .await
            .map_err(|_| "The MCP helper did not accept the request.")?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .await
            .map_err(|_| "The MCP helper stopped before returning a result.")?;
        if !output.status.success() || output.stdout.len() > 32000 {
            return Err("The MCP helper could not return a bounded result. Inspect the operation before retrying.");
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|_| "The MCP helper did not return valid JSON.")
    }
}
