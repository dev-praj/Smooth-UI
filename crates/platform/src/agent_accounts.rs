//! Read-only Codex account integration. The official app-server owns its OAuth and keyring data.
use smooth_core::agent_accounts::{Account, Provider, Status, Usage};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

fn accounts_file(data: &Path) -> PathBuf {
    data.join("agent-accounts.json")
}

pub fn list(data: &Path) -> Vec<Account> {
    smooth_core::store::load(&accounts_file(data))
}

fn profile(data: &Path, id: &str) -> PathBuf {
    data.join("agent-profiles").join("codex").join(id)
}

fn config(home: &Path) -> Result<(), String> {
    std::fs::create_dir_all(home).map_err(|e| format!("Could not create the isolated Codex profile: {e}"))?;
    let path = home.join("config.toml");
    if !path.exists() {
        std::fs::write(&path, "cli_auth_credentials_store = \"keyring\"\nforced_login_method = \"chatgpt\"\n").map_err(|e| format!("Could not configure the isolated Codex profile: {e}"))?;
    }
    Ok(())
}

struct Server {
    child: Child,
    input: ChildStdin,
    messages: Receiver<serde_json::Value>,
    next_id: u64,
}

impl Server {
    fn start(home: &Path) -> Result<Self, String> {
        use std::os::windows::process::CommandExt;
        let mut child = Command::new("codex")
            .args(["app-server", "--stdio", "--forced-login-method", "chatgpt"])
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("Could not start Codex app-server: {e}"))?;
        let Some(input) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Codex app-server did not open its input stream.".into());
        };
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Codex app-server did not open its output stream.".into());
        };
        let (send, messages) = mpsc::channel();
        if let Err(error) = std::thread::Builder::new().name("Codex app-server output".into()).spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Ok(value) = serde_json::from_str(&line) {
                    if send.send(value).is_err() {
                        break;
                    }
                }
            }
        }) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Could not read Codex app-server responses: {error}"));
        }
        let mut server = Self { child, input, messages, next_id: 1 };
        server.request("initialize", serde_json::json!({"clientInfo": {"name": "smooth", "version": env!("CARGO_PKG_VERSION")}}))?;
        server.notify("initialized", serde_json::json!({}))?;
        Ok(server)
    }

    fn notify(&mut self, method: &str, params: serde_json::Value) -> Result<(), String> {
        let mut message = serde_json::json!({"method": method});
        if !params.as_object().is_some_and(serde_json::Map::is_empty) {
            message["params"] = params;
        }
        writeln!(self.input, "{message}").map_err(|e| format!("Could not send a request to Codex app-server: {e}"))
    }

    fn request(&mut self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = serde_json::json!({"id": id, "method": method});
        if !params.as_object().is_some_and(serde_json::Map::is_empty) {
            message["params"] = params;
        }
        writeln!(self.input, "{message}").map_err(|e| format!("Could not send a request to Codex app-server: {e}"))?;
        let deadline = std::time::Instant::now() + REQUEST_TIMEOUT;
        loop {
            let wait = deadline.saturating_duration_since(std::time::Instant::now());
            let response = self.messages.recv_timeout(wait).map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => format!("Codex app-server timed out during {method}."),
                mpsc::RecvTimeoutError::Disconnected => format!("Codex app-server ended during {method}."),
            })?;
            if response.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(error.get("message").and_then(serde_json::Value::as_str).unwrap_or("Codex app-server returned an unexpected error.").to_string());
            }
            return response.get("result").cloned().ok_or_else(|| format!("Codex app-server returned no result for {method}."));
        }
    }

    fn login(&mut self) -> Result<(), String> {
        let response = self.request("account/read", serde_json::json!({"refreshToken": false}))?;
        if account(&response).is_some() {
            return Ok(());
        }
        let started = self.request("account/login/start", serde_json::json!({"type": "chatgpt"}))?;
        let auth_url = started.get("authUrl").and_then(serde_json::Value::as_str).ok_or_else(|| "Codex app-server did not provide a sign-in URL.".to_string())?;
        let login_id = started.get("loginId").and_then(serde_json::Value::as_str).ok_or_else(|| "Codex app-server did not provide a sign-in ID.".to_string())?.to_string();
        if !super::util::open(auth_url) {
            let _ = self.request("account/login/cancel", serde_json::json!({"loginId": login_id}));
            return Err("Windows could not open the Codex sign-in page in the default browser.".into());
        }
        let deadline = std::time::Instant::now() + LOGIN_TIMEOUT;
        loop {
            let wait = deadline.saturating_duration_since(std::time::Instant::now());
            if wait.is_zero() {
                let _ = self.request("account/login/cancel", serde_json::json!({"loginId": login_id}));
                return Err("Codex sign-in timed out after five minutes.".into());
            }
            let message = self.messages.recv_timeout(wait.min(Duration::from_secs(1)));
            let Ok(message) = message else {
                if matches!(message, Err(mpsc::RecvTimeoutError::Disconnected)) {
                    return Err("Codex app-server ended before sign-in completed.".into());
                }
                continue;
            };
            if message.get("method").and_then(serde_json::Value::as_str) != Some("account/login/completed") {
                continue;
            }
            let params = message.get("params").unwrap_or(&message);
            if params.get("loginId").and_then(serde_json::Value::as_str) != Some(&login_id) {
                continue;
            }
            if params.get("success").and_then(serde_json::Value::as_bool) == Some(true) {
                return Ok(());
            }
            return Err(params.get("error").and_then(serde_json::Value::as_str).unwrap_or("Codex sign-in was cancelled or did not complete.").to_string());
        }
    }

    fn account(&mut self) -> Result<serde_json::Value, String> {
        let response = self.request("account/read", serde_json::json!({"refreshToken": true}))?;
        account(&response).cloned().ok_or_else(|| "Codex did not return a signed-in ChatGPT account. Sign in again and retry.".into())
    }

    fn usage(&mut self) -> Result<serde_json::Value, String> {
        self.request("account/rateLimits/read", serde_json::json!({}))
    }

    fn logout(&mut self) -> Result<(), String> {
        self.request("account/logout", serde_json::json!({})).map(|_| ())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn account(response: &serde_json::Value) -> Option<&serde_json::Value> {
    let account = response.get("account")?;
    (account.get("type").and_then(serde_json::Value::as_str) == Some("chatgpt")).then_some(account)
}

fn identity(id: String, response: &serde_json::Value) -> Result<Account, String> {
    let Some(info) = account(response) else { return Err("Codex did not return a signed-in ChatGPT account. Sign in again and retry.".into()) };
    let email = info.get("email").and_then(serde_json::Value::as_str).filter(|value| !value.is_empty()).map(str::to_owned);
    let display_name = info.get("workspaceName").and_then(serde_json::Value::as_str).filter(|value| !value.is_empty()).or(email.as_deref()).unwrap_or("Codex account").to_string();
    Ok(Account { provider: Provider::Codex, id, email, display_name, avatar_url: None })
}

fn profile_email(data: &Path, id: &str) -> Option<String> {
    let mut server = Server::start(&profile(data, id)).ok()?;
    let response = server.request("account/read", serde_json::json!({"refreshToken": false})).ok()?;
    account(&response)?.get("email")?.as_str().filter(|email| !email.is_empty()).map(str::to_owned)
}

pub fn add(data: &Path) -> Result<Account, String> {
    let existing = list(data);
    let existing_emails: Vec<_> =
        existing.iter().filter(|account| account.provider == Provider::Codex).filter_map(|account| account.email.clone().or_else(|| profile_email(data, &account.id))).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
    let id = format!("codex-{now:x}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let home = profile(data, &id);
    config(&home)?;
    let result = (|| {
        let mut server = Server::start(&home)?;
        server.login()?;
        let response = server.request("account/read", serde_json::json!({"refreshToken": true}))?;
        identity(id.clone(), &response)
    })();
    let account = result?;
    if account.email.as_ref().is_some_and(|email| existing_emails.iter().any(|current| current.eq_ignore_ascii_case(email))) {
        if let Ok(mut server) = Server::start(&home) {
            let _ = server.logout();
        }
        return Err("That Codex account is already connected to Smooth.".into());
    }
    let mut all = existing;
    all.push(account.clone());
    if let Err(error) = smooth_core::store::save(&accounts_file(data), &all) {
        if let Ok(mut server) = Server::start(&home) {
            let _ = server.logout();
        }
        return Err(format!("Signed in, but Smooth could not save the account list: {error}"));
    }
    Ok(all.pop().unwrap_or(account))
}

pub fn add_copilot(data: &Path) -> Result<Account, String> {
    super::copilot_accounts::add(data)
}

pub fn add_antigravity(data: &Path) -> Result<Account, String> {
    super::antigravity_accounts::add(data)
}

pub fn remove(data: &Path, id: &str) -> Result<(), String> {
    let mut all = list(data);
    let Some(account) = all.iter().find(|a| a.provider == Provider::Codex && a.id == id) else { return Err("Codex account was not found.".into()) };
    let home = profile(data, &account.id);
    let mut server = Server::start(&home)?;
    server.logout()?;
    all.retain(|a| a.id != id);
    smooth_core::store::save(&accounts_file(data), &all).map_err(|e| format!("Codex signed out, but Smooth could not save the account list: {e}"))
}

pub fn remove_copilot(data: &Path, id: &str) -> Result<(), String> {
    super::copilot_accounts::remove(data, id)
}

pub fn remove_antigravity(data: &Path, id: &str) -> Result<(), String> {
    super::antigravity_accounts::remove(data, id)
}

fn checked_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs() as i64)
}

