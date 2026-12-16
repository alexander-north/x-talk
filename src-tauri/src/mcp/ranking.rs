//! Independent lexical and semantic candidates, collapsed by record.
use super::{
    history::Part,
    model::{Model, Vector},
};

pub(super) const PASSAGE: usize = 80;
const MIN_SIMILARITY: f32 = 0.32;

// Keep names, negations and time words. Only trim framing in a topic,
// never in a phrase constraint or a statistics request.
pub fn focus(mut words: Vec<String>) -> Vec<String> {
    if words.len() < 2 {
        return words;
    }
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
    const STOP: &[&str] = &[
        "a", "an", "and", "or", "the", "of", "to", "is", "was", "in", "for", "on", "it", "with",
        "i", "we", "you", "my", "that", "this", "are", "at", "from", "be", "by",
    ];
    let mut terms = Vec::new();
    for word in &words {
        if !STOP.contains(&word.as_str()) && !terms.contains(word) {
            terms.push(word.clone());
        }
    }
    if terms.is_empty() {
        words
    } else {
        terms
    }
}

pub struct Topic<'a> {
    pub terms: Vec<String>,
    semantic: Option<(&'a Model, Vector)>,
}
impl<'a> Topic<'a> {
    pub fn new(words: Vec<String>, model: Option<&'a Model>) -> Self {
        let terms = focus(words);
        let semantic = model
            .filter(|m| m.recognizes(&terms))
            .map(|m| (m, m.encode(&terms)));
        Self { terms, semantic }
    }

    pub fn enabled(&self) -> bool {
        self.semantic.is_some()
    }

    pub(super) fn similarity(&self, vector: &Vector) -> f32 {
        self.semantic
            .as_ref()
            .map_or(0., |(_, q)| vector.iter().zip(q).map(|(a, b)| a * b).sum())
    }
    pub fn consider(
        &self,
        part: &mut Part,
        index: usize,
        exact: Option<usize>,
        best: &mut Candidates,
    ) {
        if self.terms.is_empty() {
            best.offer(1., 0., index, exact.unwrap_or(0));
            return;
        }
        for (i, chunk) in part.tokens.chunks(PASSAGE).enumerate() {
            let overlap = self.terms.iter().filter(|w| chunk.contains(w)).count();
            let similarity = if let Some((model, _)) = &self.semantic {
                if part.vectors.len() <= i {
                    part.vectors.push(model.encode(chunk));
                }
                self.similarity(&part.vectors[i])
            } else {
                0.
            };
            // One incidental word in a multi-term query is weak evidence.
            if self.enabled() && self.terms.len() > 2 && overlap == 1 && similarity < 0.20 {
                continue;
            }
            let word = chunk
                .iter()
                .position(|w| self.terms.contains(w))
                .unwrap_or(0);
            best.offer(
                overlap as f32 / self.terms.len() as f32,
                similarity,
                index,
                exact.unwrap_or(i * PASSAGE + word),
            );
        }
    }
}

#[derive(Default)]
pub struct Candidates {
    lexical: Option<(f32, usize, usize)>,
    pub semantic: Option<(f32, usize, usize)>,
}
impl Candidates {
    fn offer(&mut self, coverage: f32, similarity: f32, part: usize, word: usize) {
        // Suppress isolated weak overlaps in long questions. A high cosine
        // score can still qualify a passage independently of its wording.
        if coverage >= 0.25 || (coverage > 0. && similarity >= 0.2) {
            let score = 0.55 * coverage + similarity.max(0.);
            if self.lexical.is_none_or(|v| score > v.0) {
                self.lexical = Some((score, part, word))
            }
        }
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
