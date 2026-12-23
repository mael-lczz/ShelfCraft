//! Tables indexées par identifiant. Les identifiants se suivent : un calcul d'une instruction les
//! disperse assez, là où celui de Rust, fait pour des clés hostiles, coûte plus que la recherche.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    fn write_u64(&mut self, n: u64) {
        // Les bits du haut comptent autant que ceux du bas dans les tables de Rust.
        self.0 = (self.0 ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(26);
    }
    fn write_i64(&mut self, n: i64) {
        self.write_u64(n as u64);
    }
}

pub type IdMap<T> = HashMap<i64, T, BuildHasherDefault<IdHasher>>;
pub type IdSet = HashSet<i64, BuildHasherDefault<IdHasher>>;
