//! Small xorshift generator, hashing and the shuffle bag.

use std::time::{SystemTime, UNIX_EPOCH};

/// xorshift64* generator.
#[derive(Debug)]
pub(crate) struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Self(mix(seed) | 1)
    }
}

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize % n.max(1)
    }
}

/// Deterministic scrambling of a number.
pub(crate) fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Deterministic number in 0.0..1.0 for a particle and one of its traits.
pub(crate) fn unit(index: u64, salt: u64) -> f32 {
    (mix(index.wrapping_mul(0x0010_0000_01b3).wrapping_add(salt)) >> 40) as f32
        / (1u64 << 24) as f32
}

/// What is on stage for one kind, and what is left to show.
#[derive(Debug, Default)]
pub(crate) struct Picker {
    pub(crate) current: Option<String>,
    pub(crate) pinned: bool,
    bag: Vec<String>,
}

impl Picker {
    /// Moves to another name, without repeating until all were seen.
    pub(crate) fn next<'a>(&mut self, rng: &mut Rng, names: impl Iterator<Item = &'a String>) {
        if self.pinned {
            return;
        }
        if self.bag.is_empty() {
            self.bag = names.cloned().collect();
            for i in (1..self.bag.len()).rev() {
                self.bag.swap(i, rng.below(i + 1));
            }
        }
        // The name on stage must not come out twice in a row.
        let last = self.bag.len().saturating_sub(1);
        if last > 0 && self.bag.last() == self.current.as_ref() {
            let other = rng.below(last);
            self.bag.swap(last, other);
        }
        if let Some(name) = self.bag.pop() {
            self.current = Some(name);
        }
    }
}

#[cfg(test)]
mod tests;
