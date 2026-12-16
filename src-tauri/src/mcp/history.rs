use super::{
    access::reader,
    model::{Model, Vector},
    Error,
};
use crate::{domain::Entry, meetings::domain::Meeting};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};
const UNAVAILABLE: Error = "Library unavailable or changed. Retry the query.";
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|v| !v.is_empty())
        .map(str::to_lowercase)
        .collect()
}
pub struct Part {
    pub field: &'static str,
    pub text: String,
    pub tokens: Vec<String>,
    pub speaker: Option<String>,
    pub me: bool,
    pub turn: Value,
    pub vectors: Vec<Vector>,
}
impl Part {
    fn new(field: &'static str, text: String) -> Self {
        Self {
            field,
            tokens: words(&text),
            text,
            speaker: None,
            me: false,
            turn: Value::Null,
            vectors: vec![],
        }
    }
    pub fn rank(&mut self, query: &[String], semantic: Option<(&Model, &Vector)>) -> (f32, usize) {
        if query.is_empty() {
            return (1., 0);
        }
        let mut best = (0., 0);
        for (i, chunk) in self.tokens.chunks(80).enumerate() {
            let literal =
                query.iter().filter(|q| chunk.contains(q)).count() as f32 / query.len() as f32;
            let similarity = if let Some((model, vector)) = semantic {
                if self.vectors.len() <= i {
                    self.vectors.push(model.encode(chunk))
                }
                self.vectors[i]
                    .iter()
                    .zip(vector)
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
            } else {
                0.
            };
            let score = literal + if similarity >= 0.25 { similarity } else { 0. };
            if score > best.0 {
                best = (score, i * 80)
            }
        }
        best
    }
}
pub struct Doc {
    pub id: String,
    pub revision: u64,
    pub kind: &'static str,
    pub date: Option<String>,
    pub added: String,
    pub source: &'static str,
    pub duration: Option<f64>,
    pub parts: Vec<Part>,
}
impl Doc {
    pub fn meta(&self) -> Value {
        json!({"id":self.id,"revision":self.revision,"kind":self.kind,"date":self.date,"added":self.added,"source":self.source,"duration_seconds":self.duration})
    }
    fn dictation(e: Entry) -> Self {
        let mut parts = vec![];
        if let Some(t) = e.transcript {
            parts.push(Part::new("transcript", t))
        }
        if let Some(t) = e.original_transcript {
            parts.push(Part::new("original", t))
        }
        if e.transformed_revision == Some(e.transcript_revision) {
            if let Some(t) = e.transformed {
                parts.push(Part::new("transformed", t))
            }
        }
        Self {
            id: e.id,
            revision: e.revision,
            kind: "dictation",
            date: Some(e.created.clone()),
            added: e.created,
            source: if e.source == "microphone" {
                "microphone"
            } else {
                "import"
            },
            duration: Some(e.duration),
            parts,
        }
    }
    fn meeting(m: Meeting) -> Result<Self, Error> {
        let mut parts = vec![];
        let me = m.resolved_me();
        if let Some(t) = &m.transcript {
            for turn in &t.turns {
                let edit = t.corrections.get(&turn.id);
                let speaker = t
                    .resolve(
                        edit.and_then(|e| e.speaker.as_deref())
                            .unwrap_or(&turn.speaker),
                    )
                    .map_err(|_| UNAVAILABLE)?;
                let name = t
                    .names
                    .get(&speaker)
                    .cloned()
                    .unwrap_or_else(|| format!("Speaker {speaker}"));
                let text = edit.and_then(|e| e.text.as_ref()).unwrap_or(&turn.text);
                for (field, value) in [("transcript", text), ("original", &turn.text)] {
                    let mut p = Part::new(field, value.clone());
                    p.speaker = Some(name.clone());
                    p.me = me.as_ref() == Some(&speaker);
                    p.turn = json!({"id":turn.id,"generation":t.generation,"start":turn.start,"end":turn.end,"speaker_id":speaker});
                    parts.push(p);
                }
            }
        }
        if !m.brief_stale() {
            if let Some(b) = m.brief.content {
                let mut lines = vec![b.title, b.summary];
                lines.extend(
                    b.topics
                        .into_iter()
                        .chain(b.decisions)
                        .chain(b.open_questions)
                        .map(|e| e.text),
                );
                lines.extend(b.actions.into_iter().map(|e| e.text));
                parts.push(Part::new("brief", lines.join("\n")));
            }
        }
        Ok(Self {
            id: m.id,
            revision: m.revision,
            kind: "meeting",
            date: m.meeting_date.map(|d| d.value),
            added: m.added_at,
            source: if matches!(m.source, crate::meetings::domain::SourceKind::Recording) {
                "recording"
            } else {
                "import"
            },
            duration: m.duration,
            parts,
        })
    }
}
#[derive(Default)]
pub struct Index {
    pub docs: BTreeMap<String, Doc>,
    pub model: Option<Model>,
}
impl Index {
    pub fn revisions(&self) -> Vec<(String, u64)> {
        self.docs
            .iter()
            .map(|(id, d)| (id.clone(), d.revision))
            .collect()
    }
    pub fn refresh(&mut self, root: &Path, scope: (bool, bool)) -> Result<(), Error> {
        let mut live = HashSet::new();
        for (enabled, file, list, get, meeting) in [
            (
                scope.0,
                "x-talk.sqlite3",
                "SELECT id,json_extract(document,'$.revision') FROM entries WHERE deleting=0",
                "SELECT document FROM entries WHERE id=?1 AND deleting=0",
                false,
            ),
            (
                scope.1,
                "meetings/meetings.sqlite3",
                "SELECT id,revision FROM meetings",
                "SELECT document FROM meetings WHERE id=?1",
                true,
            ),
        ] {
            if !enabled {
                continue;
            }
            let db = reader(&root.join(file))?;
            let rows = db
                .prepare(list)
                .and_then(|mut s| {
                    s.query_map([], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
                    })?
                    .collect::<Result<Vec<_>, _>>()
                })
                .map_err(|_| UNAVAILABLE)?;
            let mut stmt = db.prepare(get).map_err(|_| UNAVAILABLE)?;
            for (id, rev) in rows {
                if !live.insert(id.clone()) {
                    return Err(UNAVAILABLE);
                }
                if self.docs.get(&id).is_some_and(|d| d.revision == rev) {
                    continue;
                }
                let raw: String = stmt
                    .query_row([&id], |r| r.get(0))
                    .map_err(|_| UNAVAILABLE)?;
                let doc = if meeting {
                    Doc::meeting(serde_json::from_str(&raw).map_err(|_| UNAVAILABLE)?)?
                } else {
                    Doc::dictation(serde_json::from_str(&raw).map_err(|_| UNAVAILABLE)?)
                };
                if doc.id != id || doc.revision != rev {
                    return Err(UNAVAILABLE);
                }
                self.docs.insert(id, doc);
            }
        }
        self.docs.retain(|id, _| live.contains(id));
        Ok(())
    }
}
