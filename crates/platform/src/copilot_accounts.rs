//! GitHub Copilot account sessions and quota reads through the pinned official SDK.
use github_copilot_sdk::rpc::{Account as CopilotSavedAccount, AccountLogoutOptions};
use github_copilot_sdk::{CliProgram, Client, ClientMode, ClientOptions, RuntimeConnection, SpawnedProcessOptions};
use smooth_core::agent_accounts::{Account, Provider, Status, Usage};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::runtime::Runtime;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .thread_name("Smooth Copilot SDK")
                .build()
                .map_err(|error| format!("Could not start the Copilot SDK runtime: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn account_file(data: &Path) -> PathBuf {
    data.join("agent-accounts.json")
}

pub fn list(data: &Path) -> Vec<Account> {
    smooth_core::store::load(&account_file(data))
}

fn profile(data: &Path, id: &str) -> PathBuf {
    data.join("agent-profiles").join("copilot").join(id)
}

fn copilot_cli() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("COPILOT_CLI_PATH").map(PathBuf::from).filter(|path| path.is_file()) {
        return Ok(path);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        for name in ["copilot.exe", "copilot.cmd", "copilot.bat", "copilot"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let installed = PathBuf::from(local).join("GitHubCopilotCLI").join("copilot.exe");
        if installed.is_file() {
            return Ok(installed);
        }
    }
    Err("GitHub Copilot CLI was not found. Install the official Copilot CLI, or add its install directory to PATH, then restart Smooth.".into())
}

fn verify_cli(path: &Path) -> Result<(), String> {
    // This check also runs during quota refresh. A console window would steal
    // focus from the AI limits panel when Smooth runs as a GUI application.
    let output = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|error| format!("Could not run GitHub Copilot CLI at {}: {error}", path.display()))?;
    if !output.status.success() {
        return Err(format!("GitHub Copilot CLI at {} did not return a version successfully.", path.display()));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if version.is_empty() {
        return Err(format!("GitHub Copilot CLI at {} returned an empty version.", path.display()));
    }
    Ok(())
}

fn start_client(path: &Path, home: &Path) -> Result<Client, String> {
    verify_cli(path)?;
    std::fs::create_dir_all(home).map_err(|error| format!("Could not create the isolated Copilot profile: {error}"))?;
    let process = SpawnedProcessOptions::new().with_program(CliProgram::Path(path.to_owned())).with_owned(|owned| owned.with_base_directory(home.to_owned()));
    let options = ClientOptions::new(ClientMode::CodingAgent).with_runtime(RuntimeConnection::for_spawned_stdio(process));
    runtime()?
        .block_on(async { tokio::time::timeout(REQUEST_TIMEOUT, Client::start(options)).await })
        .map_err(|_| "GitHub Copilot CLI timed out while starting the pinned SDK connection.".to_string())?
        .map_err(|error| format!("GitHub Copilot CLI is incompatible with pinned copilot-sdk 2.0.17-preview.12 or failed to start: {error}"))
}

fn saved_accounts(client: &Client) -> Result<Vec<CopilotSavedAccount>, String> {
    runtime()?
        .block_on(async { tokio::time::timeout(REQUEST_TIMEOUT, client.rpc().account().list()).await })
        .map_err(|_| "GitHub Copilot account lookup timed out.".to_string())?
        .map_err(|error| format!("GitHub Copilot account lookup failed: {error}"))
}

fn stop(client: Client) {
    if let Ok(runtime) = runtime() {
        let _ = runtime.block_on(async move { tokio::time::timeout(Duration::from_secs(5), client.stop()).await });
    }
}

fn recover_orphaned_profile(data: &Path, existing: &[Account]) -> Result<Option<Account>, String> {
    let profiles = data.join("agent-profiles").join("copilot");
    let entries = match std::fs::read_dir(&profiles) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not inspect isolated Copilot profiles: {error}")),
    };
    let cli = copilot_cli()?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("Could not inspect an isolated Copilot profile: {error}"))?;
        let metadata = entry.file_type().map_err(|error| format!("Could not inspect isolated Copilot profile {}: {error}", entry.file_name().to_string_lossy()))?;
        if !metadata.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if existing.iter().any(|account| account.provider == Provider::Copilot && account.id == id) {
            continue;
        }
        let client = start_client(&cli, &entry.path())?;
        let result = saved_accounts(&client);
        stop(client);
        let saved = result?;
        let Some(user) = saved.into_iter().find(|user| user.supports_inference) else {
            continue;
        };
        let login = user.login;
        if existing.iter().any(|account| account.provider == Provider::Copilot && account.display_name.eq_ignore_ascii_case(&login)) {
            continue;
        }
        return Ok(Some(Account { provider: Provider::Copilot, id, email: None, display_name: login, avatar_url: None }));
    }
    Ok(None)
}

