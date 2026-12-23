//! Local library search. No client grant is needed for the desktop user's own views.
use super::{
    history::{words, Doc, Index, Part},
    model::Model,
    query::excerpt,
    ranking::{Topic, MIN_SIMILARITY},
    Error,
};

const PAUSED: Error = "Indexing paused";
const RELATED_LIMIT: usize = 20;

#[derive(serde::Serialize)]
pub struct Match {
    pub id: String,
    pub revision: u64,
    pub field: &'static str,
    pub text: String,
    pub speaker: Option<String>,
    pub turn: serde_json::Value,
    pub related: bool,
}

// Keep only the fields the library can display. Release token allocations once encoded.
pub(super) fn prepare(
    doc: &mut Doc,
    model: Option<&Model>,
    busy: &impl Fn() -> bool,
) -> Result<(), Error> {
    // The library views match titles themselves.
    doc.parts
        .retain(|p| !matches!(p.field, "original" | "title"));
    for p in &mut doc.parts {
        if let Some(model) = model {
            if busy() {
                return Err(PAUSED);
            }
            p.encode(model);
        }
        p.tokens = Vec::new();
    }
    Ok(())
}

fn snippet(text: &str, at: usize) -> String {
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(48)
        .map_or(0, |(i, _)| i);
    let mut out = String::new();
    if start > 0 {
        out.push('…')
    }
    out.extend(text[start..].chars().take(260));
    out
}

pub(super) fn matches(
    index: &Index,
    model: Option<&Model>,
    query: &str,
    meetings: bool,
) -> Vec<Match> {
    let needle = query.to_lowercase();
    let terms = words(query);
    let length = terms.len();
    let topic = Topic::new(
        terms,
        model.filter(|_| {
            (1..=40).contains(&length)
                && needle.chars().filter(|c| c.is_alphanumeric()).count() >= 3
        }),
    );
    if !meetings && !topic.enabled() {
        return vec![];
    }
    let mut exact = vec![];
    let mut nearby = vec![];
    for d in index.docs.values() {
        let mut literal = None;
        if meetings {
            for p in &d.parts {
                let lower = p.text.to_lowercase();
                if let Some(pos) = lower.find(&needle) {
                    // Lowercasing can expand a character. Map back to the original boundary.
                    let mut n = 0;
                    let at = p
                        .text
                        .char_indices()
                        .find(|(_, c)| {
                            n += c.to_lowercase().map(char::len_utf8).sum::<usize>();
                            n > pos
                        })
                        .map_or(0, |(i, _)| i);
                    literal = Some((p, at));
                    break;
                }
            }
        }
        let hit = |p: &Part, text: String, related: bool| Match {
            id: d.id.clone(),
            revision: d.revision,
            field: p.field,
            text,
            speaker: p.speaker.clone(),
            turn: p.turn.clone(),
            related,
        };
        if let Some((p, at)) = literal {
            exact.push(hit(p, snippet(&p.text, at), false));
            continue;
        }
        let best = d
            .parts
            .iter()
            .filter_map(|p| {
                topic
                    .closest(p, &(0..usize::MAX))
                    .map(|(s, word)| (s, p, word))
            })
            .filter(|(score, ..)| *score >= MIN_SIMILARITY)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((score, p, word)) = best {
            // The library table finds and pages its own literal matches.
            if meetings
                || !d
                    .parts
                    .iter()
                    .any(|p| p.text.to_lowercase().contains(&needle))
            {
                nearby.push((score, hit(p, excerpt(&p.text, word), true)));
            }
        }
    }
    nearby.sort_by(|a, b| b.0.total_cmp(&a.0));
    exact.extend(nearby.into_iter().take(RELATED_LIMIT).map(|(_, h)| h));
    exact
}