pub fn get_usage(data: &Path, account: &Account) -> Usage {
    let checked = checked_now();
    let result = (|| {
        let home = profile(data, &account.id);
        let mut server = Server::start(&home)?;
        let response = server.account()?;
        let email = response.get("email").and_then(serde_json::Value::as_str);
        if account.email.as_deref().is_some_and(|expected| email.is_some_and(|found| !expected.eq_ignore_ascii_case(found))) {
            return Err("The Codex account in this profile changed. Remove it and connect it again.".to_string());
        }
        server.usage()
    })();
    match result {
        Ok(value) => smooth_core::agent_accounts::codex_usage(&value, checked),
        Err(error) => Usage { status: Status::Error(error), last_checked: Some(checked), ..Usage::unavailable("", Some(checked)) },
    }
}

pub fn refresh(data: &Path, accounts: &[Account]) -> Vec<(String, Usage)> {
    std::thread::scope(|scope| {
        let tasks: Vec<_> = accounts
            .iter()
            .map(|account| {
                let account = account.clone();
                let id = account.id.clone();
                (
                    id,
                    scope.spawn(move || match account.provider {
                        Provider::Codex => get_usage(data, &account),
                        Provider::Copilot => super::copilot_accounts::get_usage(data, &account),
                        Provider::Antigravity => super::antigravity_accounts::get_usage(&account),
                    }),
                )
            })
            .collect();
        tasks.into_iter().map(|(id, task)| (id, task.join().unwrap_or_else(|_| Usage::unavailable("Quota refresh ended unexpectedly", Some(checked_now()))))).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp() -> PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("smooth-agent-accounts-{n}"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn empty_profile_list_does_not_create_credentials_or_files() {
        let root = temp();
        assert!(list(&root).is_empty());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn account_read_uses_the_identity_returned_by_codex() {
        let response = serde_json::json!({"account": {"type": "chatgpt", "email": "person@example.com", "workspaceName": "Personal"}});
        let account = identity("local-key".into(), &response).unwrap();
        assert_eq!(account.id, "local-key");
        assert_eq!(account.email.as_deref(), Some("person@example.com"));
        assert_eq!(account.display_name, "Personal");
    }

    #[test]
    fn unsupported_codex_account_kinds_are_not_shown_as_chatgpt_accounts() {
        let response = serde_json::json!({"account": {"type": "apiKey"}});
        assert!(identity("local-key".into(), &response).is_err());
    }

    #[test]
    fn isolated_app_server_initializes_and_reads_without_using_a_real_profile() {
        if Command::new("codex").arg("--version").output().is_err() {
            return;
        }
        let root = temp();
        config(&root).unwrap();
        let result = (|| {
            let mut server = Server::start(&root)?;
            let response = server.request("account/read", serde_json::json!({"refreshToken": false}))?;
            Ok::<_, String>(response)
        })();
        let _ = std::fs::remove_dir_all(root);
        let response = result.unwrap();
        assert!(account(&response).is_none());
        assert_eq!(response.get("requiresOpenaiAuth").and_then(serde_json::Value::as_bool), Some(true));
    }
}
