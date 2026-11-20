//! The credential resolver (T1). Rules (`docs/ARCHITECTURE.md` §5):
//!
//! 1. Environment variables take precedence.
//! 2. A configured `intent.toml` source is preferred over a foreign store.
//! 3. Reading another application's credential store (OpenCode's `auth.json`)
//!    is **explicit opt-in** per session.
//! 4. The source used per request is logged as provenance:
//!    `provider=X source=Y`.

use std::path::{Path, PathBuf};

use crate::types::AgentError;

/// A resolved credential and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub key: String,
    /// `env:<VAR>` | `intent.toml` | `auth.json`
    pub source: String,
}

impl Resolved {
    /// The normative provenance line for this credential.
    pub fn provenance(&self, provider: &str) -> String {
        format!("provider={provider} source={}", self.source)
    }
}

/// Explicit per-session authorization for the resolver.
#[derive(Clone, Debug, Default)]
pub struct ResolverOptIn {
    /// Allow reading OpenCode's `auth.json`. Off by default; never silently.
    pub allow_auth_json: bool,
    /// Path to `intent.toml` if one should be consulted.
    pub intent_toml: Option<PathBuf>,
}

/// Resolve a provider credential: env → intent.toml → auth.json (opt-in).
pub fn resolve(
    provider: &str,
    env_keys: &[&str],
    auth_name: &str,
    opt_in: &ResolverOptIn,
) -> Result<Resolved, AgentError> {
    if let Some(found) = from_env(env_keys) {
        return Ok(found);
    }
    if let Some(found) = from_intent_toml(provider, opt_in) {
        return Ok(found);
    }
    if opt_in.allow_auth_json {
        if let Some(found) = from_auth_json(auth_name) {
            return Ok(found);
        }
    }
    Err(AgentError::Usage(format!(
        "no credential for provider {provider:?}: tried {} (env), {} (auth.json is opt-in \
         and {}); set one or configure providers.{provider}.api_key in intent.toml",
        env_keys.join(", "),
        if opt_in.allow_auth_json {
            "allowed but had no entry"
        } else {
            "was NOT opted into"
        },
        match &opt_in.intent_toml {
            Some(p) => format!("intent.toml at {} had no entry", p.display()),
            None => "no intent.toml was given".to_string(),
        }
    )))
}

fn from_env(env_keys: &[&str]) -> Option<Resolved> {
    for name in env_keys {
        if let Ok(v) = std::env::var(name) {
            if !v.trim().is_empty() {
                return Some(Resolved {
                    key: v,
                    source: format!("env:{name}"),
                });
            }
        }
    }
    None
}

fn from_intent_toml(provider: &str, opt_in: &ResolverOptIn) -> Option<Resolved> {
    let path: &Path = opt_in.intent_toml.as_ref()?;
    let text = std::fs::read_to_string(path).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    let key = value
        .get("providers")?
        .get(provider)?
        .get("api_key")?
        .as_str()?
        .to_string();
    if key.trim().is_empty() {
        return None;
    }
    Some(Resolved {
        key,
        source: "intent.toml".into(),
    })
}

