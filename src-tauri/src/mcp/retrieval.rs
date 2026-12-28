use super::{
    coverage::{Dates, Filter},
    history::{Doc, Index},
    query::{read, ReadError},
    wire_cost, Error, PAGE_BYTES,
};
use chrono::DateTime;
use serde_json::{json, Value};

fn size(item: &Value) -> usize {
    item["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap().chars().count())
        .sum()
}

pub(super) fn batch(index: &Index, args: &Value) -> Result<Value, Error> {
    let refs = args["items"].as_array().ok_or("Expected references")?;
    let mut remaining = args["max_chars"].as_u64().unwrap_or(24000) as usize;
    let mut bytes = PAGE_BYTES;
    let mut results = vec![json!({"status":"deferred"}); refs.len()];
    let mut ready = vec![];
    for (i, item) in refs.iter().enumerate() {
        match read(index, item, 12000) {
            Ok(data) => ready.push((size(&data), i, data)),
            Err(err) => {
                results[i] = json!({"status":match err{
                 ReadError::Stale=>"stale",
                 ReadError::Unavailable=>"unavailable",
                 ReadError::Missing=>"field_turn_or_offset_unavailable"
                }});
            }
        }
    }
    // Serve short reads first, preserving the caller's order in the response.
    ready.sort_by_key(|(len, i, _)| (*len, *i));
    for (len, i, mut data) in ready {
        if remaining == 0 {
            break;
        }
        let mut budget = remaining.min(len);
        loop {
            if budget < len {
                data = read(index, &refs[i], budget).map_err(|_| "Record unavailable")?;
            }
            data["status"] = json!(if data["next_offset"].is_null() {
                "complete"
            } else {
                "partial"
            });
            let cost = wire_cost(&data);
            if cost <= bytes {
                remaining -= size(&data);
                bytes -= cost;
                results[i] = data;
                break;
            }
            if budget == 1 {
                if bytes == PAGE_BYTES {
                    results[i] = json!({"status":"metadata_too_large"});
                }
                break;
            }
            budget /= 2;
        }
    }
    Ok(json!({"items":results}))
}

fn timestamp(d: &Doc) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    DateTime::parse_from_rfc3339(&d.added).ok()
}
pub(super) fn context(index: &Index, args: &Value) -> Result<Value, Error> {
    let anchor = args["id"]
        .as_str()
        .and_then(|id| index.docs.get(id))
        .filter(|d| d.kind == "dictation")
        .ok_or("Record unavailable")?;
    if Some(anchor.revision) != args["revision"].as_u64() {
        return Err("Record changed. Search again.");
    }
    let filter = Filter {
        from: args["from"].as_str().map(str::to_owned),
        until: args["until"].as_str().map(str::to_owned),
        ..Default::default()
    };
    let dates = Dates::new(&filter)?;
    if dates.exclusion(Some(&anchor.added)).is_some() {
        return Err("Anchor outside requested dates");
    }
    let start = timestamp(anchor).ok_or("Anchor timestamp unavailable")?;
    let minutes = args["max_minutes"].as_u64().unwrap_or(30);
    let same = args["same_source"].as_bool().unwrap_or(true);
    let mut nearby = vec![];
    for d in index
        .docs
        .values()
        .filter(|d| d.kind == "dictation" && (!same || d.source == anchor.source))
    {
        let Some(t) = timestamp(d) else { continue };
        let distance = t - start;
        if distance.abs() <= chrono::Duration::minutes(minutes as i64)
            && dates.exclusion(Some(&d.added)).is_none()
        {
            nearby.push((t, d.id.as_str(), d));
        }
    }
    nearby.sort_by_key(|&(t, id, _)| (t, id));
    let at = nearby
        .iter()
        .position(|(_, id, _)| *id == anchor.id)
        .ok_or("Record unavailable")?;
    let left = at.saturating_sub(args["before"].as_u64().unwrap_or(2) as usize);
    let right = nearby
        .len()
        .min(at + 1 + args["after"].as_u64().unwrap_or(2) as usize);
    let records = nearby[left..right]
        .iter()
        .enumerate()
        .map(|(i, (t, _, d))| {
            let mut item = d.meta();
            item["anchor"] = json!(d.id == anchor.id);
            item["position"] = json!((left + i) as i64 - at as i64);
            item["distance_seconds"] = json!((*t - start).num_milliseconds() as f64 / 1000.);
            item["excerpt"] =
                d.parts
                    .iter()
                    .find(|p| p.field == "transcript")
                    .map_or(Value::Null, |p| {
                        let mut chars = p.text.chars();
                        let text: String = chars.by_ref().take(350).collect();
                        json!({"text": text, "truncated_after": chars.next().is_some()})
                    });
            item
        })
        .collect::<Vec<_>>();
    Ok(json!({"records":records,"date_basis":"created","same_source":same,"max_minutes":minutes}))
}
