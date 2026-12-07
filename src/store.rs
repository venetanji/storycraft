use crate::model::Workspace;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;
pub struct Store(Connection);
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS workspace(id INTEGER PRIMARY KEY CHECK(id=1), document TEXT NOT NULL); CREATE TABLE IF NOT EXISTS editor_settings(key TEXT PRIMARY KEY, document TEXT NOT NULL); CREATE TABLE IF NOT EXISTS shot_chat(project_id TEXT NOT NULL, shot_id TEXT NOT NULL, chat_id TEXT NOT NULL, title TEXT NOT NULL, touched REAL NOT NULL, document TEXT NOT NULL, PRIMARY KEY(project_id,shot_id,chat_id));")?;
        c.execute_batch("CREATE TABLE IF NOT EXISTS agent_turn (id TEXT PRIMARY KEY, document TEXT NOT NULL)")?;
        c.execute_batch("CREATE TABLE IF NOT EXISTS audio_operation (id TEXT PRIMARY KEY, document TEXT NOT NULL)")?;
        Ok(Self(c))
    }
    pub fn load(&self) -> Result<Workspace> {
        let mut q = self
            .0
            .prepare("SELECT document FROM workspace WHERE id=1")?;
        let mut rows = q.query([])?;
        if let Some(row) = rows.next()? {
            Ok(serde_json::from_str(&row.get::<_, String>(0)?)?)
        } else {
            Ok(Workspace::default())
        }
    }
    pub fn save(&self, w: &Workspace) -> Result<()> {
        self.0.execute("INSERT INTO workspace(id,document) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET document=excluded.document",params![serde_json::to_string(w)?])?;
        Ok(())
    }
    pub fn ui_scale_percent(&self) -> Result<u16> {
        use rusqlite::OptionalExtension;
        let value: Option<String> = self.0.query_row(
            "SELECT document FROM editor_settings WHERE key='ui_scale_percent'",
            [], |row| row.get(0),
        ).optional()?;
        Ok(value.and_then(|value| value.parse::<u16>().ok())
            .filter(|percent| [80, 85, 90, 100, 110, 125].contains(percent)).unwrap_or(100))
    }

    pub fn set_ui_scale_percent(&self, percent: u16) -> Result<()> {
        self.0.execute(
            "INSERT INTO editor_settings VALUES('ui_scale_percent',?1) ON CONFLICT(key) DO UPDATE SET document=excluded.document",
            [percent.to_string()],
        )?;
        Ok(())
    }

    pub fn reduced_motion(&self) -> Result<bool> {
        self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM editor_settings WHERE key='reduce_motion' AND document='true')",
            [], |r| r.get(0),
        ).map_err(Into::into)
    }
    pub fn set_reduced_motion(&self, reduced: bool) -> Result<()> {
        self.0.execute("INSERT INTO editor_settings VALUES('reduce_motion',?1) ON CONFLICT(key) DO UPDATE SET document=excluded.document", [if reduced { "true" } else { "false" }])?;
        Ok(())
    }
    pub fn chat_mode(&self) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .0
            .query_row(
                "SELECT document FROM editor_settings WHERE key='agent_mode'",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn set_chat_mode(&self, mode: &str) -> Result<()> {
        self.0.execute("INSERT INTO editor_settings VALUES('agent_mode',?1) ON CONFLICT(key) DO UPDATE SET document=excluded.document",[mode])?;
        Ok(())
    }
    pub fn chat(
        &self,
        project: &str,
        shot: &str,
        chat: Option<&str>,
    ) -> Result<crate::shot_chat::Conversation> {
        use rusqlite::OptionalExtension;
        let row = self.0.query_row(
                "SELECT document FROM shot_chat WHERE project_id=?1 AND shot_id=?2 AND (?3 IS NULL OR chat_id=?3) ORDER BY touched DESC, rowid DESC LIMIT 1",
                params![project, shot, chat], |r| r.get::<_, String>(0)
            ).optional()?;
        if chat.is_some() && row.is_none() {
            anyhow::bail!("Discussion not found");
        }
        Ok(row
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default())
    }
    pub fn chat_history(&self, project: &str) -> Result<Vec<(String, String, String)>> {
        let mut stmt=self.0.prepare("SELECT shot_id,chat_id,title FROM shot_chat WHERE project_id=?1 ORDER BY touched DESC,rowid DESC LIMIT 60")?;
        let rows = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn save_chat(
        &self,
        project: &str,
        shot: &str,
        conversation: &crate::shot_chat::Conversation,
    ) -> Result<()> {
        self.0.execute("INSERT INTO shot_chat VALUES(?1,?2,?3,?4,unixepoch('subsec'),?5) ON CONFLICT(project_id,shot_id,chat_id) DO UPDATE SET title=excluded.title,touched=excluded.touched,document=excluded.document",params![project,shot,conversation.id,conversation.title(),serde_json::to_string(conversation)?])?;
        Ok(())
    }
    pub(super) fn agent_turn(&self, id: &str) -> Result<Option<crate::shot_chat::McpTurn>> {
        use rusqlite::OptionalExtension;
        let row: Option<String> = self
            .0
            .query_row("SELECT document FROM agent_turn WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(row.as_deref().map(serde_json::from_str).transpose()?)
    }
    pub(super) fn save_agent_turn(&self, turn: &crate::shot_chat::McpTurn) -> Result<()> {
        self.0.execute(
            "INSERT INTO agent_turn VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET document=excluded.document",
            params![turn.operation_id, serde_json::to_string(turn)?],
        )?;
        Ok(())
    }

    pub(super) fn audio_operation(&self, id: &str) -> Result<Option<crate::concept_audio::Operation>> {
        use rusqlite::OptionalExtension;
        let row: Option<String> = self.0.query_row(
            "SELECT document FROM audio_operation WHERE id=?1", [id], |row| row.get(0),
        ).optional()?;
        Ok(row.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub(super) fn save_audio_operation(&self, id: &str, operation: &crate::concept_audio::Operation) -> Result<()> {
        self.0.execute(
            "INSERT INTO audio_operation VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET document=excluded.document",
            params![id, serde_json::to_string(operation)?],
        )?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("test.sqlite");
        let s = Store::open(&p).unwrap();
        let mut w = s.load().unwrap();
        w.projects[0].name = "Saved project".into();
        s.save(&w).unwrap();
        drop(s);
        assert_eq!(
            Store::open(&p).unwrap().load().unwrap().projects[0].name,
            "Saved project"
        );
    }
}
