//! Single-account Antigravity integration through Google's official `agy` CLI.
use smooth_core::agent_accounts::{Account, Provider, Status, Usage};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ACCOUNT_ID: &str = "antigravity-cli";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const HIDE_WINDOW: u32 = 0x0800_0000;

fn accounts_file(data: &Path) -> PathBuf {
    data.join("agent-accounts.json")
}

pub fn list(data: &Path) -> Vec<Account> {
    smooth_core::store::load(&accounts_file(data))
}

fn cli() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("AGY_CLI_PATH").map(PathBuf::from).filter(|path| path.is_file()) {
        return Ok(path);
    }
    if let Some(path) = std::env::var_os("LOCALAPPDATA") {
        let installed = PathBuf::from(path).join("agy").join("bin").join("agy.exe");
        if installed.is_file() {
            return Ok(installed);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("agy.exe");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("Google Antigravity CLI (agy) was not found. Install the official CLI and restart Smooth.".into())
}

fn command(path: &Path, args: &[&str]) -> Result<std::process::Child, String> {
    Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(HIDE_WINDOW)
        .spawn()
        .map_err(|error| format!("Could not start Google Antigravity CLI: {error}"))
}

fn wait_for(child: &mut std::process::Child, timeout: Duration, label: &str) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("Could not wait for {label}: {error}"))? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{label} timed out."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn signed_in(path: &Path) -> Result<bool, String> {
    let mut child = command(path, &["login", "--status"])?;
    let status = wait_for(&mut child, REQUEST_TIMEOUT, "Antigravity sign-in status check")?;
    Ok(status.success())
}

fn login(path: &Path) -> Result<(), String> {
    if signed_in(path)? {
        return Ok(());
    }
    let mut child = command(path, &["login"])?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("Could not wait for Antigravity sign-in: {error}"))? {
            if !status.success() {
                return Err("Antigravity sign-in was cancelled or failed. Retry from Smooth.".into());
            }
            return if signed_in(path)? { Ok(()) } else { Err("Antigravity sign-in finished, but the CLI reports no authenticated account.".into()) };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Antigravity sign-in timed out after five minutes.".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn usage_json(path: &Path) -> Result<serde_json::Value, String> {
    let mut child = Command::new(path)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(HIDE_WINDOW)
        .spawn()
        .map_err(|error| format!("Could not run Antigravity quota check: {error}"))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Antigravity did not open its quota response stream.".into());
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(1024 * 1024 + 1).read_to_end(&mut bytes).map(|_| bytes)
    });
    let status = wait_for(&mut child, REQUEST_TIMEOUT, "Antigravity quota check");
    let bytes = reader.join().map_err(|_| "Could not read Antigravity quota response.".to_string())?.map_err(|error| format!("Could not read Antigravity quota response: {error}"))?;
    if !status?.success() {
        return Err("Antigravity quota check failed. The account may be signed out, offline, or on a plan without CLI quota data.".into());
    }
    if bytes.len() > 1024 * 1024 {
        return Err("Antigravity returned an oversized quota response.".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "Antigravity returned an unexpected response to `agy usage --json`.".into())
}

pub fn add(data: &Path) -> Result<Account, String> {
    let existing = list(data);
    if existing.iter().any(|account| account.provider == Provider::Antigravity) {
        return Err("Antigravity CLI supports one shared signed-in account on this machine. Remove it before connecting another account.".into());
    }
    let path = cli()?;
    login(&path)?;
    // Authentication can succeed even when the plan does not expose quota data.
    let response = usage_json(&path).ok();
    let email = response.as_ref().and_then(|value| value.get("email")).and_then(serde_json::Value::as_str).filter(|email| !email.is_empty()).map(str::to_owned);
    let account = Account { provider: Provider::Antigravity, id: ACCOUNT_ID.into(), display_name: email.clone().unwrap_or_else(|| "Antigravity account".into()), email, avatar_url: None };
    let mut all = existing;
    all.push(account.clone());
    smooth_core::store::save(&accounts_file(data), &all).map_err(|error| format!("Signed in, but Smooth could not save the Antigravity account: {error}"))?;
    Ok(account)
}

pub fn remove(data: &Path, id: &str) -> Result<(), String> {
    let mut all = list(data);
    if !all.iter().any(|account| account.provider == Provider::Antigravity && account.id == id) {
        return Err("Antigravity account was not found.".into());
    }
    all.retain(|account| !(account.provider == Provider::Antigravity && account.id == id));
    smooth_core::store::save(&accounts_file(data), &all).map_err(|error| format!("Smooth could not save the account list: {error}"))
}

fn checked_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs() as i64)
}

pub fn get_usage(account: &Account) -> Usage {
    let checked = checked_now();
    let result = (|| {
        let path = cli()?;
        if !signed_in(&path)? {
            return Err("Antigravity account has expired or is signed out. Remove it and add it again.".to_string());
        }
        let response = usage_json(&path)?;
        let email = response.get("email").and_then(serde_json::Value::as_str);
        if account.email.as_deref().is_some_and(|expected| email.is_none_or(|found| !expected.eq_ignore_ascii_case(found))) {
            return Err("The shared Antigravity CLI account changed. Remove it and connect it again.".into());
        }
        Ok(response)
    })();
    match result {
        Ok(value) => smooth_core::agent_accounts::antigravity_usage(&value, checked),
        Err(error) => Usage { status: Status::Error(error), last_checked: Some(checked), ..Usage::unavailable("", Some(checked)) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_account_list_does_not_create_files_or_start_cli() {
        let root = std::env::temp_dir().join(format!("smooth-agy-{}", checked_now()));
        std::fs::create_dir_all(&root).unwrap();
        assert!(list(&root).is_empty());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }
}
