//! Edit only known, user-level client profiles. Never accept a file path from IPC.
use super::{digest, Error};
use serde_json::{value::RawValue, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use toml_edit::DocumentMut;

const INVALID: Error =
    "Could not safely edit this configuration. Check its format or use manual setup.";
const UNAVAILABLE: Error = "Open the assistant once to create its profile, or use manual setup.";
const WRITE: Error =
    "Could not save the configuration. Close the assistant and check file permissions.";
const CONFLICT:Error="This profile already has an x-talk entry. Remove that entry in the assistant before connecting again.";
const CHANGED: Error = "The configuration changed. Review it and try again.";

pub struct Profile {
    pub path: PathBuf,
    pub codex: bool,
}

pub fn profile(dir: &Path, client: &str) -> Result<Profile, Error> {
    // Native tests must never discover the developer's installed clients.
    if cfg!(any(test, feature = "test-providers"))
        || (cfg!(debug_assertions) && std::env::var_os("XTALK_TEST_DATA_DIR").is_some())
    {
        let home = dir.join("test-profiles");
        return locate(&home, home.join("Claude"), client);
    }
    let home = std::env::home_dir()
        .filter(|h| h.is_absolute())
        .ok_or(UNAVAILABLE)?;
    #[cfg(windows)]
    let desktop = {
        let store = home.join("AppData/Local/Claude-Data/claude_pzs8sxrjxfjjc");
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming"))
            .join("Claude");
        if client == "Claude Desktop"
            && store.join("claude_desktop_config.json").exists()
            && roaming.join("claude_desktop_config.json").exists()
        {
            return Err("Multiple Claude Desktop profiles found. Use manual setup.");
        }
        if store.is_dir() && !roaming.join("claude_desktop_config.json").exists() {
            store
        } else {
            roaming
        }
    };
    #[cfg(not(windows))]
    let desktop = home.join("Library/Application Support/Claude");
    locate(&home, desktop, client)
}

fn locate(home: &Path, desktop: PathBuf, client: &str) -> Result<Profile, Error> {
    let path = match client {
        "Codex" => home.join(".codex/config.toml"),
        "Claude Desktop" => desktop.join("claude_desktop_config.json"),
        "Claude Code" => home.join(".claude.json"),
        _ => return Err("Unknown assistant"),
    };
    let parent = path.parent().ok_or(UNAVAILABLE)?;
    if !path.is_absolute()
        || !parent.is_dir()
        || parent.is_symlink()
        || (client == "Claude Code" && !path.is_file())
    {
        return Err(UNAVAILABLE);
    }
    Ok(Profile {
        path,
        codex: client == "Codex",
    })
}

pub fn snippet(entry: &Value) -> String {
    format!("[mcp_servers.x-talk]\ncommand = {}\nargs = [\"--mcp\"]\n\n[mcp_servers.x-talk.env]\nXTALK_MCP_ROOT = {}\nXTALK_MCP_TOKEN = {}\n",
        entry["command"],entry["env"]["XTALK_MCP_ROOT"],entry["env"]["XTALK_MCP_TOKEN"])
}

// On removal compare the complete entry, including user additions, to what we installed.
fn check(current: Option<&str>, owned: Option<&str>) -> Result<(), Error> {
    match (current, owned) {
        (None, None) => Ok(()),
        (Some(_), None) => Err(CONFLICT),
        (Some(value), Some(hash)) if digest(value.as_bytes()) == hash => Ok(()),
        _ => Err(CHANGED),
    }
}

fn fingerprint(item: &toml_edit::Item) -> String {
    match item.as_table() {
        Some(table) => table.clone().into_inline_table().to_string(),
        None => item.to_string(),
    }
}

fn codex_edit(
    input: &str,
    entry: Option<&Value>,
    owned: Option<&str>,
) -> Result<(String, String), Error> {
    let mut doc = input.parse::<DocumentMut>().map_err(|_| INVALID)?;
    let servers = doc
        .get("mcp_servers")
        .map(|v| v.as_table_like().ok_or(INVALID))
        .transpose()?;
    let current = servers.and_then(|s| s.get("x-talk")).map(fingerprint);
    check(current.as_deref(), owned)?;
    if let Some(entry) = entry {
        // Appending keeps comments, whitespace and unrelated sections byte-for-byte.
        let output = format!("{input}\n\n{}", snippet(entry));
        let parsed = output.parse::<DocumentMut>().map_err(|_| INVALID)?;
        let saved = parsed
            .get("mcp_servers")
            .and_then(|v| v.get("x-talk"))
            .ok_or(INVALID)?;
        Ok((output, digest(fingerprint(saved).as_bytes())))
    } else {
        doc.get_mut("mcp_servers")
            .and_then(|v| v.as_table_like_mut())
            .ok_or(CHANGED)?
            .remove("x-talk");
        Ok((doc.to_string(), String::new()))
    }
}

#[derive(serde::Deserialize)]
struct Claude<'a> {
    #[serde(rename = "mcpServers", borrow, default)]
    servers: Option<&'a RawValue>,
}

