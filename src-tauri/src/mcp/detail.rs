//! Offsets refer to the original string, before tokenization or case folding.
//! They count Unicode scalar values, the same units as read_history.
use super::{
    history::{tokens, Doc},
    query::evidence,
    ranking::{Evidence, Topic, WINDOW},
};
use serde_json::{json, Value};

fn bounds(text: &str, word: usize, count: usize) -> (usize, usize) {
    let mut iter = tokens(text).skip(word).take(count);
    let Some((first, token)) = iter.next() else {
        return (0, 0);
    };
    let (i, last) = iter.last().unwrap_or((first, token));
    let start = text[..first].chars().count();
    (start, start + text[first..i + last.len()].chars().count())
}
pub(super) struct Clip {
    pub text: String,
    start: usize,
    end: usize,
    after: bool,
}
pub(super) fn clip(text: &str, word: usize, count: usize, budget: usize) -> Clip {
    let total = text.chars().count();
    let (at, until) = bounds(text, word, count);
    let room = budget.saturating_sub(until - at);
    let start = at
        .saturating_sub(room / 2)
        .min(total.saturating_sub(budget));
    let end = total.min(start + budget);
    Clip {
        text: text.chars().skip(start).take(budget).collect(),
        start,
        end,
        after: end < total,
    }
}

pub(super) fn describe(
    d: &Doc,
    e: &Evidence,
    topic: &Topic,
    phrase_len: usize,
    budget: usize,
) -> Value {
    let (part, word) = e.anchor();
    let p = &d.parts[part];
    let width = if e.phrase.is_some() {
        phrase_len
    } else if e.keyword.is_some() {
        1
    } else if e.semantic.is_some() {
        WINDOW
    } else {
        0
    };
    let c = clip(&p.text, word, width, budget);
    let mut result = evidence(p, c.text);
    result["start"] = json!(c.start);
    result["end"] = json!(c.end);
    result["truncated_before"] = json!(c.start > 0);
    result["truncated_after"] = json!(c.after);
    result["reason"] = json!(match (e.keyword, e.semantic) {
        (Some(_), Some(_)) => "hybrid",
        (Some(_), None) => "keyword",
        (None, Some(_)) => "semantic",
        _ if e.phrase.is_some() => "phrase",
        _ => "browse",
    });
    let location = |i: usize, w: usize, n: usize| {
        let field = &d.parts[i];
        let (start, end) = bounds(&field.text, w, n);
        json!({"field":field.field,"turn":field.turn["id"],"start":start,"end":end,"in_excerpt":i==part&&start>=c.start&&end<=c.end})
    };
    if let Some((i, w)) = e.phrase {
        result["phrase"] = location(i, w, phrase_len)
    }
    if let Some((i, w)) = e.semantic {
        result["semantic_window"] = location(i, w, WINDOW)
    }
    if e.keyword.is_some() {
        result["keywords"] = Value::Array(
            e.keywords
                .iter()
                .map(|&(t, i, w)| {
                    let term = &topic.terms[t].0;
                    let mut at = location(i, w, term.len());
                    at["term"] = json!(term.concat());
                    at
                })
                .collect(),
        );
    }
    result
}