#[cfg(feature = "desktop")]
pub use worker::*;
#[cfg(feature = "desktop")]
mod worker {
    use super::*;
    use crate::app::AppState;
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{sync_channel, SyncSender},
            OnceLock, RwLock,
        },
        time::Duration,
    };
    use tauri::{Emitter, Manager};
    pub struct Search {
        wake: SyncSender<()>,
        model: OnceLock<Model>,
        recordings: RwLock<Index>,
        retry: AtomicBool,
        meetings: RwLock<Index>,
    }
    impl Search {
        pub fn wake(&self) {
            let _ = self.wake.try_send(());
        }
        pub fn related(&self, q: &str) -> Vec<Match> {
            if q.trim().is_empty() || q.len() > 2000 || self.model.get().is_none() {
                return vec![];
            }
            // A cold index can take seconds. Return literal results immediately
            // and request a refresh when the writer releases the index.
            if let Ok(idx) = self.recordings.try_read() {
                return matches(&idx, self.model.get(), q, false);
            }
            self.retry.store(true, Ordering::Release);
            self.wake();
            vec![]
        }
    }
    pub fn changed(app: &tauri::AppHandle) {
        if let Some(search) = app.try_state::<Search>() {
            search.wake()
        }
    }
    pub fn start(app: tauri::AppHandle) {
        let (tx, rx) = sync_channel(1);
        app.manage(Search {
            wake: tx,
            model: OnceLock::new(),
            recordings: RwLock::default(),
            retry: AtomicBool::default(),
            meetings: RwLock::default(),
        });
        changed(&app);
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                std::thread::sleep(Duration::from_millis(450));
                let _ = rx.try_recv();
                let state = app.state::<AppState>();
                if state.shutting_down.load(Ordering::Acquire) {
                    continue;
                }
                let search = app.state::<Search>();
                let root = state.store.root.as_path();
                let busy = || {
                    state.shutting_down.load(Ordering::Relaxed)
                        || state.meeting_active.load(Ordering::Relaxed)
                        || state.capture.state.try_lock().map_or(true, |s| s.active)
                };
                if busy() {
                    search.wake();
                    continue;
                }
                if search.model.get().is_none() {
                    let Some(model) = Model::load(&root.join("mcp")) else {
                        // Without the model, keep literal previews current once somebody
                        // has searched. Rebuilding on the next keystroke would be slower.
                        if let Ok(mut idx) = search.meetings.write() {
                            if !idx.docs.is_empty() {
                                let _ = idx.refresh_with(root, (false, true), |doc| {
                                    prepare(doc, None, &busy)
                                });
                            }
                        }
                        continue;
                    };
                    if let Ok(mut idx) = search.meetings.write() {
                        idx.docs.clear();
                        let _ = search.model.set(model);
                    }
                }
                for (lock, scope) in [
                    (&search.meetings, (false, true)),
                    (&search.recordings, (true, false)),
                ] {
                    let Ok(mut idx) = lock.write() else { continue };
                    let result = idx
                        .refresh_with(root, scope, |doc| prepare(doc, search.model.get(), &busy));
                    drop(idx);
                    let retry =
                        scope.0 && result.is_ok() && search.retry.swap(false, Ordering::AcqRel);
                    if result == Ok(true) || retry {
                        let _ = app.emit("search-ready", ());
                    }
                    if result == Err(PAUSED) {
                        search.wake();
                        break;
                    }
                }
            }
        });
    }
    #[tauri::command]
    pub async fn meeting_search(app: tauri::AppHandle, query: String) -> Result<Vec<Match>, Error> {
        if query.trim().is_empty() || query.len() > 2000 {
            return Ok(vec![]);
        }
        tauri::async_runtime::spawn_blocking(move || {
            let search = app.state::<Search>();
            let state = app.state::<AppState>();
            let mut index = search.meetings.write().map_err(|_| "Search unavailable")?;
            let model = search.model.get();
            index.refresh_with(&state.store.root, (false, true), |doc| {
                prepare(doc, model, &|| false)
            })?;
            Ok(matches(&index, model, &query, true))
        })
        .await
        .map_err(|_| "Search interrupted")?
    }
}