// Refuse duplicate keys instead of silently dropping a server on reserialization.
struct Servers;
impl<'de> serde::de::Visitor<'de> for Servers {
    type Value = BTreeMap<String, &'de RawValue>;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unique server names")
    }
    fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut servers = BTreeMap::new();
        while let Some((key, value)) = map.next_entry()? {
            if servers.insert(key, value).is_some() {
                return Err(serde::de::Error::custom(INVALID));
            }
        }
        Ok(servers)
    }
}

fn json_edit(
    input: &str,
    entry: Option<&Value>,
    owned: Option<&str>,
) -> Result<(String, String), Error> {
    // Borrow raw JSON so unrelated account settings, large integers and project
    // records never have to be serialized again.
    let input = input.trim_end();
    if !input.trim_start().starts_with('{') {
        return Err(INVALID);
    }
    let root: Claude = serde_json::from_str(input).map_err(|_| INVALID)?;
    let mut servers: BTreeMap<String, &RawValue> = match root.servers {
        Some(raw) => serde::Deserializer::deserialize_map(
            &mut serde_json::Deserializer::from_str(raw.get()),
            Servers,
        )
        .map_err(|_| INVALID)?,
        None => {
            let fields: BTreeMap<String, &RawValue> =
                serde_json::from_str(input).map_err(|_| INVALID)?;
            if fields.contains_key("mcpServers") {
                return Err(INVALID);
            }
            BTreeMap::new()
        }
    };
    let current = servers
        .remove("x-talk")
        .map(|v| {
            serde_json::from_str::<Value>(v.get())
                .map(|v| v.to_string())
                .map_err(|_| INVALID)
        })
        .transpose()?;
    check(current.as_deref(), owned)?;
    let raw;
    let mut hash = String::new();
    if let Some(entry) = entry {
        raw = serde_json::value::to_raw_value(entry).map_err(|_| INVALID)?;
        hash = digest(entry.to_string().as_bytes());
        servers.insert("x-talk".into(), &raw);
    }
    let body = serde_json::to_string_pretty(&servers).map_err(|_| INVALID)?;
    let mut output = input.to_owned();
    if let Some(old) = root.servers {
        let offset = old.get().as_ptr() as usize - input.as_ptr() as usize;
        output.replace_range(offset..offset + old.get().len(), &body);
    } else {
        output.pop();
        if output.trim() != "{" {
            output.push(',')
        }
        output.push_str(&format!("\n  \"mcpServers\": {body}\n}}"));
    }
    output.push('\n');
    Ok((output, hash))
}

fn read(path: &Path) -> Result<Option<String>, Error> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(m) if m.is_file() && !m.permissions().readonly() && m.len() <= 16 * 1024 * 1024 => {
            fs::read_to_string(path).map(Some).map_err(|_| INVALID)
        }
        _ => Err(WRITE),
    }
}

#[cfg(windows)]
fn replace(temp: tempfile::NamedTempFile, path: &Path) -> Result<(), Error> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let source = temp.into_temp_path();
    let from = wide(&source);
    let to = wide(path);
    // Preserve the destination's ACL. Both terminated paths live through the call.
    if unsafe { ReplaceFileW(to.as_ptr(), from.as_ptr(), null(), 0, null(), null()) } == 0 {
        return Err(WRITE);
    }
    Ok(())
}

