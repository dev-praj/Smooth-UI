# Voice assistant

Smooth 0.6.0 runs the Python assistant as a hidden child process when **Settings → General → Voice assistant** is enabled. The pill stays at the left even when the assistant is off. Click it to open conversation history.

## Setup

Install Python 3.12 with the Windows Python launcher, and make sure Ollama is running with `qwen3.5:4b` installed. From the repository root run

```powershell
.\assistant\setup.ps1
cargo build -p smooth-shell
.\target\debug\smooth.exe --try
```

Enable the assistant in Settings. Say “hey Jarvis”, then speak after the acknowledgment. Setup installs the wake-word model, downloads Whisper's `small.en` model and installs dependencies into the ignored `.venv` directory.

The assistant also supports volume, brightness, Wi-Fi, Bluetooth and desktop commands. Sleep, restart and shutdown ask for spoken confirmation.

For an installed copy, run `setup.ps1` in the installed `assistant` folder beside `smooth.exe`. The environment must be created at its final location. Set `SMOOTH_ASSISTANT_DIR` to use another assistant folder.

The original assistant folder is untouched. Smooth checks for an existing Python assistant before starting, and integrated copies use a Windows mutex. Stop the original before enabling Smooth's assistant. A separately launched original cannot be prevented from starting later.

## Character and history

The `character/moods.json` mapping uses the colors and eye shapes from Macha's `windows/src/macha/engine.ts`. Macha draws its character procedurally, so Smooth renders an approximation of its canvas appearance. To replace it, set an `image` path relative to `character/` for each mood in the mapping. A missing image or mood is left blank. Restart Smooth after changing the mapping.

The supplied Macha states include idle, working, thinking, searching, approval, question, error, finished, ratelimit, sleeping and dizzy. Its additional expressions are love, surprised, proud, wink, yawn, happy and annoyed. Listening uses surprised. The other expressions have no automatic trigger.

History is stored in Smooth's data directory as `assistant-history.dat`, protected with Windows DPAPI for the current user. It holds up to 200 turns, with a text limit per message and a 64 MiB file limit. Clearing the panel removes the saved history. The Python assistant retains its existing short in-memory context until it exits.

## Checks

```powershell
.\assistant\.venv\Scripts\python.exe -B .\assistant\check_behavior.py (Join-Path $env:USERPROFILE 'assistant')
.\assistant\.venv\Scripts\python.exe -B .\assistant\test_system.py
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

The behavior comparison uses simulated microphone, speech and model responses. It does not verify physical audio devices or live conversation quality.
