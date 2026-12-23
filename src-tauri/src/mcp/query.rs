use super::{
    digest,
    history::{tokens, words, Doc, Index, Part},
    ranking::{self, passages, Candidates, Hit, Topic},
    Error,
};
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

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
    fn accepts(&self, p: &Part, combined: bool) -> bool {
        (p.field == self.field.as_deref().unwrap_or("transcript")
            || (combined && matches!(p.field, "transformed" | "title")))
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
pub(super) fn excerpt(text: &str, word: usize) -> String {
    let start = tokens(text)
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
    let topic = Topic::new(topic, index.model.as_ref());
    let combined = !stats && f.field.is_none();
    let mut hits = vec![];
    let mut counts = Counts::default();
    let mut months = BTreeMap::<String, Counts>::new();
    let mut unavailable = 0;
    for d in index.docs.values_mut().filter(|d| f.matches(d)) {
        let (mut length, mut occurrences) = (0, 0);
        let mut best = Candidates::default();
        // The first word of the phrase in each part that contains it.
        let mut phrases = HashMap::new();
        for (i, p) in d
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| f.accepts(p, combined))
        {
            // Length describes the record once. A rewrite or title never adds to its source length.
            if !combined || p.field == "transcript" || (p.field == "transformed" && length == 0) {
                length += p.tokens.len();
            }
            let mut first = None;
            if !exact.is_empty() {
                for (j, w) in p.tokens.windows(exact.len()).enumerate() {
                    if w == exact {
                        occurrences += 1;
                        first.get_or_insert(j);
                    }
                }
            }
            if stats {
                continue;
            }
            if let Some(word) = first {
                phrases.insert(i, word);
            } else if !exact.is_empty() {
                continue;
            }
            if topic.terms.is_empty() {
                best.lexical(1., 0., || (i, first.unwrap_or(0)));
            }
        }
        // A title can identify a record without text, but browsing lists only readable ones.
        if length == 0 && (stats || (topic.terms.is_empty() && exact.is_empty())) {
            unavailable += 1;
            continue;
        }
        if !stats && !topic.terms.is_empty() {
            // Excluded speakers never contribute words to a match.
            for passage in passages(&d.parts, |p| f.accepts(p, combined)) {
                if exact.is_empty() || passage.iter().any(|s| phrases.contains_key(&s.part)) {
                    topic.consider(&mut d.parts, &passage, &phrases, &mut best);
                }
            }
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
        } else if let Some((score, i, word)) = best.winner() {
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
            hits.push(Hit {
                id: d.id.clone(),
                length,
                date: key,
                evidence: (score, i, word),
                semantic: best.semantic,
            });
        }
    }
    if stats {
        return Ok(
            json!({"total":counts,"months":months,"missing_field_or_speaker":unavailable,"unreadable_records":index.unreadable.len()}),
        );
    }
    let order = args["sort"].as_str().unwrap_or("relevance");
    hits.sort_by(|a, b| {
        match order {
            "longest" => b.length.cmp(&a.length),
            "duration" => index.docs[&b.id]
                .duration
                .unwrap_or_default()
                .total_cmp(&index.docs[&a.id].duration.unwrap_or_default()),
            // Unknown dates come last in either direction.
            "oldest" => (a.date.is_none(), &a.date).cmp(&(b.date.is_none(), &b.date)),
            "newest" => b.date.cmp(&a.date),
            _ => b.evidence.0.total_cmp(&a.evidence.0),
        }
        .then_with(|| b.date.cmp(&a.date))
        .then_with(|| a.id.cmp(&b.id))
    });
    if order == "relevance" && topic.enabled() {
        ranking::merge(&mut hits);
    }
    let mut key = args.clone();
    key.as_object_mut().unwrap().remove("cursor");
    // A cursor stays valid while the results before it are unchanged, so new dictations
    // elsewhere do not interrupt paging. Nothing is repeated or skipped.
    let signature = |offset: usize| {
        let seen: Vec<_> = hits.iter().take(offset).map(|h| &h.id).collect();
        digest(
            serde_json::to_string(&(&key, topic.enabled(), seen))
                .unwrap()
                .as_bytes(),
        )
    };
    let offset = match args["cursor"].as_str() {
        Some(c) => c
            .split_once(':')
            .and_then(|(n, s)| Some((n.parse::<usize>().ok()?, s)))
            .filter(|(n, s)| *n <= hits.len() && *s == signature(*n))
            .map(|(n, _)| n)
            .ok_or("Earlier results changed or the cursor belongs to another search. Repeat it without a cursor.")?,
        None => 0,
    };
    let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
    let items = hits
        .iter()
        .skip(offset)
        .take(limit)
        .map(|hit| {
            let (_, i, word) = hit.evidence;
            let d = &index.docs[&hit.id];
            let p = &d.parts[i];
            let mut meta = d.meta();
            meta["words"] = json!(hit.length);
            meta["match"] = evidence(p, excerpt(&p.text, word));
            meta
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"results":items,"matches":hits.len(),"mode":if topic.terms.is_empty(){"exact"}else if topic.enabled(){"hybrid"}else{"keyword_only"},"unreadable_records":index.unreadable.len(),"next_cursor":(offset+limit<hits.len()).then(||format!("{}:{}",offset+limit,signature(offset+limit)))}),
    )
}
