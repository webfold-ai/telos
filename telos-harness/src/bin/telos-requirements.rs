//! Check trusted, normalized scenario results. This reader grants no authority.
//! See docs/requirement-evidence.md for the trust boundary.
use std::{
    collections::BTreeMap,
    env, fs,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use telos_pure_core::hash::sha256_hex;
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}
fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn positive(s: &str) -> Result<u64, &'static str> {
    s.parse().ok().filter(|n| *n > 0).ok_or("invalid counter")
}
fn check(
    workspace: &str,
    target: &str,
    baseline: &str,
    evidence: &str,
    now: u64,
) -> Result<Vec<String>, &'static str> {
    if !token(workspace) || !digest(target) {
        return Err("invalid scope");
    }
    let mut lines = baseline.lines();
    if lines.next() != Some(format!("requirements-v1\t{workspace}").as_str()) {
        return Err("wrong baseline");
    }
    let mut required = BTreeMap::new();
    let mut versions = BTreeMap::new();
    for line in lines {
        let f: Vec<_> = line.split('\t').collect();
        if f.len() != 9 || !f.iter().all(|x| token(x)) || !digest(f[2]) || !digest(f[3]) {
            return Err("invalid requirement");
        }
        let version = (
            positive(f[1])?,
            f[2],
            f[3],
            positive(f[7])?,
            positive(f[8])?,
        );
        if versions.insert(f[0], version).is_some_and(|v| v != version) {
            return Err("mixed versions");
        }
        if required
            .insert((f[0], f[5]), (f[3], f[4], f[6], version.3, version.4))
            .is_some()
        {
            return Err("duplicate requirement case");
        }
    }
    if required.is_empty() {
        return Err("empty baseline");
    }
    let mut runs = BTreeMap::new();
    for line in evidence.lines() {
        let f: Vec<_> = line.split('\t').collect();
        if f.len() != 10
            || !f.iter().all(|x| token(x))
            || f[0] != workspace
            || !digest(f[1])
            || !digest(f[3])
            || !digest(f[9])
        {
            return Err("invalid or foreign evidence");
        }
        let k = (f[2], f[5]);
        if !required.contains_key(&k)
            || runs
                .insert(k, (f[1], f[3], f[4], positive(f[6])?, f[7], f[8], f[9]))
                .is_some()
        {
            return Err("unexpected or duplicate result");
        }
    }
    let mut report = vec![];
    for (k, (binding, engine, want, ttl, since)) in required {
        let reason = match runs.get(&k) {
            None => "MISSING",
            Some(&(subject, rev, runner, at, status, actual, _)) => {
                if subject != target {
                    "TARGET_CHANGED"
                } else if rev != binding {
                    "REQUIREMENT_CHANGED"
                } else if runner != engine {
                    "WRONG_ENGINE"
                } else if at < since {
                    "PREDATES_APPROVAL"
                } else if at > now {
                    "FUTURE"
                } else if now - at >= ttl {
                    "EXPIRED"
                } else if status != "ok" {
                    "RUN_ERROR"
                } else if actual != want {
                    "REGRESSION"
                } else {
                    "PASS"
                }
            }
        };
        let artifact = runs.get(&k).map_or("-", |r| r.6);
        report.push(format!("{reason}\t{}\t{}\t{artifact}", k.0, k.1));
    }
    Ok(report)
}
fn main() -> ExitCode {
    let args: Vec<_> = env::args().collect();
    if args.len() != 7 {
        eprintln!("usage: telos-requirements WORKSPACE TARGET_SHA256 BASELINE BASELINE_SHA256 RESULTS ARTIFACT_DIR");
        return ExitCode::from(2);
    }
    let (Ok(base), Ok(runs), Ok(now)) = (
        fs::read_to_string(&args[3]),
        fs::read_to_string(&args[5]),
        SystemTime::now().duration_since(UNIX_EPOCH),
    ) else {
        return ExitCode::from(2);
    };
    if sha256_hex(base.as_bytes()) != args[4] {
        eprintln!("baseline digest mismatch");
        return ExitCode::from(2);
    }
    match check(&args[1], &args[2], &base, &runs, now.as_secs()) {
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Ok(rows) => {
            for line in runs.lines() {
                let (prefix, reference) = line.rsplit_once('\t').expect("checked row");
                let path = std::path::Path::new(&args[6]).join(reference);
                let Ok(bytes) = fs::read(path) else {
                    eprintln!("missing artifact {reference}");
                    return ExitCode::from(2);
                };
                let header = format!("{prefix}\n");
                if bytes.len() <= header.len()
                    || !bytes.starts_with(header.as_bytes())
                    || sha256_hex(&bytes) != reference
                {
                    eprintln!("invalid artifact {reference}");
                    return ExitCode::from(2);
                }
            }
            let ok = rows.iter().all(|r| r.starts_with("PASS\t"));
            for row in rows {
                println!("{row}")
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denial_requires_successful_execution() {
        let h = "a".repeat(64);
        let base = format!("requirements-v1\tw\nr\t1\t{h}\t{h}\tcedar\tread\tdeny\t10\t5\n");
        let run = format!("w\t{h}\tr\t{h}\tcedar\tread\t10\tok\tdeny\t{h}\n");
        assert!(
            check("w", &h, &base.replace("\t5\n", "\t11\n"), &run, 19).unwrap()[0]
                .starts_with("PREDATES_APPROVAL")
        );
        let test = |s: &str, t| check("w", &h, &base, s, t);
        for (data, t, expected) in [
            (run.clone(), 19, "PASS"),
            (run.clone(), 20, "EXPIRED"),
            (run.clone(), 9, "FUTURE"),
            (run.replace("ok", "error"), 19, "RUN_ERROR"),
            (run.replace("deny", "allow"), 19, "REGRESSION"),
            (run.replace("cedar", "opa"), 19, "WRONG_ENGINE"),
            (String::new(), 19, "MISSING"),
            (run.replacen(&h, &"b".repeat(64), 1), 19, "TARGET_CHANGED"),
        ] {
            assert_eq!(
                test(&data, t).unwrap()[0].split('\t').next(),
                Some(expected)
            )
        }
        assert!(test(&run.repeat(2), 19).is_err());
        assert!(test(&run.replace("w\t", "x\t"), 19).is_err());
        assert!(check("w", &h, &base.repeat(2), "", 19).is_err());
    }
}
