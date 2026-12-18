//! Palette Library: search and similarity. Owner: E8.
//!
//! A [`Library`] holds palettes in insertion order with an id index and a cached similarity
//! signature (eight Oklab samples of the gradient, plan 3.21). [`Library::builtin`] loads the
//! curated palettes (`assets/palettes/curated.json`) followed by the 2,400 generated ones.

use std::collections::HashMap;

use crate::error::{ColorError, Result};
use crate::generator;
use crate::gradient::SIGNATURE_SAMPLES;
use crate::oklab::Oklab;
use crate::palette::{Palette, from_tpal_json};

/// The curated palette file, compiled in.
pub const CURATED_JSON: &str = include_str!("../../../assets/palettes/curated.json");

/// Parse the compiled-in curated palettes.
pub fn curated() -> Result<Vec<Palette>> {
    from_tpal_json(CURATED_JSON)
}

type Signature = [Oklab; SIGNATURE_SAMPLES];

/// Distance between two signatures: mean Euclidean Oklab distance of the eight samples.
pub fn signature_distance(a: &Signature, b: &Signature) -> f32 {
    let s: f32 = a.iter().zip(b).map(|(x, y)| x.distance(*y)).sum();
    s / SIGNATURE_SAMPLES as f32
}

/// An ordered palette collection with search and similarity.
#[derive(Clone, Debug, Default)]
pub struct Library {
    palettes: Vec<Palette>,
    sigs: Vec<Signature>,
    by_id: HashMap<String, usize>,
}

impl Library {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Curated palettes, then the generated set (about 2,520 palettes).
    pub fn builtin() -> Result<Self> {
        let mut lib = Self::new();
        lib.add_all(curated()?)?;
        lib.add_all(generator::generate_all())?;
        Ok(lib)
    }

    /// Add a palette (normalised first); refuses a duplicate id. Returns its index.
    pub fn add(&mut self, mut p: Palette) -> Result<usize> {
        p.normalize()?;
        if self.by_id.contains_key(&p.id) {
            return Err(ColorError::DuplicateId(p.id));
        }
        let i = self.palettes.len();
        self.by_id.insert(p.id.clone(), i);
        self.sigs.push(p.signature());
        self.palettes.push(p);
        Ok(i)
    }

    /// Add several palettes; stops at the first error (earlier ones stay added).
    pub fn add_all(&mut self, ps: impl IntoIterator<Item = Palette>) -> Result<()> {
        for p in ps {
            self.add(p)?;
        }
        Ok(())
    }

    /// Replace the palette with the same id, or add it when the id is new. Returns its index.
    pub fn upsert(&mut self, mut p: Palette) -> Result<usize> {
        p.normalize()?;
        match self.by_id.get(&p.id) {
            Some(&i) => {
                self.sigs[i] = p.signature();
                self.palettes[i] = p;
                Ok(i)
            }
            None => self.add(p),
        }
    }

    /// Remove by id; later palettes move up one place.
    pub fn remove(&mut self, id: &str) -> Option<Palette> {
        let i = self.by_id.remove(id)?;
        self.sigs.remove(i);
        let p = self.palettes.remove(i);
        for (j, q) in self.palettes.iter().enumerate().skip(i) {
            self.by_id.insert(q.id.clone(), j);
        }
        Some(p)
    }

    /// Palette by id.
    pub fn get(&self, id: &str) -> Option<&Palette> {
        self.index_of(id).map(|i| &self.palettes[i])
    }

    /// Index of an id.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// All palettes in order.
    pub fn palettes(&self) -> &[Palette] {
        &self.palettes
    }

    /// Number of palettes.
    pub fn len(&self) -> usize {
        self.palettes.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.palettes.is_empty()
    }

