use crate::model::Workspace;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;
pub struct Store(Connection);
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS workspace(id INTEGER PRIMARY KEY CHECK(id=1), document TEXT NOT NULL);")?;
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
