//! Count each readable document once, at its first failed eligibility check.
//! Unknown metadata on unreadable documents must never be guessed.
use super::{
    history::{Doc, Index, Part},
    Error,
};
use chrono::{DateTime, FixedOffset, Local, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Filter {
    pub kind: Option<String>,
    pub field: Option<String>,
    pub source: Option<String>,
    pub speaker: Option<String>,
    pub me: bool,
    pub from: Option<String>,
    pub until: Option<String>,
    pub added: bool,
    pub min_words: usize,
    pub max_words: Option<usize>,
    pub min_seconds: f64,
    pub max_seconds: Option<f64>,
}
#[derive(Clone, Copy)]
enum Bound {
    Day(NaiveDate),
    Instant(DateTime<FixedOffset>),
}
impl Bound {
    fn parse(s: &str) -> Result<Self, Error> {
        if s.len() == 10 {
            if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                return Ok(Self::Day(d));
            }
        }
        DateTime::parse_from_rfc3339(s)
            .map(Self::Instant)
            .map_err(|_| "Use YYYY-MM-DD or RFC3339 with offset")
    }
    fn day(self) -> NaiveDate {
        match self {
            Self::Instant(t) => t.with_timezone(&Local).date_naive(),
            Self::Day(d) => d,
        }
    }
    fn before(self, other: Self) -> bool {
        match (self, other) {
            (Self::Instant(a), Self::Instant(b)) => a < b,
            (Self::Day(a), Self::Instant(b)) => {
                (a, chrono::NaiveTime::MIN) < (other.day(), b.with_timezone(&Local).time())
            }
            _ => self.day() < other.day(),
        }
    }
}
pub(super) fn local_day(s: &str) -> Option<NaiveDate> {
    Bound::parse(s).ok().map(|b| b.day())
}
pub(super) struct Dates {
    from: Option<Bound>,
    until: Option<Bound>,
}
impl Dates {
    pub fn new(f: &Filter) -> Result<Self, Error> {
        let from = f.from.as_deref().map(Bound::parse).transpose()?;
        let until = f.until.as_deref().map(Bound::parse).transpose()?;
        if from.zip(until).is_some_and(|(a, b)| !a.before(b)) {
            return Err("from must be earlier than until (exclusive)");
        }
        if f.max_words.is_some_and(|n| n < f.min_words) {
            return Err("max_words must be at least min_words");
        }
        if f.max_seconds.is_some_and(|n| n < f.min_seconds) {
            return Err("max_seconds must be at least min_seconds");
        }
        Ok(Self { from, until })
    }
    pub fn exclusion(&self, date: Option<&str>) -> Option<&'static str> {
        if self.from.is_none() && self.until.is_none() {
            return None;
        }
        let Some(date) = date.and_then(|s| Bound::parse(s).ok()) else {
            return Some("unknown_date");
        };
        if matches!(date, Bound::Day(_))
            && [self.from, self.until]
                .iter()
                .any(|b| matches!(b, Some(Bound::Instant(_))))
        {
            return Some("insufficient_date_precision");
        }
        (self.from.is_some_and(|b| date.before(b)) || self.until.is_some_and(|b| !date.before(b)))
            .then_some("outside_dates")
    }
}
impl Filter {
    pub fn date<'a>(&self, d: &'a Doc) -> Option<&'a str> {
        if self.added {
            Some(&d.added)
        } else {
            d.date.as_deref()
        }
    }
    pub fn accepts(&self, p: &Part, combined: bool) -> bool {
        self.field_matches(p, combined)
            && (!self.me || p.me)
            && self.speaker.as_ref().is_none_or(|s| {
                p.speaker.as_ref().is_some_and(|n| {
                    n.eq_ignore_ascii_case(s) || n.to_lowercase() == s.to_lowercase()
                }) || p.turn["speaker_id"] == *s
            })
    }
    fn field_matches(&self, p: &Part, combined: bool) -> bool {
        p.field == self.field.as_deref().unwrap_or("transcript")
            || (combined && matches!(p.field, "transformed" | "title"))
    }
    pub fn eligible(
        &self,
        d: &Doc,
        dates: &Dates,
        combined: bool,
        browse: bool,
    ) -> Result<usize, &'static str> {
        if self.kind.as_deref().is_some_and(|k| k != d.kind)
            || self.source.as_deref().is_some_and(|s| s != d.source)
        {
            return Err("kind_or_source");
        }
        if let Some(key) = dates.exclusion(self.date(d)) {
            return Err(key);
        }
        if self.min_seconds > 0. || self.max_seconds.is_some() {
            let duration = d.duration.ok_or("missing_duration")?;
            if duration < self.min_seconds || self.max_seconds.is_some_and(|m| duration > m) {
                return Err("duration_range");
            }
        }
        let mut available = false;
        let mut matched = false;
        let mut length = 0;
        let mut alternate = 0;
        for p in &d.parts {
            if !self.field_matches(p, combined)
                || p.tokens.is_empty()
                || (combined && browse && p.field == "title")
            {
                continue;
            }
            available = true;
            if !self.accepts(p, combined) {
                continue;
            }
            matched = true;
            if !combined || p.field == "transcript" {
                length += p.tokens.len()
            } else if p.field == "transformed" {
                alternate = p.tokens.len()
            }
        }
        if !available {
            return Err("missing_text");
        }
        if !matched {
            if self.me && d.kind == "meeting" && !d.parts.iter().any(|p| p.me) {
                return Err("missing_personal_label");
            }
            if !d
                .parts
                .iter()
                .any(|p| self.field_matches(p, combined) && p.speaker.is_some())
            {
                return Err("no_speaker_attribution");
            }
            return Err("no_matching_speaker_text");
        }
        if length == 0 {
            length = alternate;
        }
        if length < self.min_words || self.max_words.is_some_and(|n| length > n) {
            return Err("word_range");
        }
        Ok(length)
    }
}
#[derive(Default)]
pub(super) struct Coverage {
    pub excluded: BTreeMap<&'static str, usize>,
    pub eligible: usize,
}
impl Coverage {
    pub fn missing(&self) -> usize {
        [
            "missing_text",
            "missing_personal_label",
            "no_speaker_attribution",
            "no_matching_speaker_text",
        ]
        .iter()
        .filter_map(|key| self.excluded.get(key))
        .sum()
    }
    pub fn report(
        &self,
        index: &Index,
        f: &Filter,
        combined: bool,
        browse: bool,
        hits: usize,
    ) -> Value {
        let fields = if combined && browse {
            vec!["transcript", "transformed"]
        } else if combined {
            vec!["transcript", "transformed", "title"]
        } else {
            vec![f.field.as_deref().unwrap_or("transcript")]
        };
        json!({
            "fields": fields,
            "date_basis": if f.added { "added" } else { "created_or_meeting_date" },
            "accessible_records": index.docs.len() + index.unreadable.len(),
            "unreadable_records": index.unreadable.len(),
            "eligible_records": self.eligible,
            "matching_records": hits,
            "excluded": self.excluded
        })
    }
}
