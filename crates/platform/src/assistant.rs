//! Owns the optional Python process. All process I/O waits happen off the UI thread.
use smooth_core::assistant::{Event, Mood};
use std::io::{BufRead, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::*;

const NO_WINDOW: u32 = 0x08000000;

#[derive(Default)]
struct Control {
    stopped: bool,
    job: Option<usize>,
}

pub struct Running(Arc<(Mutex<Control>, Condvar)>);

impl Drop for Running {
    fn drop(&mut self) {
        let (lock, wake) = &*self.0;
        let mut c = lock.lock().unwrap();
        c.stopped = true;
        if let Some(job) = c.job.take() {
            unsafe {
                let _ = CloseHandle(HANDLE(job as *mut _));
            }
        }
        wake.notify_all();
    }
}

pub fn folder() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SMOOTH_ASSISTANT_DIR") {
        return Some(p.into());
    }
    let exe = std::env::current_exe().ok()?;
    exe.parent()?.ancestors().map(|p| p.join("assistant")).find(|p| p.join("wake.py").is_file())
}

// The original program has no mutex. Check for its Python process before opening the microphone.
fn original_running() -> bool {
    let Some(home) = std::env::var_os("USERPROFILE") else { return false };
    let path = PathBuf::from(home).join("assistant");
    let script = "$p = Join-Path $env:USERPROFILE 'assistant'; Get-CimInstance Win32_Process -Filter \"Name = 'python.exe' OR Name = 'pythonw.exe'\" | Where-Object { ($_.ExecutablePath -like \"$p\\*\") -and ($_.CommandLine -match 'wake\\.py|assistant\\.py') } | Select-Object -First 1 -ExpandProperty ProcessId";
    path.is_dir()
        && Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.iter().all(u8::is_ascii_whitespace))
}

pub fn start(post: crate::Post<Event>) -> Running {
    let control = Arc::new((Mutex::new(Control::default()), Condvar::new()));
    let worker = control.clone();
    std::thread::spawn(move || {
        let error = || post(Event::Status { value: Mood::Error });
        let Some(dir) = folder() else {
            error();
            return;
        };
        let python = dir.join(".venv").join("Scripts").join("python.exe");
        if !python.is_file() || !dir.join("wake.py").is_file() || original_running() {
            error();
            return;
        }
        for attempt in 0..=3 {
            let (lock, wake) = &*worker;
            let mut c = lock.lock().unwrap();
            if c.stopped {
                return;
            }
            let job = unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) };
            let Ok(job) = job else {
                error();
                return;
            };
            let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
                BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION { LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, ..Default::default() },
                ..Default::default()
            };
            let configured =
                unsafe { SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&info) as u32) };
            if configured.is_err() {
                unsafe {
                    let _ = CloseHandle(job);
                }
                error();
                return;
            }
            let child = Command::new(&python)
                .arg("wake.py")
                .current_dir(Path::new(&dir))
                .env("PYTHONUNBUFFERED", "1")
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = child {
                let assigned = unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) };
                if assigned.is_err() {
                    let _ = child.kill();
                    let _ = child.wait();
                    unsafe {
                        let _ = CloseHandle(job);
                    }
                    error();
                    return;
                }
                c.job = Some(job.0 as usize);
                drop(c);
                if let Some(stdout) = child.stdout.take() {
                    let mut reader = std::io::BufReader::new(stdout);
                    loop {
                        let mut line = Vec::new();
                        // Discard oversized records without allowing the child to grow memory indefinitely.
                        let Ok(n) = (&mut reader).take(65_537).read_until(b'\n', &mut line) else { break };
                        if n == 0 {
                            break;
                        }
                        if n > 65_536 {
                            while !line.ends_with(b"\n") {
                                line.clear();
                                match (&mut reader).take(65_537).read_until(b'\n', &mut line) {
                                    Ok(0) | Err(_) => break,
                                    _ => {}
                                }
                            }
                            continue;
                        }
                        if let Some(json) = line.strip_prefix(b"@smooth ") {
                            if let Ok(event) = serde_json::from_slice::<Event>(json) {
                                post(event);
                            }
                        }
                    }
                }
                let _ = child.wait();
                c = lock.lock().unwrap();
                if let Some(job) = c.job.take() {
                    unsafe {
                        let _ = CloseHandle(HANDLE(job as *mut _));
                    }
                }
            } else {
                unsafe {
                    let _ = CloseHandle(job);
                }
            }
            if c.stopped {
                return;
            }
            error();
            if attempt == 3 {
                return;
            }
            let (next, _) = wake.wait_timeout(c, Duration::from_secs(1 << attempt)).unwrap();
            if next.stopped {
                return;
            }
        }
    });
    Running(control)
}
