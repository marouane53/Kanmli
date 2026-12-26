//! Kanmli: align a typed Latin word with an Arabic word through the engine's own rules, and the
//! user's spelling habits (personal rule counts learned from confirmed words) blended into the rule
//! scores as a bounded prior.
//!
//! Habits are derived from the user's confirmed choices (explicit picks and corrections), so they are
//! stored, evicted, exported, imported and wiped together with those choices: nothing else is kept.

use crate::alphabet;
use crate::dialect::Posterior;
use crate::normalize::LatinBuffer;
use crate::params::EngineParams;
use crate::seed::{EffRule, SeedTables, POS_F, POS_I, POS_M};
use std::collections::HashMap;

/// One step of an alignment: a Latin chunk at a position set read as an Arabic chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignStep {
    pub latin: Vec<char>,
    pub pos: u8,
    pub arabic: Vec<u8>,
    pub lp: f32,
}

fn pos_set(start: usize, end: usize, n: usize) -> u8 {
    let mut p = 0;
    if start == 0 {
        p |= POS_I;
    }
    if end == n {
        p |= POS_F;
    }
    if p == 0 {
        p = POS_M;
    }
    p
}

/// T3A codes with the hamza seat on alef folded (أ إ آ → ا): Arabizi does not encode it.
fn fold_alef(codes: &[u8]) -> Vec<u8> {
    let alef = alphabet::encode("ا").and_then(|v| v.first().copied());
    let seats: Vec<u8> = ["أ", "إ", "آ"]
        .iter()
        .filter_map(|s| alphabet::encode(s).and_then(|v| v.first().copied()))
        .collect();
    codes
        .iter()
        .map(|c| match alef {
            Some(a) if seats.contains(c) => a,
            _ => *c,
        })
        .collect()
}

/// The best way the engine's rules read `latin` as `arabic` (marks ignored, hamza-on-alef folded).
/// `None` when the rules cannot produce that word from that Latin.
pub fn align(
    seed: &SeedTables,
    params: &EngineParams,
    pi: &Posterior,
    latin: &str,
    arabic: &str,
) -> Option<(Vec<AlignStep>, f32)> {
    let mut buf = LatinBuffer::new();
    buf.set(latin);
    let syms: Vec<char> = buf.syms().to_vec();
    let codes = fold_alef(&alphabet::encode(&crate::arabic::strip_marks(arabic))?);
    let (n, m) = (syms.len(), codes.len());
    if n == 0 || m == 0 || n > 32 || m > 40 {
        return None;
    }
    // best[i][j]: (score, back (i, j), step)
    type BackPointer = (f32, usize, usize, AlignStep);
    let mut best: Vec<Vec<Option<BackPointer>>> = vec![vec![None; m + 1]; n + 1];
    let mut reach = vec![vec![false; m + 1]; n + 1];
    reach[0][0] = true;
    let mut score = vec![vec![f32::NEG_INFINITY; m + 1]; n + 1];
    score[0][0] = 0.0;
    for i in 0..n {
        for j in 0..=m {
            if !reach[i][j] {
                continue;
            }
            for len in 1..=4.min(n - i) {
                let chunk = &syms[i..i + len];
                let pos = pos_set(i, i + len, n);
                for r in crate::oov::rules_for(seed, params, pi, chunk, pos) {
                    let a = fold_alef(&r.arabic);
                    let end = j + a.len();
                    if end > m || codes[j..end] != a[..] {
                        continue;
                    }
                    let s = score[i][j] + r.lp;
                    if s > score[i + len][end] {
                        score[i + len][end] = s;
                        reach[i + len][end] = true;
                        best[i + len][end] = Some((
                            s,
                            i,
                            j,
                            AlignStep {
                                latin: chunk.to_vec(),
                                pos,
                                arabic: r.arabic.clone(),
                                lp: r.lp,
                            },
                        ));
                    }
                }
            }
        }
    }
    if !reach[n][m] {
        return None;
    }
    let mut steps = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 {
        let (_, pi_, pj, step) = best[i][j].clone()?;
        steps.push(step);
        i = pi_;
        j = pj;
    }
    steps.reverse();
    Some((steps, score[n][m]))
}

