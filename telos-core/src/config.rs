//! Hyperparameters of the method, mirroring `rrsi/config.py` (paper Appendix).
//!
//! Units: `S` in [0,1], `C` = mean policy tokens per trial, `delta_c` is RELATIVE,
//! so `beta0 = 0.10` means "10% more tokens for free" and `beta1 = 40` means
//! "each +1pp of S buys +40%".

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RrsiConfig {
    // horizon and estimator
    pub t_rounds: usize,
    pub k: usize,
    pub m: usize,
    // proposal side
    pub b_min: usize,
    pub b_max: usize,
    pub w: usize,
    pub m_draft: usize,
    // selection side
    pub delta: Option<f64>,
    pub delta_z: f64,
    pub beta0: f64,
    pub beta1: f64,
    pub w_s: f64,
    pub w_c: f64,
    pub w_n: f64,
    pub n_prune: usize,
    // engineering knobs
    pub repair_rounds: usize,
    pub invalid_missing_frac: f64,
    pub n_fail_traces: usize,
    pub n_success_traces: usize,
    pub eval_parallel: usize,
    pub proposer_model: String,
    pub analyst_model: String,
    pub critic_model: String,
    pub policy_model: String,
}

impl Default for RrsiConfig {
    fn default() -> Self {
        Self {
            t_rounds: 20,
            k: 2,
            m: 2,
            b_min: 1,
            b_max: 4,
            w: 3,
            m_draft: 1,
            delta: None,
            delta_z: 2.0,
            beta0: 0.10,
            beta1: 40.0,
            w_s: 100.0,
            w_c: 15.0,
            w_n: 0.5,
            n_prune: 4,
            repair_rounds: 5,
            invalid_missing_frac: 0.15,
            n_fail_traces: 22,
            n_success_traces: 6,
            eval_parallel: 1,
            proposer_model: "deepseek/deepseek-chat".into(),
            analyst_model: "deepseek/deepseek-chat".into(),
            critic_model: "deepseek/deepseek-chat".into(),
            policy_model: "deepseek/deepseek-chat".into(),
        }
    }
}

impl RrsiConfig {
    /// Load from a TOML file. Unknown keys are a hard error naming the key
    /// (W30 T1): the previous silent-ignore behaviour was finding #2 in
    /// `docs/study/config-ux.md` and MUST NOT return.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| anyhow::anyhow!("parse {}: {e}", path.display()))
    }

    pub fn delta_or(&self, fallback: f64) -> f64 {
        self.delta.unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_reference() {
        let c = RrsiConfig::default();
        assert_eq!(c.t_rounds, 20);
        assert_eq!(c.b_max, 4);
        assert!((c.beta0 - 0.10).abs() < 1e-12);
        assert!(c.delta.is_none());
    }

    #[test]
    fn partial_json_fills_defaults() {
        let c: RrsiConfig = serde_json::from_str(r#"{"t_rounds": 6, "delta": 0.017}"#).unwrap();
        assert_eq!(c.t_rounds, 6);
        assert_eq!(c.delta, Some(0.017));
        assert_eq!(c.k, 2);
    }

    #[test]
    fn unknown_key_is_a_hard_error() {
        // Finding #2: a typo must NOT fall back to the default silently.
        let err = serde_json::from_str::<RrsiConfig>(r#"{"t_roundss": 6}"#).unwrap_err();
        assert!(err.to_string().contains("t_roundss"), "{err}");
    }

    #[test]
    fn toml_load_round_trips_and_rejects_unknown() {
        let dir = std::env::temp_dir().join(format!("intent-rrsi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.toml");
        std::fs::write(&good, "t_rounds = 7\nbeta0 = 0.2\n").unwrap();
        let c = RrsiConfig::load(&good).unwrap();
        assert_eq!(c.t_rounds, 7);
        assert!((c.beta0 - 0.2).abs() < 1e-12);
        let bad = dir.join("bad.toml");
        std::fs::write(&bad, "t_roundss = 7\n").unwrap();
        let err = RrsiConfig::load(&bad).unwrap_err().to_string();
        assert!(err.contains("t_roundss"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
