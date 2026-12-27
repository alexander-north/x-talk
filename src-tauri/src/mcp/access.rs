use super::Error;
#[cfg(any(feature = "desktop", test))]
use super::{digest, model, setup};
use fs2::FileExt;
use rusqlite::{Connection, OpenFlags};
#[cfg(any(feature = "desktop", test))]
use serde_json::{json, Value};
use std::{fs::File, path::Path};
#[cfg(any(feature = "desktop", test))]
use std::{sync::Mutex, time::Duration};

pub const DENIED: Error = "Start x-talk and check this client's access in the MCP settings.";
pub fn reader(path: &Path) -> Result<Connection, Error> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| DENIED)
}
#[cfg(any(feature = "desktop", test))]
pub struct Host {
    dir: std::path::PathBuf,
    lock: Mutex<Option<File>>,
}
#[cfg(any(feature = "desktop", test))]
impl Host {
    pub fn new(root: &Path) -> Self {
        let host = Self {
            dir: root.join("mcp"),
            lock: Mutex::default(),
        };
        // A client checking for the app holds a shared lock for an instant.
        for _ in 0..20 {
            if host.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        host
    }
    /// Hold the exclusive lock that tells clients the app is running. Retried on use,
    /// so a failure at startup does not disable the settings until a restart.
    fn running(&self) -> bool {
        let Ok(mut held) = self.lock.lock() else {
            return false;
        };
        if held.is_none() {
            *held = (|| {
                std::fs::create_dir_all(&self.dir).ok()?;
                let lock = File::create(self.dir.join("running")).ok()?;
                FileExt::try_lock_exclusive(&lock).ok()?;
                Some(lock)
            })();
        }
        held.is_some()
    }
    pub(super) fn db(&self) -> Result<Connection, Error> {
        if !self.running() {
            return Err(DENIED);
        }
        let db = Connection::open(self.dir.join("access.sqlite3")).map_err(|_| DENIED)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS grants (id TEXT PRIMARY KEY, name TEXT UNIQUE, secret TEXT UNIQUE, dictation INTEGER, meeting INTEGER); CREATE TABLE IF NOT EXISTS managed(grant_id TEXT PRIMARY KEY, path_hash TEXT, entry_hash TEXT)").map_err(|_|DENIED)?;
        Ok(db)
    }
}
pub fn authorize(root: &Path, hash: &str) -> Result<(bool, bool), Error> {
    let dir = root.join("mcp");
    let guard = File::open(dir.join("running")).map_err(|_| DENIED)?;
    // Shared, so two clients never mistake each other for the app.
    match FileExt::try_lock_shared(&guard) {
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
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn mcp_access(
    host: tauri::State<'_, Host>,
    search: tauri::State<'_, super::desktop::Search>,
    action: String,
    name: String,
    dictation: bool,
    meeting: bool,
    destination: Option<String>,
) -> Result<Value, Error> {
    let db = host.db()?;
    let dir = host.dir.clone();
    if action == "download" {
        model::install(&dir).await?;
        search.wake();
    }
    tauri::async_runtime::spawn_blocking(move || {
        update_access(
            db,
            &dir,
            &action,
            &name,
            dictation,
            meeting,
            destination.as_deref(),
        )
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(any(feature = "desktop", test))]
fn update_access(
    mut db: Connection,
    dir: &Path,
    action: &str,
    name: &str,
    dictation: bool,
    meeting: bool,
    destination: Option<&str>,
) -> Result<Value, Error> {
    let mut config = Value::Null;
    let mut toml = Value::Null;
    let mut warning = None;
    let mut preview = Value::Null;
    match action {
        "preview" => {
            let target = setup::profile(dir, name)?;
            let (binding, old) = target.preview(&db, dir.parent().ok_or(DENIED)?)?;
            preview = json!({"path":target.path,"binding":binding,"replace":old.is_some()});
        }
        "create" | "connect" => {
            let name = name.trim();
            if name.is_empty() || name.len() > 80 || !(dictation || meeting) {
                return Err("Choose a client name and library");
            }
            let token = uuid::Uuid::new_v4().to_string();
            let exe = std::env::current_exe().map_err(|_| DENIED)?;
            let id = uuid::Uuid::new_v4().to_string();
            let tx = db.transaction().map_err(|_| DENIED)?;
            tx.execute(
                "INSERT INTO grants VALUES(?1,?2,?3,?4,?5)",
                rusqlite::params![id, name, digest(token.as_bytes()), dictation, meeting],
            )
            .map_err(|_| "Could not add client. Use a unique name.")?;
            let mut entry = json!({"command":exe,"args":["--mcp"],"env":{"XTALK_MCP_ROOT":dir.parent(),"XTALK_MCP_TOKEN":token}});
            if action == "connect" {
                let target = setup::profile(dir, name)?;
                let binding = target.binding();
                let (confirmed, old) = target.preview(&tx, dir.parent().ok_or(DENIED)?)?;
                if destination != Some(confirmed.as_str()) {
                    return Err("Review the configuration path again.");
                }
                if name == "Claude Code" {
                    entry["type"] = json!("stdio");
                }
                let hash = target.edit(Some(&entry), old.as_deref())?;
                if tx
                    .execute(
                        "INSERT INTO managed VALUES(?1,?2,?3)",
                        rusqlite::params![id, binding, hash],
                    )
                    .and_then(|_| tx.commit())
                    .is_err()
                {
                    let _ = target.edit(None, Some(&hash));
                    return Err(DENIED);
                }
            } else {
                tx.commit().map_err(|_| DENIED)?;
                toml = json!(setup::snippet(&entry));
                config = json!({"mcpServers":{"x-talk":entry}});
            }
        }
        "revoke" => {
            use rusqlite::OptionalExtension;
            let tx = db.transaction().map_err(|_| DENIED)?;
            let managed=tx.query_row("SELECT name,path_hash,entry_hash FROM managed JOIN grants ON id=grant_id WHERE id=?1",[name],
                |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional().map_err(|_|DENIED)?;
            tx.execute("DELETE FROM grants WHERE id=?1", [name])
                .map_err(|_| DENIED)?;
            tx.execute("DELETE FROM managed WHERE grant_id=?1", [name])
                .map_err(|_| DENIED)?;
            tx.commit().map_err(|_| DENIED)?;
            if let Some((client, binding, hash)) = managed {
                let cleaned = setup::profile(dir, &client).is_ok_and(|target| {
                    target.binding() == binding && target.edit(None, Some(&hash)).is_ok()
                });
                if !cleaned {
                    warning=Some("Access revoked. Check the assistant's settings and remove the old x-talk entry manually.");
                }
            }
        }
        "status" | "download" => {}
        _ => return Err("Unknown operation"),
    }
    let mut stmt = db
        .prepare("SELECT id,name,dictation,meeting,grant_id IS NOT NULL FROM grants LEFT JOIN managed ON id=grant_id ORDER BY name")
        .map_err(|_| DENIED)?;
    let clients=stmt.query_map([],|r|Ok(json!({"managed":r.get::<_,bool>(4)?,"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"dictation":r.get::<_,bool>(2)?,"meeting":r.get::<_,bool>(3)?}))).map_err(|_|DENIED)?.collect::<Result<Vec<_>,_>>().map_err(|_|DENIED)?;
    Ok(
        json!({"preview":preview,"warning":warning,"toml":toml,"clients":clients,"config":config,"installed":model::Model::load(dir).is_some()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn confirmed_profiles_preserve_settings_and_revoke() {
        for client in ["Codex", "Claude Desktop", "Claude Code"] {
            let root = tempfile::tempdir().unwrap();
            let host = Host::new(root.path());
            let home = host.dir.join("test-profiles");
            for dir in [".codex", "Claude"] {
                fs::create_dir_all(home.join(dir)).unwrap();
            }
            fs::write(home.join(".claude.json"), "{}").unwrap();
            let target = setup::profile(&host.dir, client).unwrap();
            let original = if target.codex {
                "# keep\n[mcp_servers.example]\ncommand='example'"
            } else {
                r#"{"account":123456789012345678901,"mcpServers":{"example":{"command":"example"}}}"#
            };
            fs::write(&target.path, original).unwrap();
            let call = |action, name, binding| {
                update_access(
                    host.db().unwrap(),
                    &host.dir,
                    action,
                    name,
                    true,
                    false,
                    binding,
                )
            };
            let preview = call("preview", client, None).unwrap();
            let binding = preview["preview"]["binding"].as_str();
            assert!(call("connect", client, Some("wrong")).is_err());
            assert_eq!(fs::read_to_string(&target.path).unwrap(), original);
            let result = call("connect", client, binding).unwrap();
            assert!(result["config"].is_null() && result["toml"].is_null());
            let saved = fs::read_to_string(&target.path).unwrap();
            let token = if target.codex {
                saved.parse::<toml_edit::DocumentMut>().unwrap()["mcp_servers"]["x-talk"]["env"]
                    ["XTALK_MCP_TOKEN"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            } else {
                let doc: Value = serde_json::from_str(&saved).unwrap();
                if client == "Claude Code" {
                    assert_eq!(doc["mcpServers"]["x-talk"]["type"], "stdio");
                }
                doc["mcpServers"]["x-talk"]["env"]["XTALK_MCP_TOKEN"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            assert!(!result.to_string().contains(&token));
            let hash = digest(token.as_bytes());
            assert_eq!(authorize(root.path(), &hash), Ok((true, false)));
            let modified = saved.replace(&token, "changed");
            fs::write(&target.path, &modified).unwrap();
            let revoked =
                call("revoke", result["clients"][0]["id"].as_str().unwrap(), None).unwrap();
            assert!(revoked["warning"].is_string());
            assert!(authorize(root.path(), &hash).is_err());
            assert!(call("connect", client, binding).is_err());
            assert_eq!(fs::read_to_string(&target.path).unwrap(), modified);
            assert_eq!(call("status", "", None).unwrap()["clients"], json!([]));
            // Simulate a standard entry left behind after revoking a manual grant.
            fs::write(&target.path, &saved).unwrap();
            let stale = call("preview", client, None).unwrap();
            assert_eq!(stale["preview"]["replace"], true);
            assert!(!stale.to_string().contains(&token));
            assert!(call("connect", client, binding).is_err());
            let confirmed = stale["preview"]["binding"].as_str();
            fs::write(
                &target.path,
                saved.replace(&token, &uuid::Uuid::new_v4().to_string()),
            )
            .unwrap();
            assert!(call("connect", client, confirmed).is_err());
            fs::write(&target.path, &saved).unwrap();
            let result = call("connect", client, confirmed).unwrap();
            assert!(!fs::read_to_string(&target.path).unwrap().contains(&token));
            assert!(call("preview", client, None).is_err());
            assert!(
                call("revoke", result["clients"][0]["id"].as_str().unwrap(), None).unwrap()
                    ["warning"]
                    .is_null()
            );
            let clean = fs::read_to_string(&target.path).unwrap();
            assert!(!clean.contains("x-talk") && clean.contains("example"));
            assert!(clean.contains(if target.codex {
                "# keep"
            } else {
                "123456789012345678901"
            }));
        }
    }
}
