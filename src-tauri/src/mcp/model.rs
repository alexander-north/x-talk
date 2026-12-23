//! Pinned English Potion weights. A single normalized sum of WordPiece vectors per window.
use super::digest;
#[cfg(feature = "desktop")]
use super::Error;
use std::{collections::HashMap, path::Path};
const FILES: [(&str, usize, &str); 2] = [
    (
        "vocab.txt",
        219690,
        "1394523a67ddd404a825428018c0582a6998bcfa044ecbcbf1f4d71adb94c61c",
    ),
    (
        "model.safetensors",
        30236760,
        "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2",
    ),
];
#[cfg(feature = "desktop")]
pub async fn install(dir: &Path) -> Result<(), Error> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|_| "Network unavailable")?;
    let mut parts = Vec::new();
    for (name, size, hash) in FILES {
        let url=format!("https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/{name}");
        let mut response = client
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| "Model download failed")?;
        let mut bytes = Vec::with_capacity(size);
        while let Some(chunk) = response.chunk().await.map_err(|_| "Interrupted download")? {
            if bytes.len() + chunk.len() > size {
                return Err("Unexpected download size");
            }
            bytes.extend_from_slice(&chunk);
        }
        if digest(&bytes) != hash {
            return Err("Model verification failed");
        }
        parts.push((name, bytes));
    }
    for (name, bytes) in parts {
        std::fs::write(dir.join(name), bytes).map_err(|_| "Unable to save model")?
    }
    Ok(())
}
pub struct Model {
    vocab: HashMap<String, usize>,
    weights: Vec<f32>,
}
pub type Vector = [f32; 256];
/// A stored vector in a quarter of the space. Rounding moves a similarity by under 0.01.
pub struct Packed {
    scale: f32,
    values: [i8; 256],
}
impl Packed {
    pub fn new(vector: &Vector) -> Self {
        let scale = vector.iter().fold(1e-10_f32, |m, x| m.max(x.abs())) / 127.;
        Self {
            scale,
            values: vector.map(|x| (x / scale).round() as i8),
        }
    }
    pub fn dot(&self, other: &Vector) -> f32 {
        let sum: f32 = self
            .values
            .iter()
            .zip(other)
            .map(|(a, b)| f32::from(*a) * b)
            .sum();
        sum * self.scale
    }
}
impl Model {
    pub fn load(dir: &Path) -> Option<Self> {
        let read = |(name, size, hash): (&str, usize, &str)| {
            let p = dir.join(name);
            if p.metadata().ok()?.len() != size as u64 {
                return None;
            }
            let b = std::fs::read(p).ok()?;
            (digest(&b) == hash).then_some(b)
        };
        let vocab = String::from_utf8(read(FILES[0])?)
            .ok()?
            .lines()
            .enumerate()
            .map(|(i, w)| (w.to_owned(), i))
            .collect();
        // The verified file has an 88-byte header and 29,528 little-endian f32 rows.
        let weights = read(FILES[1])?[88..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        Some(Self { vocab, weights })
    }
    // A string composed solely of unknown fragments can have a plausible but
    // arbitrary vector. Keep literal lookup available for these identifiers.
    pub fn knows(&self, word: &str) -> bool {
        self.vocab.contains_key(word)
    }
    pub fn encode<'w>(&self, words: impl IntoIterator<Item = &'w String>) -> Vector {
        let mut out = [0.; 256];
        for word in words {
            if word.len() > 100 {
                continue;
            }
            let mut rest = word.as_str();
            while !rest.is_empty() {
                let token = rest
                    .char_indices()
                    .map(|(i, c)| i + c.len_utf8())
                    .rev()
                    .find_map(|n| {
                        let t = &rest[..n];
                        let idx = if rest.len() == word.len() {
                            self.vocab.get(t)
                        } else {
                            self.vocab.get(&format!("##{t}"))
                        };
                        idx.map(|i| (n, i * 256))
                    });
                let Some((n, start)) = token else { break };
                for (x, v) in out.iter_mut().zip(&self.weights[start..start + 256]) {
                    *x += v
                }
                rest = &rest[n..];
            }
        }
        let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-10);
        for x in &mut out {
            *x /= norm
        }
        out
    }
}
