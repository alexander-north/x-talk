use super::{
    digest,
    history::{words, Doc, Index, Part},
    Error,
};
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    kind: Option<String>,
    field: Option<String>,
    source: Option<String>,
    speaker: Option<String>,
    me: bool,
    from: Option<String>,
    until: Option<String>,
    added: bool,
    min_words: usize,
    max_words: Option<usize>,
    min_seconds: f64,
    max_seconds: Option<f64>,
}
fn boundary(s: &str) -> Result<Option<DateTime<FixedOffset>>, Error> {
    if NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok() && s.len() == 10 {
        Ok(None)
    } else {
        DateTime::parse_from_rfc3339(s)
            .map(Some)
            .map_err(|_| "Use YYYY-MM-DD or RFC3339 with offset")
    }
}
impl Filter {
    fn matches(&self, d: &Doc) -> bool {
        if self.kind.as_deref().is_some_and(|k| k != d.kind)
            || self.source.as_deref().is_some_and(|s| s != d.source)
        {
            return false;
        }
        if (self.min_seconds > 0. || self.max_seconds.is_some())
            && d.duration
                .is_none_or(|v| v < self.min_seconds || self.max_seconds.is_some_and(|m| v > m))
        {
            return false;
        }
        for (bound, lower) in [(&self.from, true), (&self.until, false)] {
            if let Some(b) = bound {
                let Some(date) = (if self.added {
                    Some(&d.added)
                } else {
                    d.date.as_ref()
                }) else {
                    return false;
                };
                let ge = match (boundary(date), boundary(b)) {
                    (Ok(Some(x)), Ok(Some(y))) => x >= y,
                    (Ok(Some(x)), Ok(None)) => {
                        x.with_timezone(&chrono::Local).date_naive().to_string() >= *b
                    }
                    (Ok(None), Ok(None)) => date >= b,
                    _ => return false,
                };
                if ge != lower {
                    return false;
                }
            }
        }
        true
    }
    fn accepts(&self, p: &Part) -> bool {
        p.field == self.field.as_deref().unwrap_or("transcript")
            && (!self.me || p.me)
            && self.speaker.as_ref().is_none_or(|s| {
                p.speaker
                    .as_ref()
                    .is_some_and(|n| n.to_lowercase() == s.to_lowercase())
                    || p.turn["speaker_id"] == *s
            })
    }
}
fn evidence(p: &Part, text: String) -> Value {
    json!({"field":p.field,"speaker":p.speaker,"me":p.me,"turn":p.turn,"text":text})
}
fn read(index: &Index, args: &Value) -> Result<Value, Error> {
    let d = args["id"]
        .as_str()
        .and_then(|id| index.docs.get(id))
        .ok_or("Record unavailable")?;
    if args["revision"].as_u64() != Some(d.revision) {
        return Err("Record changed. Search again.");
    }
    let field = args["field"].as_str().unwrap_or("transcript");
    let mut offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let mut remaining = 12000;
    let mut parts = vec![];
    let mut next = 0;
    let mut more = false;
    let mut started = args.get("turn").is_none();
    for p in d.parts.iter().filter(|p| p.field == field) {
        started |= p.turn["id"] == args["turn"];
        if !started {
            continue;
        }
        let len = p.text.chars().count();
        if offset >= len {
            offset -= len;
            next += len;
            continue;
        }
        if remaining == 0 || parts.len() == 60 {
            more = true;
            break;
        }
        let take = remaining.min(len - offset);
        parts.push(evidence(
            p,
            p.text.chars().skip(offset).take(take).collect(),
        ));
        remaining -= take;
        next += offset + take;
        if take + offset < len {
            more = true;
            break;
        }
        offset = 0;
    }
    if parts.is_empty() {
        return Err("Field, turn or offset unavailable");
    }
    Ok(json!({"record":d.meta(),"parts":parts,"next_offset":more.then_some(next)}))
}
fn excerpt(text: &str, word: usize) -> String {
    let mut prev = false;
    let start = text
        .char_indices()
        .filter(|(_, c)| {
            let yes = c.is_alphanumeric();
            let first = yes && !prev;
            prev = yes;
            first
        })
        .nth(word.saturating_sub(8))
        .map_or(0, |(i, _)| i);
    text[start..].chars().take(350).collect()
}
#[derive(Default, serde::Serialize)]
struct Counts {
    records: usize,
    words: usize,
    records_with_hits: usize,
    occurrences: usize,
    per_thousand: Option<f64>,
}
impl Counts {
    fn add(&mut self, n: usize, hits: usize) {
        self.records += 1;
        self.words += n;
        self.records_with_hits += usize::from(hits > 0);
        self.occurrences += hits;
        self.per_thousand =
            (self.words > 0).then(|| 1000. * self.occurrences as f64 / self.words as f64);
    }
}
pub fn run(index: &mut Index, name: &str, args: &Value) -> Result<Value, Error> {
    if name == "read_history" {
        return read(index, args);
    }
    let f: Filter = serde_json::from_value(args.get("filter").cloned().unwrap_or(json!({})))
        .map_err(|_| "Invalid filter")?;
    for b in [&f.from, &f.until].into_iter().flatten() {
        boundary(b)?;
    }
    let stats = name == "history_stats";
    let topic = words(args["topic"].as_str().unwrap_or(""));
    let exact = words(args["phrase"].as_str().unwrap_or(""));
    if (args.get("phrase").is_some() && exact.is_empty())
        || (args.get("topic").is_some() && topic.is_empty())
        || topic.len() > 40
        || exact.len() > 40
    {
        return Err("Use 1–40 words per query");
    }
    let vector = index
        .model
        .as_ref()
        .filter(|_| !topic.is_empty())
        .map(|m| (m, m.encode(&topic)));
    let mut hits = vec![];
    let mut counts = Counts::default();
    let mut months = BTreeMap::<String, Counts>::new();
    let mut unavailable = 0;
    for d in index.docs.values_mut().filter(|d| f.matches(d)) {
        let (mut length, mut occurrences, mut best) = (0, 0, None);
        let mut score = 0.;
        for (i, p) in d.parts.iter_mut().enumerate().filter(|(_, p)| f.accepts(p)) {
            length += p.tokens.len();
            let mut first = None;
            if !exact.is_empty() {
                for (j, w) in p.tokens.windows(exact.len()).enumerate() {
                    if w == exact {
                        occurrences += 1;
                        first.get_or_insert(j);
                    }
                }
                if first.is_none() {
                    continue;
                }
            }
            if stats {
                continue;
            }
            let (rank, word) = p.rank(&topic, vector.as_ref().map(|(m, v)| (*m, v)));
            if rank > score {
                score = rank;
                best = Some((i, first.unwrap_or(word)))
            }
        }
        if length == 0 {
            unavailable += 1;
            continue;
        }
        if length < f.min_words || f.max_words.is_some_and(|n| length > n) {
            continue;
        }
        if stats {
            counts.add(length, occurrences);
            let date = if f.added {
                Some(&d.added)
            } else {
                d.date.as_ref()
            };
            let month = date
                .map(|s| {
                    DateTime::parse_from_rfc3339(s)
                        .map(|x| x.with_timezone(&chrono::Local).format("%Y-%m").to_string())
                        .unwrap_or_else(|_| s.chars().take(7).collect())
                })
                .unwrap_or_else(|| "unknown".into());
            months.entry(month).or_default().add(length, occurrences);
        } else if let Some((i, word)) = best {
            let time = if f.added {
                Some(&d.added)
            } else {
                d.date.as_ref()
            };
            let key = time.map(|s| {
                DateTime::parse_from_rfc3339(s)
                    .map(|t| t.to_utc().to_rfc3339())
                    .unwrap_or_else(|_| s.clone())
            });
            hits.push((score, length, key, d.id.clone(), i, word));
        }
    }
    if stats {
        return Ok(json!({"total":counts,"months":months,"missing_field_or_speaker":unavailable}));
    }
    let order = args["sort"].as_str().unwrap_or("relevance");
    hits.sort_by(|a, b| {
        match order {
            "longest" => b.1.cmp(&a.1),
            "duration" => index.docs[&b.3]
                .duration
                .unwrap_or_default()
                .total_cmp(&index.docs[&a.3].duration.unwrap_or_default()),
            "oldest" => a.2.cmp(&b.2),
            "newest" => b.2.cmp(&a.2),
            _ => b.0.total_cmp(&a.0),
        }
        .then_with(|| b.2.cmp(&a.2))
        .then_with(|| a.3.cmp(&b.3))
    });
    let mut key = args.clone();
    key.as_object_mut().unwrap().remove("cursor");
    let signature = digest(
        serde_json::to_string(&(key, index.model.is_some(), index.revisions()))
            .unwrap()
            .as_bytes(),
    );
    let offset = match args["cursor"].as_str() {
        Some(c) => c
            .split_once(':')
            .filter(|(_, s)| *s == signature)
            .and_then(|(n, _)| n.parse::<usize>().ok())
            .filter(|n| *n < hits.len())
            .ok_or("Invalid cursor or changed history. Restart search.")?,
        None => 0,
    };
    let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
    let items = hits
        .iter()
        .skip(offset)
        .take(limit)
        .map(|(_, length, _, id, i, word)| {
            let d = &index.docs[id];
            let p = &d.parts[*i];
            let mut meta = d.meta();
            meta["words"] = json!(length);
            meta["match"] = evidence(p, excerpt(&p.text, *word));
            meta
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"results":items,"matches":hits.len(),"mode":if topic.is_empty(){"exact"}else if vector.is_some(){"hybrid"}else{"keyword_only"},"next_cursor":(offset+limit<hits.len()).then(||format!("{}:{signature}",offset+limit))}),
    )
}