pub fn add(data: &Path) -> Result<Account, String> {
    let cli = copilot_cli()?;
    verify_cli(&cli)?;
    let existing = list(data);
    if let Some(account) = recover_orphaned_profile(data, &existing)? {
        let mut all = existing;
        all.push(account.clone());
        smooth_core::store::save(&account_file(data), &all).map_err(|error| format!("Recovered the Copilot sign-in, but Smooth could not save the account list: {error}"))?;
        return Ok(account);
    }
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
    let id = format!("copilot-{nonce:x}");
    let home = profile(data, &id);
    std::fs::create_dir_all(&home).map_err(|error| format!("Could not create the isolated Copilot profile: {error}"))?;
    let mut child = Command::new(&cli)
        .arg("login")
        .env("COPILOT_HOME", &home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|error| format!("Could not start GitHub Copilot sign-in: {error}"))?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("Could not wait for GitHub Copilot sign-in: {error}"))? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("GitHub Copilot sign-in timed out after five minutes. Retry to start again.".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    if !status.success() {
        return Err("GitHub Copilot sign-in was cancelled or did not complete. Retry to try again.".into());
    }
    let client = start_client(&cli, &home)?;
    let result = (|| -> Result<Account, String> {
        let accounts = saved_accounts(&client)?;
        let user = accounts.iter().find(|account| account.supports_inference).ok_or_else(|| "GitHub Copilot sign-in completed, but the SDK found no usable saved Copilot account.".to_string())?;
        let login = user.login.as_str();
        if existing.iter().any(|account| account.provider == Provider::Copilot && account.display_name.eq_ignore_ascii_case(login)) {
            return Err("That GitHub Copilot account is already connected to Smooth.".into());
        }
        Ok(Account { provider: Provider::Copilot, id: id.clone(), email: None, display_name: login.to_owned(), avatar_url: None })
    })();
    stop(client);
    let account = result?;
    let mut all = existing;
    all.push(account.clone());
    smooth_core::store::save(&account_file(data), &all).map_err(|error| format!("Signed in, but Smooth could not save the Copilot account list: {error}"))?;
    Ok(account)
}

pub fn remove(data: &Path, id: &str) -> Result<(), String> {
    let mut all = list(data);
    let account = all.iter().find(|account| account.provider == Provider::Copilot && account.id == id).ok_or_else(|| "GitHub Copilot account was not found.".to_string())?;
    let home = profile(data, &account.id);
    let cli = copilot_cli()?;
    let client = start_client(&cli, &home)?;
    let result = (|| {
        let user = saved_accounts(&client)?
            .into_iter()
            .find(|user| user.supports_inference && user.login.eq_ignore_ascii_case(&account.display_name))
            .ok_or_else(|| "The GitHub Copilot session expired. Retry sign-in before removing this account.".to_string())?;
        runtime()?
            .block_on(async { tokio::time::timeout(REQUEST_TIMEOUT, client.rpc().account().logout_with_options(AccountLogoutOptions::new().account_id(user.account_id))).await })
            .map_err(|_| "GitHub Copilot sign-out timed out.".to_string())?
            .map_err(|error| format!("GitHub Copilot sign-out failed: {error}"))?;
        Ok::<_, String>(())
    })();
    stop(client);
    result?;
    all.retain(|item| item.id != id);
    smooth_core::store::save(&account_file(data), &all).map_err(|error| format!("Signed out, but Smooth could not save the Copilot account list: {error}"))?;
    let _ = std::fs::remove_dir_all(home);
    Ok(())
}

fn checked_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs() as i64)
}

pub fn get_usage(data: &Path, account: &Account) -> Usage {
    let checked = checked_now();
    let result = (|| {
        let cli = copilot_cli()?;
        let client = start_client(&cli, &profile(data, &account.id))?;
        let result = (|| {
            let user = saved_accounts(&client)?
                .into_iter()
                .find(|user| user.supports_inference && user.login.eq_ignore_ascii_case(&account.display_name))
                .ok_or_else(|| "The GitHub Copilot session expired or its account changed. Sign in again and retry.".to_string())?;
            let auth: serde_json::Value = runtime()?
                .block_on(async { tokio::time::timeout(REQUEST_TIMEOUT, client.call("account.getCurrentAuth", Some(serde_json::json!({})))).await })
                .map_err(|_| "GitHub Copilot account lookup timed out.".to_string())?
                .map_err(|error| format!("GitHub Copilot account lookup failed: {error}"))?;
            let info = &auth["authInfo"];
            let is_free = info["login"].as_str().is_some_and(|login| login.eq_ignore_ascii_case(&user.login)) && info["copilotUser"]["access_type_sku"].as_str() == Some("free_limited_copilot");
            runtime()?
                .block_on(async { tokio::time::timeout(REQUEST_TIMEOUT, client.call("account.getQuota", Some(serde_json::json!({ "accountId": user.account_id, "cachePolicy": "refresh" })))).await })
                .map_err(|_| "GitHub Copilot quota request timed out.".to_string())?
                .map_err(|error| format!("GitHub Copilot quota request failed: {error}"))
                .map(|quota| (quota, is_free))
        })();
        stop(client);
        result
    })();
    match result {
        Ok((value, is_free)) => smooth_core::agent_accounts::copilot_usage(&value, checked, is_free),
        Err(error) => Usage { status: Status::Error(error), last_checked: Some(checked), ..Usage::unavailable("", Some(checked)) },
    }
}

pub fn refresh(data: &Path, accounts: &[Account]) -> Vec<(String, Usage)> {
    std::thread::scope(|scope| {
        let tasks: Vec<_> = accounts
            .iter()
            .filter(|account| account.provider == Provider::Copilot)
            .map(|account| {
                let account = account.clone();
                let id = account.id.clone();
                (id, scope.spawn(move || get_usage(data, &account)))
            })
            .collect();
        tasks.into_iter().map(|(id, task)| (id, task.join().unwrap_or_else(|_| Usage::unavailable("Copilot quota refresh ended unexpectedly", Some(checked_now()))))).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_official_cli_starts_with_the_pinned_sdk_in_an_isolated_profile() {
        let Ok(cli) = copilot_cli() else { return };
        let root = std::env::temp_dir().join(format!("smooth-copilot-sdk-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let client = start_client(&cli, &root).unwrap();
        let result = saved_accounts(&client);
        stop(client);
        let _ = std::fs::remove_dir_all(root);
        assert!(result.is_ok(), "installed Copilot CLI did not respond to pinned protocol-4 SDK: {:?}", result.err());
    }
}