impl Profile {
    // A legacy manual grant has no managed row. Recognize only the exact
    // standard server for this executable and library, with an inactive token.
    pub fn preview(
        &self,
        db: &rusqlite::Connection,
        root: &Path,
    ) -> Result<(String, Option<String>), Error> {
        let binding = self.binding();
        let Some(input) = read(&self.path)? else {
            return Ok((binding, None));
        };
        let edit = if self.codex { codex_edit } else { json_edit };
        let exe = std::env::current_exe().map_err(|_| INVALID)?;
        let mut expected = serde_json::json!({"command":exe,"args":["--mcp"],"env":{"XTALK_MCP_ROOT":root,"XTALK_MCP_TOKEN":""}});
        match edit(&input, Some(&expected), None) {
            Ok(_) => return Ok((binding, None)),
            Err(CONFLICT) => {}
            Err(err) => return Err(err),
        }
        let (token, hash) = if self.codex {
            let doc = input.parse::<DocumentMut>().map_err(|_| INVALID)?;
            let item = &doc["mcp_servers"]["x-talk"];
            let server = item.as_table().ok_or(CONFLICT)?;
            let args = server
                .get("args")
                .and_then(|v| v.as_array())
                .ok_or(CONFLICT)?;
            let env = server
                .get("env")
                .and_then(|v| v.as_table_like())
                .ok_or(CONFLICT)?;
            if server.len() != 3
                || server.get("command").and_then(|v| v.as_str()) != exe.to_str()
                || args.len() != 1
                || args.get(0).and_then(|v| v.as_str()) != Some("--mcp")
                || env.len() != 2
                || env.get("XTALK_MCP_ROOT").and_then(|v| v.as_str()) != root.to_str()
            {
                return Err(CONFLICT);
            }
            let token = env
                .get("XTALK_MCP_TOKEN")
                .and_then(|v| v.as_str())
                .ok_or(CONFLICT)?;
            (token.to_owned(), digest(fingerprint(item).as_bytes()))
        } else {
            let doc: Claude = serde_json::from_str(&input).map_err(|_| INVALID)?;
            let servers: Value =
                serde_json::from_str(doc.servers.ok_or(CONFLICT)?.get()).map_err(|_| INVALID)?;
            let item = &servers["x-talk"];
            let token = item["env"]["XTALK_MCP_TOKEN"].as_str().ok_or(CONFLICT)?;
            expected["env"]["XTALK_MCP_TOKEN"] = Value::from(token);
            if self.path.ends_with(".claude.json") && item.get("type").is_some() {
                expected["type"] = Value::from("stdio");
            }
            if item != &expected {
                return Err(CONFLICT);
            }
            (token.to_owned(), digest(item.to_string().as_bytes()))
        };
        let id = uuid::Uuid::parse_str(&token).map_err(|_| CONFLICT)?;
        if id.get_version_num() != 4 || id.to_string() != token {
            return Err(CONFLICT);
        }
        let active: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM grants WHERE secret=?1)",
                [digest(token.as_bytes())],
                |r| r.get(0),
            )
            .map_err(|_| INVALID)?;
        if active {
            return Err(CONFLICT);
        }
        Ok((digest(format!("{binding}:{hash}").as_bytes()), Some(hash)))
    }

    pub fn binding(&self) -> String {
        digest(self.path.to_string_lossy().as_bytes())
    }

    pub fn edit(&self, entry: Option<&Value>, owned: Option<&str>) -> Result<String, Error> {
        let old = read(&self.path)?;
        let input = old.as_deref().unwrap_or(if self.codex { "" } else { "{}" });
        let edit = if self.codex { codex_edit } else { json_edit };
        // Prepare replacement in memory so there is only one file write.
        let (output, hash) = if entry.is_some() && owned.is_some() {
            let (without_old, _) = edit(input, None, owned)?;
            edit(&without_old, entry, None)?
        } else {
            edit(input, entry, owned)?
        };
        // Validate the generated document and the ownership check before writing.
        if entry.is_some() {
            edit(&output, None, Some(&hash))?;
        }
        let mut temp =
            tempfile::NamedTempFile::new_in(self.path.parent().ok_or(WRITE)?).map_err(|_| WRITE)?;
        temp.write_all(output.as_bytes())
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| WRITE)?;
        if read(&self.path)? != old {
            return Err(CHANGED);
        }
        if old.is_some() {
            #[cfg(windows)]
            replace(temp, &self.path)?;
            #[cfg(not(windows))]
            temp.persist(&self.path).map_err(|_| WRITE)?;
        } else {
            temp.persist_noclobber(&self.path).map_err(|_| CHANGED)?;
        }
        if read(&self.path)?.as_deref() != Some(output.as_str()) {
            return Err(CHANGED);
        }
        Ok(hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_invalid_or_ambiguous_settings() {
        let entry = serde_json::json!({});
        for doc in [
            "{",
            "[]",
            r#"{"mcpServers":null}"#,
            r#"{"mcpServers":{"a":1,"a":2}}"#,
            r#"{"mcpServers":{},"mcpServers":{}}"#,
        ] {
            assert!(json_edit(doc, Some(&entry), None).is_err());
        }
        for doc in ["[broken", "mcp_servers = 1", "[mcp_servers.x-talk]"] {
            assert!(codex_edit(doc, Some(&entry), None).is_err());
        }
    }
}
