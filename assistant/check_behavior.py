"""Compare the original and integrated flows with simulated audio and model replies.

Run with the assistant environment and pass the original directory as the first argument.
This never opens a microphone, browser or Ollama connection.
"""
import contextlib
import importlib.util
from pathlib import Path
import sys
from types import SimpleNamespace
from unittest.mock import patch


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@contextlib.contextmanager
def module_as(name, module):
    missing = object()
    previous = sys.modules.get(name, missing)
    sys.modules[name] = module
    try:
        yield
    finally:
        if previous is missing:
            sys.modules.pop(name, None)
        else:
            sys.modules[name] = previous


def compare_commands(root):
    here = Path(__file__).resolve().parent
    results = []
    for directory in (root, here):
        with patch("subprocess.run", return_value=SimpleNamespace(stdout="[]")):
            media = load("media", directory / "media.py")
            with module_as("media", media):
                assistant = load("comparison_assistant", directory / "assistant.py")
        trace = []
        for name in ("open_website", "open_app", "search_web", "search_youtube", "look_at_screen"):
            def action(value, name=name):
                trace.append((name, value))
                return name + " done"
            setattr(assistant, name, action)
        assistant.quick_media = lambda text: None
        assistant.find_app = lambda name: (name, "fake") if name == "calculator" else None
        spoken = []
        assistant.voice = SimpleNamespace(synthesize=lambda text: spoken.append(text) or [SimpleNamespace(audio_int16_array=[], sample_rate=16000)])
        assistant.sd = SimpleNamespace(play=lambda *a: None, wait=lambda: None)
        parts = [
            SimpleNamespace(message=SimpleNamespace(content="Hello. ", tool_calls=[])),
            SimpleNamespace(message=SimpleNamespace(content="How are you?", tool_calls=[])),
        ]
        assistant.ollama = SimpleNamespace(chat=lambda **kw: iter(parts))
        with contextlib.redirect_stdout(__import__("io").StringIO()), patch("events.emit"):
            replies = [assistant.quick_command(s) for s in (
                "open youtube", "search google for cats", "search youtube for jazz", "open calculator", "hello"
            )]
            assistant.ask_llm("hello")
        results.append((replies, trace, spoken, assistant.history))
    assert results[0] == results[1], (results[0], results[1])


def compare_wake(root):
    here = Path(__file__).resolve().parent
    results = []
    class Done(BaseException):
        pass
    for directory in (root, here):
        trace = []
        def speak(text):
            trace.append(("speak", text))
        fake = SimpleNamespace(
            RATE=16000, MODEL="qwen3.5:4b", STT_MODEL="small.en", speak=speak, volume=lambda noise: 0.01,
            listen=lambda threshold: trace.append(("listen", threshold)) or [1],
            transcribe=lambda audio: "hello",
            quick_command=lambda text: trace.append(("quick", text)) or None,
            ask_llm=lambda text: trace.append(("ask", text)),
        )
        with module_as("assistant", fake):
            wake = load("comparison_wake", directory / "wake.py")
        wake.sd = SimpleNamespace(rec=lambda *a, **kw: [0], wait=lambda: None)
        wake.PiperVoice = SimpleNamespace(load=lambda *a: "voice")
        wake.WhisperModel = lambda *a, **kw: SimpleNamespace(transcribe=lambda *a, **kw: ([SimpleNamespace(text="hello")], None))
        wake.Model = lambda **kw: "detector"
        wake.ollama = SimpleNamespace(generate=lambda **kw: None, ResponseError=RuntimeError)
        wake.quieter = contextlib.nullcontext
        wake.random = SimpleNamespace(choice=lambda choices: choices[0])
        count = 0
        def wait(detector):
            nonlocal count
            count += 1
            if count > 1:
                raise Done()
        wake.wait_for_wake_word = wait
        with contextlib.redirect_stdout(__import__("io").StringIO()), patch("events.emit"):
            try:
                wake.main()
            except Done:
                pass
        results.append(trace)
    assert results[0] == results[1], results


if __name__ == "__main__":
    original = Path(sys.argv[1]).resolve()
    compare_commands(original)
    compare_wake(original)
    print("Original and integrated simulated command, speech and wake flows match.")