/// The steps of `fin` where the reading of a Latin span differs from `rejected`'s reading of that same
/// span (both alignments of the same Latin): what the user changed. Steps both words read alike
/// teach nothing about the user's habits and are left out.
pub fn disagreements(fin: &[AlignStep], rejected: &[AlignStep]) -> Vec<AlignStep> {
    let spans = |steps: &[AlignStep]| -> Vec<(usize, usize, Vec<u8>)> {
        let mut at = 0;
        steps
            .iter()
            .map(|s| {
                let span = (at, at + s.latin.len(), s.arabic.clone());
                at += s.latin.len();
                span
            })
            .collect()
    };
    let r = spans(rejected);
    spans(fin)
        .into_iter()
        .zip(fin.iter())
        .filter(|((a, b, ar), _)| !r.iter().any(|(x, y, ra)| x == a && y == b && ra == ar))
        .map(|(_, s)| s.clone())
        .collect()
}

/// The user's spelling habits: weighted counts of (Latin chunk, position set) → Arabic chunk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Habits {
    counts: HashMap<(Vec<char>, u8), HashMap<Vec<u8>, f32>>,
    /// Largest share of a chunk's probability the habits may take.
    pub beta_max: f32,
    /// Evidence (in counted alignments of that chunk) for which half of `beta_max` applies.
    pub k: f32,
}

impl Habits {
    pub fn new(beta_max: f32, k: f32) -> Self {
        Self {
            counts: HashMap::new(),
            beta_max,
            k,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    /// Count every step of an alignment with `weight`.
    pub fn add(&mut self, steps: &[AlignStep], weight: f32) {
        for s in steps {
            *self
                .counts
                .entry((s.latin.clone(), s.pos))
                .or_default()
                .entry(s.arabic.clone())
                .or_default() += weight;
        }
    }

    /// Blend the habits of `chunk` at `pos` into `rules`: `p' = (1 − β)·p + β·q`, where `q` is the
    /// habit distribution and `β = beta_max · N / (N + k)` grows with the evidence `N` but never
    /// exceeds `beta_max`. Readings the rules do not have are not added.
    pub fn blend(&self, chunk: &[char], pos: u8, rules: &mut [EffRule]) {
        if self.counts.is_empty() {
            return;
        }
        let Some(h) = self.counts.get(&(chunk.to_vec(), pos)) else {
            return;
        };
        let total: f32 = h.values().sum();
        if total <= 0.0 || self.beta_max <= 0.0 {
            return;
        }
        let beta = self.beta_max * total / (total + self.k.max(1e-3));
        for r in rules.iter_mut() {
            let q = h.get(&r.arabic).copied().unwrap_or(0.0) / total;
            let p = r.lp.exp();
            r.lp = ((1.0 - beta) * p + beta * q).max(1e-9).ln();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialect::{fixed_profile, Dialect};

    #[test]
    fn aligns_with_the_seed_rules() {
        let seed = SeedTables::builtin();
        let p = EngineParams::default();
        let pi = fixed_profile(Dialect::Mag);
        let (steps, _) = align(&seed, &p, &pi, "bared", "بارد").expect("alignment");
        let a: Vec<String> = steps.iter().map(|s| alphabet::decode(&s.arabic)).collect();
        assert_eq!(a.concat(), "بارد");
        assert!(steps
            .iter()
            .any(|s| s.latin == ['a'] && alphabet::decode(&s.arabic) == "ا"));
        assert!(align(&seed, &p, &pi, "bared", "كتاب").is_none());
        // Hamza on alef is not encoded by Arabizi.
        assert!(align(&seed, &p, &pi, "ana", "أنا").is_some());
    }

    #[test]
    fn blend_is_bounded() {
        let seed = SeedTables::builtin();
        let p = EngineParams::default();
        let pi = fixed_profile(Dialect::Mag);
        let mut h = Habits::new(0.3, 4.0);
        for _ in 0..1000 {
            let (steps, _) = align(&seed, &p, &pi, "bared", "بارد").unwrap();
            h.add(&steps, 1.0);
        }
        let a = alphabet::encode("ا").unwrap();
        let mut rules = vec![
            EffRule {
                arabic: a.clone(),
                lp: 0.1f32.ln(),
                flags: 0,
            },
            EffRule {
                arabic: Vec::new(),
                lp: 0.9f32.ln(),
                flags: 0,
            },
        ];
        h.blend(&['a'], POS_M, &mut rules);
        let pa = rules[0].lp.exp();
        let pe = rules[1].lp.exp();
        assert!(pa > 0.1 && pa < 0.1 * 0.7 + 0.3 + 1e-4, "{pa}");
        assert!(pe >= 0.9 * 0.7 - 1e-4, "{pe}");
    }
}
