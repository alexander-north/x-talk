//! Independent lexical and semantic candidates, collapsed by record.
use super::{
    history::{unsegmented, Part},
    model::{Model, Vector},
};
use std::{collections::HashMap, ops::Range};

/// Words considered together for keyword coverage. Short consecutive turns share a passage.
const PASSAGE: usize = 80;
/// Overlapping word windows compared by meaning. An averaged vector blurs in longer text.
const WINDOW: usize = 24;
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
        Self { terms, semantic }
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
        let text = |s: &Span| -> Vec<&str> {
            parts[s.part].tokens[s.words.clone()]
                .iter()
                .map(String::as_str)
                .collect()
        };
        let words = passage.iter().flat_map(text).collect::<Vec<_>>();
        let overlap = self
            .terms
            .iter()
            .filter(|t| t.position(&words).is_some())
            .count();
        // One incidental word in a multi-term query is weak evidence.
        if self.enabled() && self.terms.len() > 2 && overlap == 1 && similarity < 0.20 {
            return;
        }
        let required = passage
            .iter()
            .find_map(|s| phrases.get(&s.part).map(|word| (s.part, *word)));
        // Quote the turn that shares the most terms, from the first of them.
        let shared = || {
            let mut found = (0, passage[0].part, passage[0].words.start);
            for s in passage {
                let words = text(s);
                let at: Vec<_> = self
                    .terms
                    .iter()
                    .filter_map(|t| t.position(&words))
                    .collect();
                if at.len() > found.0 {
                    found = (at.len(), s.part, s.words.start + at.iter().min().unwrap());
                }
            }
            (found.1, found.2)
        };
        if overlap > 0 {
            let coverage = overlap as f32 / self.terms.len() as f32;
            best.lexical(coverage, similarity, || required.unwrap_or_else(shared));
        }
        if let Some((score, part, word)) = near {
            best.semantic(score, required.unwrap_or((part, word)));
        }
    }
}

#[derive(Default)]
pub struct Candidates {
    lexical: Option<(f32, usize, usize)>,
    pub semantic: Option<(f32, usize, usize)>,
}
impl Candidates {
    pub fn lexical(&mut self, coverage: f32, similarity: f32, at: impl FnOnce() -> (usize, usize)) {
        // Suppress isolated weak overlaps in long questions. A high cosine
        // score can still qualify a window independently of its wording.
        if coverage >= 0.25 || similarity >= 0.2 {
            let score = 0.55 * coverage + similarity.max(0.);
            if self.lexical.is_none_or(|v| score > v.0) {
                let (part, word) = at();
                self.lexical = Some((score, part, word))
            }
        }
    }
    fn semantic(&mut self, similarity: f32, (part, word): (usize, usize)) {
        if similarity >= MIN_SIMILARITY && self.semantic.is_none_or(|v| similarity > v.0) {
            self.semantic = Some((similarity, part, word));
        }
    }
    pub fn winner(&self) -> Option<(f32, usize, usize)> {
        match (self.lexical, self.semantic) {
            (Some(a), Some(b)) if b.0 > a.0 => Some(b),
            (Some(a), _) => Some(a),
            (_, b) => b,
        }
    }
}

pub struct Hit {
    pub id: String,
    pub length: usize,
    pub date: Option<String>,
    pub evidence: (f32, usize, usize),
    pub semantic: Option<(f32, usize, usize)>,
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
        .filter_map(|h| h.semantic.map(|s| (s.0, h.id.as_str())))
        .collect();
    semantic.sort_by(|a, b| b.0.total_cmp(&a.0));
    let shortlist: Vec<_> = semantic.iter().take(2).map(|v| v.1.to_owned()).collect();
    for (rank, id) in shortlist.iter().enumerate() {
        let pos = hits.iter().position(|h| h.id == *id).unwrap();
        let dest = 3 + rank;
        if pos > dest {
            hits[pos].evidence = hits[pos].semantic.unwrap();
            hits[dest..=pos].rotate_right(1);
        }
    }
}
