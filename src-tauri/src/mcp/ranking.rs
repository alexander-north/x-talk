//! Independent lexical and semantic candidates, collapsed by record.
use super::{
    history::{unsegmented, Part},
    model::{Model, Vector},
};
use std::{collections::HashMap, ops::Range};

/// Words considered together for keyword coverage. Short consecutive turns share a passage.
const PASSAGE: usize = 80;
/// Overlapping word windows compared by meaning. An averaged vector blurs in longer text.
pub(super) const WINDOW: usize = 24;
pub(super) const STEP: usize = WINDOW / 2;
/// Window `i` starts at word `i * STEP`.
pub fn windows(length: usize) -> impl ExactSizeIterator<Item = Range<usize>> {
    let count = match length {
        0 => 0,
        n => n.saturating_sub(WINDOW).div_ceil(STEP) + 1,
    };
    (0..count).map(move |i| i * STEP..length.min(i * STEP + WINDOW))
}
/// Weakest similarity that counts as related, in the desktop app and through MCP.
/// `related_threshold_separates_labelled_examples` checks it against synthetic queries.
pub(super) const MIN_SIMILARITY: f32 = 0.32;

/// One searchable word, or an adjacent pair of characters in text without word spaces.
#[derive(Clone, Debug, PartialEq)]
pub struct Term(pub Vec<String>);
impl Term {
    fn position(&self, words: &[&str]) -> Option<usize> {
        words
            .windows(self.0.len())
            .position(|w| w.iter().zip(&self.0).all(|(a, b)| a == b))
    }
}

