//! Spec section 9 rule 1, enforced: the pure crates never touch floats, hash maps, clocks or
//! threads. Bevy, wgpu, OpenXR and networking crates stay out of their manifests.

use std::path::Path;

const PURE: [&str; 5] = [
    "seed-core",
    "seed-format",
    "seed-gen",
    "seed-chain",
    "seed-crypto",
];
const BANNED_CODE: [&str; 8] = [
    "f32",
    "f64",
    "HashMap",
    "HashSet",
    "SystemTime",
    "Instant",
    "thread::",
    "rand::",
];
const BANNED_DEPS: [&str; 6] = ["bevy", "wgpu", "openxr", "quinn", "tokio", "rand"];

fn rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn is_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(i, _)| {
        let before = line[..i].chars().last();
        let after = line[i + word.len()..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && (word.ends_with(':') || !ident(after))
    })
}

#[test]
fn pure_crates_have_no_nondeterministic_code_or_deps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    let mut violations = Vec::new();
    for krate in PURE {
        let dir = root.join(krate);
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        for dep in BANNED_DEPS {
            if manifest.lines().any(|l| l.trim_start().starts_with(dep)) {
                violations.push(format!("{krate}/Cargo.toml depends on {dep}"));
            }
        }
        let mut files = Vec::new();
        rs_files(&dir.join("src"), &mut files);
        for f in files {
            for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap();
                for word in BANNED_CODE {
                    if is_word(code, word) {
                        violations.push(format!("{}:{}: `{word}`", f.display(), n + 1));
                    }
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "determinism rule violations:\n{}",
        violations.join("\n")
    );
}
