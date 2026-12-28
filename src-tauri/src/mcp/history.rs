use super::{
    access::reader,
    model::{Model, Packed},
    ranking::windows,
    Error,
};
use crate::{domain::Entry, meetings::domain::Meeting};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};
pub(super) const UNAVAILABLE: Error = "Library unavailable or changed. Retry the query.";
/// Scripts written without spaces between words: Chinese, Japanese, Thai, Lao, Khmer, Burmese.
fn spaceless(c: char) -> bool {
    matches!(c,
        '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{3005}'..='\u{3007}' | '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}'
        | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..='\u{3ffff}')
}
pub fn unsegmented(word: &str) -> bool {
    word.chars().next().is_some_and(spaceless)
}
/// Words with their byte offsets. Scripts without spaces yield one character at a time,
/// so a phrase inside a sentence still matches consecutive words.
pub fn tokens(s: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut chars = s.char_indices().peekable();
    std::iter::from_fn(move || loop {
        let (start, c) = chars.next()?;
        if !c.is_alphanumeric() {
            continue;
        }
        let mut end = start + c.len_utf8();
        if !spaceless(c) {
            while let Some((i, c)) = chars.next_if(|(_, c)| c.is_alphanumeric() && !spaceless(*c)) {
                end = i + c.len_utf8();
            }
        }
        return Some((start, &s[start..end]));
    })
}
pub fn words(s: &str) -> Vec<String> {
    tokens(s).map(|(_, word)| word.to_lowercase()).collect()
}
/// A dictation is named after its start time until someone renames it.
fn automatic(title: &str) -> bool {
    chrono::NaiveDateTime::parse_from_str(title, "%b %e, %Y · %I:%M %p").is_ok()
}
pub struct Part {
    pub field: &'static str,
    pub text: String,
    pub tokens: Vec<String>,
    pub speaker: Option<String>,
    pub me: bool,
    pub turn: Value,
    /// One vector per window, in order. Empty until encoded.
    pub vectors: Vec<Packed>,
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
    /// A brief reply says too little to compare by meaning. It stays searchable by word.
    pub fn encode(&mut self, model: &Model) {
        if self.vectors.is_empty() && (self.turn.is_null() || self.tokens.len() >= 5) {
            self.vectors = windows(self.tokens.len())
                .map(|w| Packed::new(&model.encode(&self.tokens[w])))
                .collect();
        }
    }
}
pub struct Doc {
    pub id: String,
    pub revision: u64,
    pub kind: &'static str,
    pub title: String,
    pub date: Option<String>,
    pub added: String,
    pub source: &'static str,
    pub duration: Option<f64>,
    pub parts: Vec<Part>,
}
impl Doc {
    pub fn meta(&self) -> Value {
        json!({"id":self.id,"revision":self.revision,"kind":self.kind,"title":self.title,"date":self.date,"added":self.added,"source":self.source,"duration_seconds":self.duration})
    }
    pub(super) fn dictation(e: Entry) -> Self {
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
        if !automatic(&e.title) {
            parts.push(Part::new("title", e.title.clone()))
        }
        Self {
            id: e.id,
            revision: e.revision,
            kind: "dictation",
            title: e.title,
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
    fn meeting(m: Meeting) -> Self {
        let mut parts = vec![];
        let mut originals = vec![];
        let me = m.resolved_me();
        if let Some(t) = &m.transcript {
            for turn in &t.turns {
                let edit = t.corrections.get(&turn.id);
                let speaker = edit
                    .and_then(|e| e.speaker.as_deref())
                    .unwrap_or(&turn.speaker);
                let speaker = t.resolve(speaker).unwrap_or_else(|_| speaker.to_owned());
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
                    if field == "original" {
                        originals.push(p)
                    } else {
                        parts.push(p)
                    }
                }
            }
        }
        // Keep each field contiguous so neighbouring turns form one keyword passage.
        parts.append(&mut originals);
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
        if !automatic(&m.title) {
            parts.push(Part::new("title", m.title.clone()));
        }
        Self {
            id: m.id,
            revision: m.revision,
            kind: "meeting",
            title: m.title,
            date: m.meeting_date.map(|d| d.value),
            added: m.added_at,
            source: if matches!(m.source, crate::meetings::domain::SourceKind::Recording) {
                "recording"
            } else {
                "import"
            },
            duration: m.duration,
            parts,
        }
    }
}
#[derive(Default)]
pub struct Index {
    pub scope: (bool, bool),
    pub docs: BTreeMap<String, Doc>,
    pub model: Option<Model>,
    /// Records this version cannot read, by revision. They never hide the rest.
    pub unreadable: BTreeMap<String, u64>,
}
impl Index {
    pub fn refresh(&mut self, root: &Path, scope: (bool, bool)) -> Result<(), Error> {
        self.refresh_with(root, scope, |_| Ok(())).map(|_| ())
    }
    pub(super) fn refresh_with(
        &mut self,
        root: &Path,
        scope: (bool, bool),
        mut prepare: impl FnMut(&mut Doc) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        // Cached IDs and revisions are only meaningful inside the same grant scope.
        let mut changed = self.scope != scope;
        if changed {
            self.docs.clear();
            self.unreadable.clear();
            self.scope = scope;
        }
        let mut live = HashSet::new();
        for (enabled, file, list, get, meeting) in [
            (
                scope.0,
                "x-talk.sqlite3",
                "SELECT id,CASE WHEN json_valid(document) THEN json_extract(document,'$.revision') END FROM entries WHERE deleting=0",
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
                        let revision = r.get::<_, Option<i64>>(1).unwrap_or_default();
                        Ok((r.get::<_, String>(0)?, revision.unwrap_or_default() as u64))
                    })?
                    .collect::<Result<Vec<_>, _>>()
                })
                .map_err(|_| UNAVAILABLE)?;
            let mut stmt = db.prepare(get).map_err(|_| UNAVAILABLE)?;
            for (id, rev) in rows {
                if self.docs.get(&id).is_some_and(|d| d.revision == rev)
                    || self.unreadable.get(&id) == Some(&rev)
                {
                    live.insert(id);
                    continue;
                }
                let raw: Option<String> = stmt
                    .query_row([&id], |r| r.get(0))
                    .optional()
                    .map_err(|_| UNAVAILABLE)?;
                // Deleted since the listing. An edit in between simply yields the newer text.
                let Some(raw) = raw else { continue };
                let doc = if meeting {
                    serde_json::from_str(&raw).ok().map(Doc::meeting)
                } else {
                    serde_json::from_str(&raw).ok().map(Doc::dictation)
                };
                match doc.filter(|d| d.id == id) {
                    Some(mut doc) => {
                        prepare(&mut doc)?;
                        self.unreadable.remove(&id);
                        self.docs.insert(id.clone(), doc);
                    }
                    None => {
                        self.docs.remove(&id);
                        self.unreadable.insert(id.clone(), rev);
                    }
                }
                live.insert(id);
                changed = true;
            }
        }
        let before = self.docs.len() + self.unreadable.len();
        self.docs.retain(|id, _| live.contains(id));
        self.unreadable.retain(|id, _| live.contains(id));
        changed |= before != self.docs.len() + self.unreadable.len();
        Ok(changed)
    }
}
