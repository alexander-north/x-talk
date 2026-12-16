use super::Error;
#[cfg(feature = "desktop")]
use super::{digest, model};
use fs2::FileExt;
use rusqlite::{Connection, OpenFlags};
#[cfg(feature = "desktop")]
use serde_json::{json, Value};
use std::{fs::File, path::Path};

pub const DENIED: Error = "Start x-talk and check this client's access in the MCP settings.";
pub fn reader(path: &Path) -> Result<Connection, Error> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| DENIED)
}
#[cfg(any(feature = "desktop", test))]
pub struct Host {
    dir: std::path::PathBuf,
    _lock: Option<File>,
}
#[cfg(any(feature = "desktop", test))]
impl Host {
    pub fn new(root: &Path) -> Self {
        let dir = root.join("mcp");
        let lock = (|| {
            std::fs::create_dir_all(&dir).ok()?;
            let lock = File::create(dir.join("running")).ok()?;
            lock.try_lock_exclusive().ok()?;
            Some(lock)
        })();
        Self { dir, _lock: lock }
    }
    pub(super) fn db(&self) -> Result<Connection, Error> {
        self._lock.as_ref().ok_or(DENIED)?;
        let db = Connection::open(self.dir.join("access.sqlite3")).map_err(|_| DENIED)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS grants (id TEXT PRIMARY KEY, name TEXT UNIQUE, secret TEXT UNIQUE, dictation INTEGER, meeting INTEGER)").map_err(|_|DENIED)?;
        Ok(db)
    }
}
pub fn authorize(root: &Path, hash: &str) -> Result<(bool, bool), Error> {
    let dir = root.join("mcp");
    let guard = File::open(dir.join("running")).map_err(|_| DENIED)?;
    match guard.try_lock_exclusive() {
        Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {}
        _ => return Err(DENIED),
    }
    reader(&dir.join("access.sqlite3"))?
        .query_row(
            "SELECT dictation,meeting FROM grants WHERE secret=?1",
            [hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| DENIED)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn mcp_access(
    host: tauri::State<'_, Host>,
    search: tauri::State<'_, super::desktop::Search>,
    action: String,
    name: String,
    dictation: bool,
    meeting: bool,
) -> Result<Value, Error> {
    let db = host.db()?;
    let dir = host.dir.clone();
    if action == "download" {
        model::install(&dir).await?;
        search.wake();
    }
    tauri::async_runtime::spawn_blocking(move || {
        update_access(db, &dir, &action, &name, dictation, meeting)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(feature = "desktop")]
fn update_access(
    db: Connection,
    dir: &Path,
    action: &str,
    name: &str,
    dictation: bool,
    meeting: bool,
) -> Result<Value, Error> {
    let mut config = Value::Null;
    match action {
        "create" => {
            let name = name.trim();
            if name.is_empty() || name.len() > 80 || !(dictation || meeting) {
                return Err("Choose a client name and library");
            }
            let token = uuid::Uuid::new_v4().to_string();
            let exe = std::env::current_exe().map_err(|_| DENIED)?;
            db.execute(
                "INSERT INTO grants VALUES(?1,?2,?3,?4,?5)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    name,
                    digest(token.as_bytes()),
                    dictation,
                    meeting
                ],
            )
            .map_err(|_| "Could not add client. Use a unique name.")?;
            config = json!({"mcpServers":{"x-talk":{"command":exe,"args":["--mcp"],"env":{"XTALK_MCP_ROOT":dir.parent(),"XTALK_MCP_TOKEN":token}}}});
        }
        "revoke" => {
            db.execute("DELETE FROM grants WHERE id=?1", [name])
                .map_err(|_| DENIED)?;
        }
        "status" | "download" => {}
        _ => return Err("Unknown operation"),
    }
    let mut stmt = db
        .prepare("SELECT id,name,dictation,meeting FROM grants ORDER BY name")
        .map_err(|_| DENIED)?;
    let clients=stmt.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"dictation":r.get::<_,bool>(2)?,"meeting":r.get::<_,bool>(3)?}))).map_err(|_|DENIED)?.collect::<Result<Vec<_>,_>>().map_err(|_|DENIED)?;
    Ok(json!({"clients":clients,"config":config,"installed":model::Model::load(dir).is_some()}))
}
