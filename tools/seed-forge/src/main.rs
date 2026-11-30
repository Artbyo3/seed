//! seed-forge "a torchlit stone watchtower split by a cracked wall with wooden crates"
//!     [--out seeds/forged.json] [--no-fallback] [--dry-run] [--from-response saved.json]
//!
//! Auth: ANTHROPIC_API_KEY, or an `ant auth login` profile (read via `ant auth print-credentials`).

use seed_forge::*;
use serde_json::Value;
use std::process::ExitCode;

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// `(header, value)` pairs for authentication.
fn auth() -> Result<Vec<(&'static str, String)>, String> {
    if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
        if !key.is_empty() {
            return Ok(vec![("x-api-key", key)]);
        }
    }
    let out = std::process::Command::new("ant")
        .args(["auth", "print-credentials", "--access-token"])
        .output()
        .map_err(|_| "no credentials: set ANTHROPIC_API_KEY or run `ant auth login`".to_string())?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || token.is_empty() {
        return Err("no credentials: set ANTHROPIC_API_KEY or run `ant auth login`".into());
    }
    Ok(vec![
        ("authorization", format!("Bearer {token}")),
        ("anthropic-beta", "oauth-2025-04-20".into()),
    ])
}

fn call(body: &Value, fallback: bool) -> Result<Value, ForgeError> {
    let mut req = ureq::post(API_URL)
        .set("content-type", "application/json")
        .set("anthropic-version", API_VERSION);
    let mut betas = Vec::new();
    for (k, v) in auth().map_err(ForgeError::Api)? {
        if k == "anthropic-beta" {
            betas.push(v);
        } else {
            req = req.set(k, &v);
        }
    }
    if fallback {
        betas.push(FALLBACK_BETA.into());
    }
    if !betas.is_empty() {
        req = req.set("anthropic-beta", &betas.join(","));
    }
    match req.send_json(body.clone()) {
        Ok(resp) => resp.into_json().map_err(|e| ForgeError::Api(e.to_string())),
        Err(ureq::Error::Status(code, resp)) => Err(ForgeError::Api(format!(
            "HTTP {code}: {}",
            resp.into_string().unwrap_or_default()
        ))),
        Err(e) => Err(ForgeError::Api(e.to_string())),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fallback = !args.iter().any(|a| a == "--no-fallback");
    // The prompt is the first argument that is neither a flag nor a flag's value.
    let mut prompt = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "--from-response" => i += 1,
            a if a.starts_with("--") => {}
            a => {
                prompt.get_or_insert(a.to_string());
            }
        }
        i += 1;
    }

    let response = if let Some(path) = arg(&args, "--from-response") {
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                eprintln!("seed-forge: {path}: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        let Some(prompt) = prompt else {
            eprintln!("usage: seed-forge \"<description>\" [--out file.json] [--no-fallback] [--dry-run] [--from-response saved.json]");
            return ExitCode::from(2);
        };
        let body = request_body(&prompt, fallback);
        if args.iter().any(|a| a == "--dry-run") {
            println!("{}", serde_json::to_string_pretty(&body).unwrap());
            return ExitCode::SUCCESS;
        }
        match call(&body, fallback) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("seed-forge: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    match seed_from_response(&response) {
        Ok(seed) => {
            let json = seed.to_json();
            match arg(&args, "--out") {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, &json) {
                        eprintln!("seed-forge: writing {path}: {e}");
                        return ExitCode::FAILURE;
                    }
                    eprintln!("wrote {path} (seed hash {})", seed.hash());
                }
                None => println!("{json}"),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("seed-forge: {e}");
            ExitCode::FAILURE
        }
    }
}
