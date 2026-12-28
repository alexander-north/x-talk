use super::coverage::{Coverage, Dates, Filter};
use super::{
    digest,
    history::{words, Index, Part},
    ranking::{self, passages, Candidates, Hit, Topic},
    Error,
};
use chrono::DateTime;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub(super) fn evidence(p: &Part, text: String) -> Value {
    json!({"field":p.field,"speaker":p.speaker,"me":p.me,"turn":p.turn,"text":text})
}
#[derive(Clone, Copy)]
pub(super) enum ReadError {
    Unavailable,
    Stale,
    Missing,
}
impl ReadError {
    fn message(self) -> Error {
        match self {
            Self::Unavailable => "Record unavailable",
            Self::Stale => "Record changed. Search again.",
            Self::Missing => "Field, turn or offset unavailable",
        }
    }
}

pub(super) fn read(index: &Index, args: &Value, mut remaining: usize) -> Result<Value, ReadError> {
    let d = args["id"]
        .as_str()
        .and_then(|id| index.docs.get(id))
        .ok_or(ReadError::Unavailable)?;
    if args["revision"].as_u64() != Some(d.revision) {
        return Err(ReadError::Stale);
    }
    let field = args["field"].as_str().unwrap_or("transcript");
    let mut offset = args["offset"].as_u64().unwrap_or(0) as usize;
    remaining = remaining.min(12000);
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
        return Err(ReadError::Missing);
    }
    Ok(json!({"record":d.meta(),"parts":parts,"next_offset":more.then_some(next)}))
}
pub(super) fn excerpt(text: &str, word: usize) -> String {
    super::detail::clip(text, word, 1, 350).text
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
    match name {
        "read_history" => return read(index, args, 12000).map_err(ReadError::message),
        "read_history_batch" => return super::retrieval::batch(index, args),
        "history_context" => return super::retrieval::context(index, args),
        "history_overview" => return Ok(super::overview::report(index)),
        "search_history" | "history_stats" => {}
        _ => return Err("Unknown tool"),
    }
    let f: Filter = serde_json::from_value(args.get("filter").cloned().unwrap_or(json!({})))
        .map_err(|_| "Invalid filter")?;
    let dates = Dates::new(&f)?;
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
    let mut topic = Topic::new(topic, index.model.as_ref());
    let combined = !stats && f.field.is_none();
    let mut hits = vec![];
    let mut counts = Counts::default();
    let mut months = BTreeMap::<String, Counts>::new();
    let mut coverage = Coverage::default();
    let browse = topic.terms.is_empty() && exact.is_empty();
    let mut eligible = vec![];
    for d in index.docs.values_mut() {
        let length = match f.eligible(d, &dates, combined, browse) {
            Ok(n) => n,
            Err(key) => {
                *coverage.excluded.entry(key).or_default() += 1;
                continue;
            }
        };
        eligible.push((d, length));
    }
    coverage.eligible = eligible.len();
    topic.weight(&eligible, |p| f.accepts(p, combined));
    for (d, length) in eligible {
        let mut occurrences = 0;
        let mut best = Candidates::default();
        // The first word of the phrase in each part that contains it.
        let mut phrases = HashMap::new();
        for (i, p) in d
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| f.accepts(p, combined))
        {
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
            if topic.terms.is_empty() && !p.tokens.is_empty() {
                best.offer(ranking::Evidence {
                    score: 1.,
                    phrase: first.map(|w| (i, w)),
                    browse: Some((i, 0)),
                    ..Default::default()
                });
            }
        }
        if !stats && !topic.terms.is_empty() {
            // Excluded speakers never contribute words to a match.
            for passage in passages(&d.parts, |p| f.accepts(p, combined)) {
                if exact.is_empty() || passage.iter().any(|s| phrases.contains_key(&s.part)) {
                    topic.consider(&mut d.parts, &passage, &phrases, &mut best);
                }
            }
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
        } else if let Some(evidence) = best.winner {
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
                evidence,
                semantic: best.semantic,
            });
        }
    }
    if stats {
        return Ok(json!({
            "total": counts,
            "months": months,
            "missing_field_or_speaker": coverage.missing(),
            "coverage": coverage.report(index, &f, combined, browse, counts.records_with_hits),
            "unreadable_records": index.unreadable.len()
        }));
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
            _ => b.evidence.score.total_cmp(&a.evidence.score),
        }
        .then_with(|| b.date.cmp(&a.date))
        .then_with(|| a.id.cmp(&b.id))
    });
    if order == "relevance" && topic.enabled() {
        ranking::merge(&mut hits);
    }
    let mut key = args.clone();
    for option in ["cursor", "excerpt_chars", "limit"] {
        key.as_object_mut().unwrap().remove(option);
    }
    // A cursor stays valid while the results before it are unchanged, so new dictations
    // elsewhere do not interrupt paging. Nothing is repeated or skipped.
    let signature = |offset: usize| {
        let seen: Vec<_> = hits
            .iter()
            .take(offset)
            .map(|h| (&h.id, index.docs[&h.id].revision))
            .collect();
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
    let mut items = vec![];
    let mut bytes = super::PAGE_BYTES;
    let budget = args["excerpt_chars"].as_u64().unwrap_or(350) as usize;
    for hit in hits.iter().skip(offset).take(limit) {
        let d = &index.docs[&hit.id];
        let mut meta = d.meta();
        meta["words"] = json!(hit.length);
        meta["match"] = super::detail::describe(d, &hit.evidence, &topic, exact.len(), budget);
        let cost = super::wire_cost(&meta);
        if cost > bytes {
            if items.is_empty() {
                return Err("Result exceeds response budget. Request a shorter excerpt.");
            }
            break;
        }
        bytes -= cost;
        items.push(meta);
    }
    let end = offset + items.len();
    let fallback = if topic.terms.is_empty() || topic.enabled() {
        None
    } else if index.model.is_none() {
        Some("model_unavailable")
    } else {
        Some("no_known_terms")
    };
    let mode = if topic.terms.is_empty() {
        "exact"
    } else if topic.enabled() {
        "hybrid"
    } else {
        "keyword_only"
    };
    Ok(json!({
        "results": items,
        "matches": hits.len(),
        "mode": mode,
        "fallback_reason": fallback,
        "coverage": coverage.report(index, &f, combined, browse, hits.len()),
        "unreadable_records": index.unreadable.len(),
        "next_cursor": (end < hits.len()).then(||format!("{}:{}", end, signature(end)))
    }))
}
