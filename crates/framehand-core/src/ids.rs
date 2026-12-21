//! Short, stable IDs such as `clip_8f2` (plan section 5), so agents can refer
//! to objects cheaply. IDs grow a character when the short space gets crowded.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

/// Makes IDs that don't collide with a set of existing ones.
#[derive(Debug, Clone)]
pub struct IdGen {
    seed: u64,
    counter: u64,
}

impl Default for IdGen {
    fn default() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Self::seeded(nanos ^ (std::process::id() as u64).rotate_left(32))
    }
}

impl IdGen {
    /// Deterministic generator, for tests and reproducible fixtures.
    pub fn seeded(seed: u64) -> Self {
        Self { seed, counter: 0 }
    }

    /// A new id `prefix_xxx` not in `taken`.
    pub fn next(&mut self, prefix: &str, taken: &HashSet<String>) -> String {
        let mut len = 3;
        loop {
            for _ in 0..64 {
                self.counter += 1;
                let mut h = DefaultHasher::new();
                (self.seed, self.counter).hash(&mut h);
                let hex = format!("{:016x}", h.finish());
                let id = format!("{prefix}_{}", &hex[..len]);
                if !taken.contains(&id) {
                    return id;
                }
            }
            len += 1;
        }
    }
}

/// True for ids that look like ours: `prefix_` then lowercase hex/alphanumerics.
pub fn is_valid_id(id: &str) -> bool {
    match id.split_once('_') {
        Some((p, rest)) => {
            !p.is_empty()
                && !rest.is_empty()
                && p.chars().all(|c| c.is_ascii_lowercase())
                && rest
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_and_short() {
        let mut g = IdGen::seeded(1);
        let mut taken = HashSet::new();
        for _ in 0..2000 {
            let id = g.next("clip", &taken);
            assert!(is_valid_id(&id), "{id}");
            assert!(taken.insert(id));
        }
        // 4096 three-char ids exist; 2000 still mostly fit in 3 or 4 chars.
        assert!(taken.iter().all(|i| i.len() <= "clip_".len() + 4));
    }

    #[test]
    fn deterministic() {
        let t = HashSet::new();
        assert_eq!(
            IdGen::seeded(7).next("trk", &t),
            IdGen::seeded(7).next("trk", &t)
        );
    }
}
