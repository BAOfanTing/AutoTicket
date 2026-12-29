#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use autoticket_rs::config::normalize_version;
use autoticket_rs::constants::{get_config_path, CURRENT_VERSION, DEFAULT_UPDATE_URL};
use autoticket_rs::crypto::{build_signed_payload, decrypt_data2, NO_SIGN_KEYS};
use autoticket_rs::updater::is_valid_http_url;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn run_smoke_test(args: &[String]) -> Result<(), String> {
    let mut smoke_log: Option<PathBuf> = None;
    let mut expect_version: Option<String> = None;

    for arg in args {
        if let Some(v) = arg.strip_prefix("--smoke-log=") {
            smoke_log = Some(PathBuf::from(v));
        } else if let Some(v) = arg.strip_prefix("--expect-version=") {
            expect_version = Some(v.to_string());
        }
    }

    let check = (|| -> Result<(), String> {
        if !is_valid_http_url(DEFAULT_UPDATE_URL) {
            return Err(format!("Invalid DEFAULT_UPDATE_URL: {DEFAULT_UPDATE_URL}"));
        }
        if let Some(exp) = expect_version {
            let norm = normalize_version(&exp);
            if CURRENT_VERSION != norm {
                return Err(format!(
                    "Version mismatch: {CURRENT_VERSION} vs {norm}"
                ));
            }
        }
        let cfg_path = get_config_path();
        if cfg_path.as_os_str().is_empty() {
            return Err("Empty config path".to_string());
        }
        // Verify crypto primitives work end-to-end inside packaged binary
        let payload = build_signed_payload(
            vec![
                ("channel", Value::String("02".to_string())),
                ("login_name", Value::String("13800138000".to_string())),
            ],
            &["login_name"],
            NO_SIGN_KEYS,
        )?;
        if payload.get("sign").is_none() || payload.get("dec_key").is_none() {
            return Err("Crypto smoke check failed".to_string());
        }
        // Verify decrypt_data2 rejects invalid input cleanly without panic
        if decrypt_data2("short").is_ok() {
            return Err("Unexpected decrypt success on invalid input".to_string());
        }
        Ok(())
    })();

    match check {
        Ok(()) => {
            if let Some(path) = smoke_log {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = fs::create_dir_all(parent);
                    }
                }
                fs::write(&path, "OK\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        Err(err) => {
            if let Some(path) = smoke_log {
                let _ = fs::write(&path, format!("FAIL: {err}\n"));
            }
            Err(err)
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--smoke-test") {
        if let Err(err) = run_smoke_test(&args) {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }
    autoticket_rs::run();
}
