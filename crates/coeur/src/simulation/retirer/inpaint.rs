// SPDX-FileCopyrightText: 2026 ArtCraft Team and the PhotoCraft contributors
// SPDX-License-Identifier: MIT
// Repris de PhotoCraft (github.com/storytold/photocraft, e3a4bb5, crates/algo/src/inpaint.rs) ; seul le générateur `Rng` est gardé (sans `skip`).

#[derive(Clone)]
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    /// A generator whose sequence is fixed by `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    /// The next value of the SplitMix64 sequence.
    pub(crate) fn next(&mut self) -> u64 {
        {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
    }
    /// Uniform integer in `lo..=hi`.
    pub(crate) fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next() % (hi - lo + 1) as u64) as i32
    }
}