fn from_auth_json(auth_name: &str) -> Option<Resolved> {
    let home = std::env::var_os("HOME")?;
    let path = PathBuf::from(home).join(".local/share/opencode/auth.json");
    if !path.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let key = v.get(auth_name)?.get("key")?.as_str()?.to_string();
    if key.trim().is_empty() {
        return None;
    }
    Some(Resolved {
        key,
        source: "auth.json".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Env and HOME are process-global: every test that touches them takes
    /// this lock, and every helper that sets them restores the old value.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvVar {
        name: &'static str,
        saved: Option<String>,
    }
    impl EnvVar {
        fn set(name: &'static str, value: Option<&str>) -> Self {
            let saved = std::env::var(name).ok();
            match value {
                Some(v) => std::env::set_var(name, v),
                None => std::env::remove_var(name),
            }
            Self { name, saved }
        }
    }
    impl Drop for EnvVar {
        fn drop(&mut self) {
            match self.saved.take() {
                Some(v) => std::env::set_var(self.name, v),
                None => std::env::remove_var(self.name),
            }
        }
    }

    fn toml_dir(map: &[(&str, &str)]) -> (tempfile_like::Dir, PathBuf) {
        let dir = tempfile_like::Dir::new();
        let body: String = map
            .iter()
            .map(|(k, v)| format!("[providers.deepseek]\n{k} = \"{v}\"\n"))
            .collect();
        let path = dir.path().join("intent.toml");
        std::fs::write(&path, body).expect("write toml");
        (dir, path)
    }

    /// Minimal temp-dir helper (no extra dependency).
    mod tempfile_like {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU64, Ordering};

        static N: AtomicU64 = AtomicU64::new(0);

        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let n = N.fetch_add(1, Ordering::Relaxed);
                let p = std::env::temp_dir().join(format!(
                    "telos-agent-cred-{}-{}",
                    std::process::id(),
                    n
                ));
                std::fs::create_dir_all(&p).expect("mkdir");
                Self(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    const KEYS: &[&str] = &["DEEPSEEK_API_KEY"];

    #[test]
    fn env_takes_precedence_over_everything() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _e = EnvVar::set("DEEPSEEK_API_KEY", Some("env-key"));
        let (dir, toml_path) = toml_dir(&[("api_key", "toml-key")]);
        let _d = dir;
        let got = resolve(
            "deepseek",
            KEYS,
            "deepseek",
            &ResolverOptIn {
                allow_auth_json: true,
                intent_toml: Some(toml_path),
            },
        )
        .expect("resolve");
        assert_eq!(got.key, "env-key");
        assert_eq!(got.source, "env:DEEPSEEK_API_KEY");
        assert_eq!(
            got.provenance("deepseek"),
            "provider=deepseek source=env:DEEPSEEK_API_KEY"
        );
    }

    #[test]
    fn intent_toml_beats_auth_json() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _e = EnvVar::set("DEEPSEEK_API_KEY", None);
        let real_home = std::env::var_os("HOME");
        let home = tempfile_like::Dir::new();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        std::fs::write(
            home.path().join(".local/share/opencode/auth.json"),
            r#"{"deepseek": {"type": "api", "key": "auth-key"}}"#,
        )
        .unwrap();
        std::env::set_var("HOME", home.path());
        let (tdir, toml_path) = toml_dir(&[("api_key", "toml-key")]);
        let _td = tdir;
        let got = resolve(
            "deepseek",
            KEYS,
            "deepseek",
            &ResolverOptIn {
                allow_auth_json: true,
                intent_toml: Some(toml_path),
            },
        )
        .expect("resolve");
        assert_eq!(got.key, "toml-key");
        assert_eq!(got.source, "intent.toml");
        // restore HOME before the temp dir drops
        match real_home {
            Some(h) => std::env::set_var("HOME", h),
            None => std::env::remove_var("HOME"),
        }
    }

    #[test]
    fn auth_json_requires_explicit_opt_in() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _e = EnvVar::set("DEEPSEEK_API_KEY", None);
        let real_home = std::env::var_os("HOME");
        let home = tempfile_like::Dir::new();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        std::fs::write(
            home.path().join(".local/share/opencode/auth.json"),
            r#"{"deepseek": {"type": "api", "key": "auth-key"}}"#,
        )
        .unwrap();
        std::env::set_var("HOME", home.path());

        let denied = resolve("deepseek", KEYS, "deepseek", &ResolverOptIn::default())
            .expect_err("must not read a foreign store without opt-in");
        assert!(denied.to_string().contains("opt-in"), "{denied}");

        let allowed = resolve(
            "deepseek",
            KEYS,
            "deepseek",
            &ResolverOptIn {
                allow_auth_json: true,
                ..Default::default()
            },
        )
        .expect("opted in");
        assert_eq!(allowed.key, "auth-key");
        assert_eq!(allowed.source, "auth.json");
        assert_eq!(
            allowed.provenance("deepseek"),
            "provider=deepseek source=auth.json"
        );

        match real_home {
            Some(h) => std::env::set_var("HOME", h),
            None => std::env::remove_var("HOME"),
        }
    }

    #[test]
    fn empty_env_falls_through() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _e = EnvVar::set("DEEPSEEK_API_KEY", Some("   "));
        let err =
            resolve("deepseek", KEYS, "deepseek", &ResolverOptIn::default()).expect_err("empty");
        assert!(err.to_string().contains("no credential"), "{err}");
    }
}
