//! Aggregate only. Never serialize document metadata or pass through free-form keys.
use super::{coverage::local_day, history::Index};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn report(index: &Index) -> Value {
    let mut libraries = BTreeMap::new();
    for (kind, enabled) in [("dictation", index.scope.0), ("meeting", index.scope.1)] {
        if !enabled {
            continue;
        }
        let mut sources = BTreeMap::new();
        let mut fields = BTreeMap::from([
            ("title", 0),
            ("transcript", 0),
            ("original", 0),
            (
                if kind == "meeting" {
                    "brief"
                } else {
                    "transformed"
                },
                0,
            ),
        ]);
        let (mut records, mut words, mut unknown, mut missing, mut seconds, mut marked) =
            (0usize, 0usize, 0usize, 0usize, 0., 0usize);
        let (mut earliest, mut latest) = (None, None);
        for d in index.docs.values().filter(|d| d.kind == kind) {
            records += 1;
            *sources.entry(d.source).or_insert(0usize) += 1;
            if let Some(day) = d.date.as_deref().and_then(local_day) {
                earliest = Some(day.min(earliest.unwrap_or(day)));
                latest = Some(day.max(latest.unwrap_or(day)));
            } else {
                unknown += 1
            }
            if let Some(n) = d.duration {
                seconds += n
            } else {
                missing += 1
            }
            for (field, count) in &mut fields {
                if d.parts
                    .iter()
                    .any(|p| p.field == *field && !p.tokens.is_empty())
                {
                    *count += 1
                }
            }
            let mut personal = false;
            for p in d.parts.iter().filter(|p| p.field == "transcript") {
                words += p.tokens.len();
                personal |= p.me && !p.tokens.is_empty();
            }
            marked += usize::from(personal);
        }
        let mut summary = json!({
            "readable_records": records,
            "sources": sources,
            "field_records": fields,
            "date_basis": if kind == "meeting" { "meeting_date" } else { "created" },
            "first_day": earliest.map(|d| d.to_string()),
            "last_day": latest.map(|d| d.to_string()),
            "unknown_dates": unknown,
            "transcript_words": words,
            "known_duration_seconds": seconds,
            "missing_duration_records": missing
        });
        if kind == "meeting" {
            summary["with_personal_text"] = json!(marked);
        }
        libraries.insert(kind, summary);
    }
    json!({"libraries":libraries,"unreadable_records":index.unreadable.len(),"semantic_available":index.model.is_some()})
}