    /// Every tag with the number of palettes carrying it, sorted by tag.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut m: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for p in &self.palettes {
            for t in &p.tags {
                *m.entry(t.as_str()).or_default() += 1;
            }
        }
        m.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    /// Text and tag search. Every palette must carry all `tags` (case-insensitive). Each
    /// whitespace-separated word of `query` must match the palette: an equal tag scores 3, a
    /// word of the name starting with it 2, a substring of the name, id or description 1.
    /// Results are indices sorted by score (highest first), then by library order. An empty
    /// query returns every palette with the tags, in library order.
    pub fn search(&self, query: &str, tags: &[&str]) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut hits: Vec<(u32, usize)> = Vec::new();
        'pal: for (i, p) in self.palettes.iter().enumerate() {
            if !tags.iter().all(|t| p.has_tag(t)) {
                continue;
            }
            let name = p.name.to_lowercase();
            let id = p.id.to_lowercase();
            let desc = p.description.to_lowercase();
            let mut score = 0;
            for w in &words {
                let s = if p.tags.iter().any(|t| t == w) {
                    3
                } else if name
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|nw| nw.starts_with(w.as_str()))
                {
                    2
                } else if name.contains(w.as_str())
                    || id.contains(w.as_str())
                    || desc.contains(w.as_str())
                {
                    1
                } else {
                    continue 'pal;
                };
                score += s;
            }
            hits.push((score, i));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().map(|(_, i)| i).collect()
    }

    /// The `k` palettes most similar to `target` (signature distance), as `(index, distance)`
    /// sorted by distance, ties by library order. A palette in the library is its own first
    /// result (distance 0).
    pub fn similar(&self, target: &Palette, k: usize) -> Vec<(usize, f32)> {
        let sig = target.signature();
        self.similar_to_signature(&sig, k)
    }

    /// Like [`Library::similar`] for a palette of this library, by id.
    pub fn similar_to_id(&self, id: &str, k: usize) -> Option<Vec<(usize, f32)>> {
        let i = self.index_of(id)?;
        Some(self.similar_to_signature(&self.sigs[i], k))
    }

    fn similar_to_signature(&self, sig: &Signature, k: usize) -> Vec<(usize, f32)> {
        let mut d: Vec<(usize, f32)> = self
            .sigs
            .iter()
            .enumerate()
            .map(|(i, s)| (i, signature_distance(sig, s)))
            .collect();
        d.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        d.truncate(k);
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient::Gradient;
    use crate::oklab::Rgba;

    fn pal(id: &str, name: &str, tags: &[&str], a: &str, b: &str) -> Palette {
        let g = Gradient::two(
            Rgba::from_hex(a).expect("hex"),
            Rgba::from_hex(b).expect("hex"),
        );
        let mut p = Palette::new(id, name, g);
        p.tags = tags.iter().map(|s| s.to_string()).collect();
        p
    }

    fn small() -> Library {
        let mut l = Library::new();
        l.add(pal(
            "a",
            "Desert noon",
            &["desert", "warm"],
            "#c09060",
            "#f0e0c0",
        ))
        .expect("ok");
        l.add(pal(
            "b",
            "Glacier blue",
            &["ice", "cold"],
            "#203040",
            "#e0f0ff",
        ))
        .expect("ok");
        l.add(pal(
            "c",
            "Warm stone",
            &["rock", "warm"],
            "#605040",
            "#c0b0a0",
        ))
        .expect("ok");
        l
    }

    #[test]
    fn add_get_remove_upsert() {
        let mut l = small();
        assert_eq!(l.len(), 3);
        assert!(!l.is_empty());
        assert!(matches!(
            l.add(pal("a", "x", &[], "#000", "#fff")),
            Err(ColorError::DuplicateId(_))
        ));
        assert_eq!(l.get("b").map(|p| p.name.as_str()), Some("Glacier blue"));
        assert_eq!(l.index_of("c"), Some(2));
        assert_eq!(l.remove("b").map(|p| p.id), Some("b".to_string()));
        assert_eq!(l.index_of("c"), Some(1));
        assert!(l.remove("b").is_none());
        let i = l
            .upsert(pal("c", "Cold stone", &[], "#405060", "#a0b0c0"))
            .expect("ok");
        assert_eq!((i, l.palettes()[1].name.as_str()), (1, "Cold stone"));
        assert_eq!(
            l.upsert(pal("d", "New", &[], "#000", "#fff")).expect("ok"),
            2
        );
        assert_eq!(l.similar_to_id("c", 1).expect("id")[0].0, 1);
        l.add_all(vec![pal("e", "E", &[], "#000", "#fff")])
            .expect("ok");
        assert_eq!(l.len(), 4);
        assert!(Library::new().is_empty());
    }

    #[test]
    fn search_text_and_tags() {
        let l = small();
        assert_eq!(l.search("", &[]), vec![0, 1, 2]);
        assert_eq!(l.search("", &["warm"]), vec![0, 2]);
        assert_eq!(l.search("warm", &[]), vec![0, 2]); // both tag hits, order kept
        assert_eq!(l.search("stone", &[]), vec![2]);
        assert_eq!(l.search("GLAC", &[]), vec![1]);
        assert_eq!(l.search("warm st", &[]), vec![2]);
        assert!(l.search("nothing", &[]).is_empty());
        assert!(l.search("desert", &["cold"]).is_empty());
        assert_eq!(l.tags()[0], ("cold".to_string(), 1));
        assert!(l.tags().contains(&("warm".to_string(), 2)));
    }

    #[test]
    fn similarity_self_first_and_ordered() {
        let l = small();
        for (i, p) in l.palettes().iter().enumerate() {
            let r = l.similar(p, 3);
            assert_eq!(r[0], (i, 0.0));
            assert!(r.windows(2).all(|w| w[0].1 <= w[1].1));
        }
        // the two warm ones are closer to each other than to the glacier
        let r = l.similar_to_id("a", 3).expect("id");
        assert_eq!(r[1].0, 2);
        assert!(l.similar_to_id("zz", 3).is_none());
        let s = l.palettes()[0].signature();
        assert_eq!(signature_distance(&s, &s), 0.0);
    }

    #[test]
    fn curated_set_loads() {
        let c = curated().expect("curated parses");
        assert!(
            (110..=140).contains(&c.len()),
            "{} curated palettes",
            c.len()
        );
        assert!(
            c.iter()
                .all(|p| p.source == crate::palette::PaletteSource::Curated)
        );
        assert!(
            c.iter()
                .all(|p| p.gradient.len() >= 2 && !p.tags.is_empty())
        );
    }

    #[test]
    fn builtin_library_similarity_returns_itself_first() {
        let l = Library::builtin().expect("builtin");
        assert_eq!(l.len(), curated().expect("c").len() + 2400);
        for i in 0..l.len() {
            let r = l.similar(&l.palettes()[i], 2);
            assert_eq!(r[0], (i, 0.0), "palette {}", l.palettes()[i].id);
            assert!(r[1].1 > 0.0, "{} has a twin", l.palettes()[i].id);
        }
        assert!(!l.search("alpine", &[]).is_empty());
        assert!(!l.search("", &["generated", "basalt"]).is_empty());
    }
}