// Keep names, negations and time words. Only trim framing in a topic,
// never in a phrase constraint or a statistics request.
pub fn focus(mut words: Vec<String>) -> Vec<Term> {
    if words.len() > 1 {
        for prefix in [
            "show me",
            "find me",
            "look for",
            "search for",
            "what did i say",
            "when did i talk",
            "find",
        ] {
            let prefix = prefix.split_whitespace();
            let n = prefix.clone().count();
            if words.len() > n && words.iter().take(n).map(String::as_str).eq(prefix) {
                words.drain(..n);
                break;
            }
        }
        const FRAMING: &[&str] = &[
            "the",
            "that",
            "my",
            "thing",
            "i",
            "we",
            "talked",
            "spoke",
            "dictate",
            "dictated",
            "said",
            "all",
            "conversations",
            "conversation",
            "dictations",
            "dictation",
            "meetings",
            "meeting",
            "transcripts",
            "transcript",
            "where",
            "discussed",
            "did",
            "what",
            "say",
            "talk",
            "please",
        ];
        if let Some(i) = words.iter().position(|s| s == "about") {
            if i + 1 < words.len() && words[..i].iter().all(|s| FRAMING.contains(&s.as_str())) {
                words.drain(..=i);
            }
        }
    }
    const STOP: &[&str] = &[
        "a", "an", "and", "or", "the", "of", "to", "is", "was", "in", "for", "on", "it", "with",
        "i", "we", "you", "my", "that", "this", "are", "at", "from", "be", "by",
    ];
    let content = |w: &String| !STOP.contains(&w.as_str());
    if words.iter().any(content) {
        words.retain(content);
    }
    let mut terms = Vec::new();
    let single = |w: &String| unsegmented(w);
    for (i, word) in words.iter().enumerate() {
        // Pairs carry the meaning that single characters lose. A lone character stays searchable.
        let term = if single(word) {
            match words.get(i + 1).filter(|next| single(next)) {
                Some(next) => Term(vec![word.clone(), next.clone()]),
                None if i > 0 && single(&words[i - 1]) => continue,
                None => Term(vec![word.clone()]),
            }
        } else {
            Term(vec![word.clone()])
        };
        if !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms
}

pub struct Span {
    pub part: usize,
    pub words: Range<usize>,
}
/// Split long text and join short neighbouring turns, without mixing fields.
/// Turns excluded by `accept` never contribute words to a passage.
pub fn passages(parts: &[Part], accept: impl Fn(&Part) -> bool) -> Vec<Vec<Span>> {
    let mut out: Vec<Vec<Span>> = Vec::new();
    let (mut field, mut length) = ("", 0);
    for (part, p) in parts.iter().enumerate().filter(|(_, p)| accept(p)) {
        for start in (0..p.tokens.len()).step_by(PASSAGE) {
            let words = start..p.tokens.len().min(start + PASSAGE);
            let added = words.len();
            let span = Span { part, words };
            match out.last_mut() {
                Some(last) if field == p.field && length + added <= PASSAGE => {
                    last.push(span);
                    length += added;
                }
                _ => {
                    out.push(vec![span]);
                    length = added;
                }
            }
            field = p.field;
        }
    }
    out
}

pub struct Topic<'a> {
    pub terms: Vec<Term>,
    weights: Vec<f32>,
    semantic: Option<(&'a Model, Vector)>,
}
impl<'a> Topic<'a> {
    pub fn new(words: Vec<String>, model: Option<&'a Model>) -> Self {
        let terms = focus(words);
        // The model covers English. Text without word spaces always uses literal terms.
        let known =
            |t: &Term, m: &Model| t.0.len() == 1 && !unsegmented(&t.0[0]) && m.knows(&t.0[0]);
        let semantic = model
            .filter(|m| terms.iter().any(|t| known(t, m)))
            .map(|m| (m, m.encode(terms.iter().flat_map(|t| &t.0))));
        Self {
            weights: vec![1.; terms.len()],
            terms,
            semantic,
        }
    }

    /// Count documents, not repetitions. Restrict frequencies to the same
    /// grant, field, speaker and filters as the query. Missing words are neutral.
    pub fn weight(
        &mut self,
        docs: &[(&mut super::history::Doc, usize)],
        accept: impl Fn(&Part) -> bool,
    ) {
        if self.terms.len() < 2 {
            return;
        }
        let n = docs.len() as f32;
        for (term, weight) in self.terms.iter().zip(&mut self.weights) {
            let df = docs
                .iter()
                .filter(|(d, _)| {
                    d.parts
                        .iter()
                        .any(|p| accept(p) && p.tokens.windows(term.0.len()).any(|w| w == term.0))
                })
                .count();
            if df > 0 {
                *weight = 1. + ((n + 1.) / (df as f32 + 1.)).ln().min(4.)
            }
        }
    }
    pub fn enabled(&self) -> bool {
        self.semantic.is_some()
    }

    /// The closest window that starts in a range of a part, with its first word.
    pub(super) fn closest(&self, part: &Part, words: &Range<usize>) -> Option<(f32, usize)> {
        let (_, query) = self.semantic.as_ref()?;
        part.vectors
            .iter()
            .enumerate()
            .map(|(i, v)| (i * STEP, v))
            .filter(|(start, _)| words.contains(start))
            .map(|(start, v)| (v.dot(query), start))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }
    /// `phrases` maps parts that satisfy a required phrase to its first word.
    pub fn consider(
        &self,
        parts: &mut [Part],
        passage: &[Span],
        phrases: &HashMap<usize, usize>,
        best: &mut Candidates,
    ) {
        if let Some((model, _)) = &self.semantic {
            for span in passage {
                parts[span.part].encode(model);
            }
        }
        let near = passage
            .iter()
            .filter_map(|s| {
                let (score, word) = self.closest(&parts[s.part], &s.words)?;
                Some((score, s.part, word))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let similarity = near.map_or(0., |n| n.0);
        let phrase = passage
            .iter()
            .find_map(|s| phrases.get(&s.part).map(|word| (s.part, *word)));
        // Keep the real scoring locations even when the excerpt quotes a
        // required phrase elsewhere. Never construct a term across two turns.
        let mut keywords = Vec::new();
        let mut best_span = 0;
        let mut anchor = None;
        let mut proximity = 0f32;
        for span in passage {
            let words = parts[span.part].tokens[span.words.clone()]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            let mut first = usize::MAX;
            let mut last = 0;
            let mut count = 0;
            for (i, term) in self.terms.iter().enumerate() {
                if let Some(pos) = term.position(&words) {
                    first = first.min(pos);
                    last = last.max(pos);
                    count += 1;
                    if !keywords.iter().any(|&(t, _, _)| t == i) {
                        keywords.push((i, span.part, span.words.start + pos));
                    }
                }
            }
            if count > best_span {
                best_span = count;
                anchor = Some((span.part, span.words.start + first));
            }
            if count >= 2 {
                proximity = proximity.max((count - 1) as f32 / (last - first).max(1) as f32);
            }
        }
        let semantic = near
            .filter(|(s, _, _)| *s >= MIN_SIMILARITY)
            .map(|(_, i, w)| (i, w));
        if let Some(at) = semantic {
            best.offer(Evidence {
                score: similarity,
                phrase,
                semantic: Some(at),
                ..Default::default()
            });
        }
        let overlap = keywords.len();
        if overlap == 0
            || (self.enabled() && self.terms.len() > 2 && overlap == 1 && similarity < 0.20)
        {
            return;
        }
        let coverage = overlap as f32 / self.terms.len() as f32;
        if coverage < 0.25 && similarity < 0.2 {
            return;
        }
        let weighted = keywords
            .iter()
            .map(|&(i, _, _)| self.weights[i])
            .sum::<f32>()
            / self.weights.iter().sum::<f32>();
        let score = 0.55 * weighted + 0.22 * proximity * coverage + similarity.max(0.);
        best.offer(Evidence {
            score,
            phrase,
            keyword: anchor,
            keywords,
            semantic,
            browse: None,
        });
    }
}

pub type Location = (usize, usize); // Part index and token index within that part.
#[derive(Default, Clone, Debug)]
pub struct Evidence {
    pub score: f32,
    pub phrase: Option<Location>,
    pub keyword: Option<Location>,
    pub keywords: Vec<(usize, usize, usize)>,
    pub semantic: Option<Location>,
    pub browse: Option<Location>,
}
impl Evidence {
    pub fn anchor(&self) -> Location {
        self.phrase
            .or(self.keyword)
            .or(self.semantic)
            .or(self.browse)
            .expect("a hit has a location")
    }
}
#[derive(Default)]
pub struct Candidates {
    pub winner: Option<Evidence>,
    pub semantic: Option<Evidence>,
}
impl Candidates {
    pub fn offer(&mut self, e: Evidence) {
        if e.semantic.is_some()
            && e.keyword.is_none()
            && self.semantic.as_ref().is_none_or(|s| s.score < e.score)
        {
            self.semantic = Some(e.clone());
        }
        if self.winner.as_ref().is_none_or(|s| s.score < e.score) {
            self.winner = Some(e);
        }
    }
}
pub struct Hit {
    pub id: String,
    pub length: usize,
    pub date: Option<String>,
    pub evidence: Evidence,
    pub semantic: Option<Evidence>,
}

// Preserve the first three blended hits. Include the two strongest semantic
// candidates in the first five even if partial keyword matches crowded them out.
// Do this before pagination, independent of page size, with stable tie ordering.
pub fn merge(hits: &mut [Hit]) {
    if hits.len() <= 5 {
        return;
    }
    let mut semantic: Vec<_> = hits
        .iter()
        .filter_map(|h| h.semantic.as_ref().map(|s| (s.score, h.id.as_str())))
        .collect();
    semantic.sort_by(|a, b| b.0.total_cmp(&a.0));
    let shortlist: Vec<_> = semantic.iter().take(2).map(|v| v.1.to_owned()).collect();
    for (rank, id) in shortlist.iter().enumerate() {
        let pos = hits.iter().position(|h| h.id == *id).unwrap();
        let dest = 3 + rank;
        if pos > dest {
            hits[pos].evidence = hits[pos].semantic.take().unwrap();
            hits[dest..=pos].rotate_right(1);
        }
    }
}
