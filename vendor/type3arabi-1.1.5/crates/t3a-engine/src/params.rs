//! `EngineParams` — every algorithmic constant (AGENTS.md R17, docs/03 §12).
//! Defaults below; the data file's `PARM` section overrides them after tuning (docs/04 §7).

#[derive(Clone, Debug, PartialEq)]
pub struct EngineParams {
    pub beam: usize,
    pub beam_oov: usize,
    pub prune_delta: f32,
    pub k_exact: usize,
    pub k_completion: usize,
    pub k_oov: usize,
    /// Seed-only mode (no lexicon) shows more OOV readings.
    pub k_oov_seed_only: usize,
    pub min_completion_len: usize,
    pub m_completion_seeds: usize,
    pub completion_node_budget: usize,
    pub gamma_completion: f32,
    pub p_gem: f32,
    pub p_waw_alif: f32,
    pub oov_penalty: f32,
    pub custom_bonus: f32,
    pub custom_lm: f32,
    pub unseen_dialect_lp: f32,
    pub dialect_eta: f32,
    pub dialect_floor: f32,
    pub user_half_life_days: f32,
    pub lambda_tm: f32,
    pub lambda_lm: f32,
    pub lambda_ctx: f32,
    pub lambda_usr: f32,
    pub lambda_chr: f32,
    pub max_candidates: usize,
    /// Longest Latin buffer the engine accepts for one word.
    pub max_buffer: usize,
    /// Share of the emphatic reading for a token-initial capital `T S D Z H` (docs/03 §3 step 2a):
    /// the rest goes to the plain (sentence-case) reading.
    pub p_initial_emphatic: f32,
    /// Probability of reading a consonant digraph (`th`, `sh`, `kh`, `gh`, `dh`) as two letters
    /// (docs/03 §4.6): `th` → ته pays `ln p_digraph_split` against `th` → ث.
    pub p_digraph_split: f32,
    /// An unconstrained (OOV) reading leads the list when it beats the best lexicon word by at least
    /// this margin (docs/03 §8). Off when infinite.
    pub oov_lead_margin: f32,
    /// A seed reading never scores below `seed_floor · P_seed` (docs/03 §4.7). 0 = off.
    pub seed_floor: f32,
    /// Kanmli: dialect-distinct prior. With a fixed profile (its dialect has π ≥ 0.5), a lexicon word
    /// gets `distinct_bonus · clamp(lp[d] − max_{other} lp, 0, distinct_cap)` added to its LM log-prob:
    /// words typical of the profile's dialect (Darija والو, لاباس) beat words shared with or typical of
    /// other varieties. 0 = off (upstream behaviour); Kanmli uses 0.25 (measured, vendor/README.md).
    pub distinct_bonus: f32,
    pub distinct_cap: f32,
}

impl Default for EngineParams {
    fn default() -> Self {
        Self {
            beam: 96,
            beam_oov: 32,
            prune_delta: 12.0,
            k_exact: 12,
            k_completion: 2,
            k_oov: 2,
            k_oov_seed_only: 5,
            min_completion_len: 3,
            m_completion_seeds: 6,
            completion_node_budget: 256,
            gamma_completion: 0.9,
            p_gem: 0.75,
            p_waw_alif: 0.25,
            oov_penalty: 4.0,
            custom_bonus: 1.0,
            custom_lm: -9.0,
            unseen_dialect_lp: -18.0,
            dialect_eta: 0.35,
            dialect_floor: 0.02,
            user_half_life_days: 90.0,
            lambda_tm: 1.0,
            lambda_lm: 0.8,
            lambda_ctx: 0.6,
            lambda_usr: 1.5,
            lambda_chr: 0.35,
            max_candidates: 21,
            max_buffer: 48,
            p_initial_emphatic: 0.8,
            p_digraph_split: 0.5,
            oov_lead_margin: 9.0,
            seed_floor: 0.25,
            distinct_bonus: 0.25,
            distinct_cap: 3.0,
        }
    }
}

impl EngineParams {
    pub fn merge_toml(&mut self, text: &str) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "beam" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.beam = val.clamp(1, 1024);
                        }
                    }
                    "beam_oov" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.beam_oov = val.clamp(1, 1024);
                        }
                    }
                    "prune_delta" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.prune_delta = val.max(0.0);
                            }
                        }
                    }
                    "k_exact" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.k_exact = val.min(256);
                        }
                    }
                    "k_completion" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.k_completion = val.min(256);
                        }
                    }
                    "k_oov" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.k_oov = val.min(256);
                        }
                    }
                    "gamma_completion" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.gamma_completion = val;
                            }
                        }
                    }
                    "p_gem" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val > 0.0 {
                                self.p_gem = val.min(1.0);
                            }
                        }
                    }
                    "p_waw_alif" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val > 0.0 {
                                self.p_waw_alif = val.min(1.0);
                            }
                        }
                    }
                    "oov_penalty" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.oov_penalty = val;
                            }
                        }
                    }
                    "custom_bonus" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.custom_bonus = val;
                            }
                        }
                    }
                    "custom_lm" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.custom_lm = val;
                            }
                        }
                    }
                    "unseen_dialect_lp" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.unseen_dialect_lp = val;
                            }
                        }
                    }
                    "dialect_eta" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.dialect_eta = val;
                            }
                        }
                    }
                    "dialect_floor" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.dialect_floor = val.min(1.0);
                            }
                        }
                    }
                    "user_half_life_days" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.user_half_life_days = val;
                            }
                        }
                    }
                    "lambda_tm" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.lambda_tm = val;
                            }
                        }
                    }
                    "lambda_lm" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.lambda_lm = val;
                            }
                        }
                    }
                    "lambda_ctx" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.lambda_ctx = val;
                            }
                        }
                    }
                    "lambda_usr" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.lambda_usr = val;
                            }
                        }
                    }
                    "lambda_chr" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.lambda_chr = val;
                            }
                        }
                    }
                    "max_candidates" => {
                        if let Ok(val) = v.parse::<usize>() {
                            self.max_candidates = val.clamp(1, 256);
                        }
                    }
                    "p_initial_emphatic" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.p_initial_emphatic = val.min(1.0);
                            }
                        }
                    }
                    "p_digraph_split" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.p_digraph_split = val.min(1.0);
                            }
                        }
                    }
                    "distinct_bonus" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.distinct_bonus = val;
                            }
                        }
                    }
                    "distinct_cap" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.distinct_cap = val;
                            }
                        }
                    }
                    "seed_floor" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() && val >= 0.0 {
                                self.seed_floor = val.min(1.0);
                            }
                        }
                    }
                    "oov_lead_margin" => {
                        if let Ok(val) = v.parse::<f32>() {
                            if val.is_finite() {
                                self.oov_lead_margin = val;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
