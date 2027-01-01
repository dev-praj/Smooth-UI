import io, os, re, time, queue, json, random, difflib, subprocess, webbrowser
from urllib.parse import quote_plus

import numpy as np
import sounddevice as sd
import ollama
import events
from PIL import ImageGrab
from faster_whisper import WhisperModel
from faster_whisper.vad import VadOptions, get_speech_timestamps
from piper_tts import PiperVoice

from media import play_youtube, resume_spotify, control_playback, quick_media
from system import system_command

MODEL = "qwen3.5:4b"
STT_MODEL = "small.en"  # "base.en" is faster but less accurate
RATE = 16000
BLOCK = 1600  # 0.1 seconds
END_PAUSE = 2.0    # seconds of quiet that mean you have finished
MAX_SECONDS = 60   # longest single command

SITES = {
    "youtube": "https://www.youtube.com",
    "google": "https://www.google.com",
    "github": "https://github.com",
    "gmail": "https://mail.google.com",
}
APPS = {
    "notepad": "notepad.exe",
    "calculator": "calc.exe",
    "paint": "mspaint.exe",
    "file explorer": "explorer.exe",
    "chrome": "chrome",
    "settings": "ms-settings:",
}

def ok():
    """A casual opener, so replies don't all sound the same."""
    return random.choice(["Sure!", "You got it.", "On it.", "Okay!", "No problem."])

# other names you might say for an app
NICKNAMES = {"vs code": "visual studio code", "explorer": "file explorer", "chrome": "google chrome"}

# ---------- installed apps ----------
def installed_apps():
    """Everything in the Windows Start menu, as {squashed name: app id}."""
    command = ("[Console]::OutputEncoding = [Text.Encoding]::UTF8; "
               "Get-StartApps | ConvertTo-Json")
    try:
        out = subprocess.run(["powershell", "-NoProfile", "-Command", command],
                             capture_output=True, encoding="utf-8", timeout=30,
                             creationflags=subprocess.CREATE_NO_WINDOW).stdout
        items = json.loads(out)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        print("Could not read the installed apps list.")
        return {}
    if isinstance(items, dict):
        items = [items]
    return {i["Name"].lower(): i["AppID"] for i in items
            if "uninstall" not in i["Name"].lower()}

INSTALLED = installed_apps()

def squash(text):
    return re.sub(r"[^a-z0-9+#]", "", text.lower())

def find_app(spoken):
    """Return (app name, what to launch), or None if nothing matches well."""
    name = re.sub(r"^(the |my )", "", spoken.lower().strip())
    by_squashed = {squash(n): n for n in INSTALLED}
    if squash(name) not in by_squashed:  # keeps "whats app" intact
        name = re.sub(r" app$", "", name)
    name = NICKNAMES.get(name, name)
    match = by_squashed.get(squash(name))
    if not match:  # "teams" should find "Microsoft Teams"
        partial = [n for n in INSTALLED if re.search(rf"\b{re.escape(name)}\b", n)]
        match = min(partial, key=len) if partial else None
    if not match:  # small mishearings
        close = difflib.get_close_matches(squash(name), by_squashed, n=1, cutoff=0.8)
        match = by_squashed[close[0]] if close else None
    if match:
        return match, "shell:AppsFolder\\" + INSTALLED[match]
    if name in APPS:
        return name, APPS[name]
    return None

# ---------- actions (the only things it is allowed to do) ----------
@events.tool_phase("working")
def open_website(name: str) -> str:
    """Open a known website in the browser.

    Args:
        name: one of youtube, google, github, gmail
    """
    url = SITES.get(name.lower())
    if not url:
        return f"I don't have {name} in my website list."
    webbrowser.open_new_tab(url)
    return f"{ok()} Opening {name}."

@events.tool_phase("working")
def open_app(name: str) -> str:
    """Open any application installed on this computer.

    Args:
        name: the name of the application
    """
    found = find_app(name)
    if not found:
        return f"I couldn't find an app called {name}."
    name, target = found
    try:
        os.startfile(target)
    except OSError:
        return f"I couldn't open {name}."
    return f"{ok()} Opening {name}."

@events.tool_phase("searching")
def search_web(query: str) -> str:
    """Search Google in a new browser tab.

    Args:
        query: what to search for
    """
    webbrowser.open_new_tab("https://www.google.com/search?q=" + quote_plus(query))
    return f"{ok()} Searching for {query}."

@events.tool_phase("searching")
def search_youtube(query: str) -> str:
    """Search YouTube in a new browser tab.

    Args:
        query: what to search for
    """
    webbrowser.open_new_tab("https://www.youtube.com/results?search_query=" + quote_plus(query))
    return f"{ok()} Looking up {query} on YouTube."

@events.tool_phase("working")
def look_at_screen(question: str) -> str:
    """Take a screenshot and answer a question about what is on the screen.

    Args:
        question: what the user wants to know about the screen
    """
    speak("Let me look.")
    start = time.time()
    image = ImageGrab.grab().convert("RGB")
    image.thumbnail((1280, 1280))  # smaller picture, faster answer
    data = io.BytesIO()
    image.save(data, format="PNG")
    answer = ollama.chat(
        model=MODEL, think=False, keep_alive=-1,
        messages=[{"role": "user", "images": [data.getvalue()],
                   "content": question + " Answer like a friend, in two or three short casual sentences."}])
    print(f"(screen reading took {time.time() - start:.1f}s)")
    return answer.message.content.strip()

TOOLS = {f.__name__: f for f in (open_website, open_app, search_web, search_youtube,
                                 look_at_screen, play_youtube, resume_spotify,
                                 control_playback)}

def confirm(question):
    """Ask out loud and accept only a clear yes."""
    previous = events.phase
    events.status("approval")
    try:
        speak(question)
        events.status("listening")
        audio = listen()
        if audio is None:
            return False
        answer = re.sub(r"[^a-z ]", "", transcribe(audio).lower()).strip()
        return answer in ("yes", "yes please", "yeah", "yes do it", "confirm")
    finally:
        events.status(previous)

# ---------- fast path: common commands, no LLM ----------
def quick_command(text):
    t = re.sub(r"[.,!?]", "", text.lower()).strip()
    t = re.sub(r"^(hey |okay |ok )?(can you |could you )?(please )?", "", t)
    t = re.sub(r" please$", "", t)

    if re.search(r"(what(?:'s|s| is) on (?:my|the) screen|"
                 r"(?:read|describe|look at|check|summari[sz]e|analy[sz]e) (?:my|the|this) screen)", t):
        return look_at_screen(text)

    reply = system_command(t, confirm) or quick_media(t)
    if reply:
        return reply

    m = (re.match(r"(?:open )?youtube (?:and )?search(?: for)? (.+)", t)
         or re.match(r"search youtube for (.+)", t))
    if m:
        return search_youtube(m.group(1))
    m = re.match(r"(?:open google and )?(?:search(?: google)?(?: for)?|google) (.+)", t)
    if m:
        return search_web(m.group(1))
    m = re.match(r"open (.+)", t)
    if m and m.group(1) in SITES:
        return open_website(m.group(1))
    if m and find_app(m.group(1)):
        return open_app(m.group(1))
    return None

# ---------- voice ----------
def speak(text):
    previous = events.phase
    events.status("speaking")
    print("Assistant:", text)
    try:
        for chunk in voice.synthesize(text):
            sd.play(chunk.audio_int16_array, chunk.sample_rate)
            sd.wait()
        events.reply(text)
    finally:
        events.status(previous)

def volume(block):
    return float(np.sqrt(np.mean(block ** 2)))

def listen(threshold=None):
    """Record until you have clearly finished speaking.

    Uses a speech detector instead of loudness, so soft words still count.
    (threshold is unused, kept so wake.py works unchanged.)
    """
    q = queue.Queue()
    blocks = []
    options = VadOptions(threshold=0.25, min_silence_duration_ms=500, speech_pad_ms=200)
    with sd.InputStream(samplerate=RATE, channels=1, dtype="float32", blocksize=BLOCK,
                        callback=lambda data, *_: q.put(data.copy())):
        print("Listening...")
        while len(blocks) < MAX_SECONDS * 10:
            blocks.append(q.get())
            if len(blocks) % 3:  # check every 0.3 seconds
                continue
            audio = np.concatenate(blocks).flatten()
            speech = get_speech_timestamps(audio, options)
            if speech and len(audio) - speech[-1]["end"] >= END_PAUSE * RATE:
                return audio
            if not speech and len(blocks) >= 80:  # nothing said for 8 seconds
                return None
    return np.concatenate(blocks).flatten()

def transcribe(audio):
    """Speech to text, tuned for quiet voices and the commands you use."""
    peak = float(np.max(np.abs(audio)))
    if peak > 0:  # boost a soft voice (at most 30 times, so noise stays low)
        audio = audio * min(0.9 / peak, 30.0)
    segments, _ = stt.transcribe(
        audio, language="en", beam_size=5, condition_on_previous_text=False,
        hotwords="play, pause, stop, resume, next song, open, search, "
                 "YouTube, Spotify, WhatsApp, VS Code")
    return " ".join(s.text.strip() for s in segments)

# ---------- LLM for everything else ----------
history = [{"role": "system", "content":
            "You are Jarvis, a friendly voice assistant. Talk like a relaxed, cheerful friend: "
            "warm, casual, everyday words and contractions. Reply in one or two short sentences "
            "with no emojis, lists or symbols, because your words are read aloud. "
            "Be honest, including when you disagree or don't know. "
            "Never say you did something on the laptop unless a tool actually did it. "
            "Use a tool only when the user asks you to open, search or look at something. "
            "You cannot do anything beyond your tools."}]

def ask_llm(text):
    history.append({"role": "user", "content": text})
    # only offer actions when you actually ask for one, so chat can't open things
    wants_action = re.search(r"\b(open|launch|start|run|search|google|play|screen|pause|stop|resume|skip)\b", text.lower())
    tools = list(TOOLS.values()) if wants_action else None
    buffer, reply, calls = "", "", []
    for part in ollama.chat(model=MODEL, messages=history, tools=tools,
                            think=False, stream=True, keep_alive=-1):
        calls += part.message.tool_calls or []
        piece = part.message.content or ""
        buffer += piece
        reply += piece
        *done, buffer = re.split(r"(?<=[.!?])\s+", buffer)
        for sentence in done:
            speak(sentence)
    if buffer.strip():
        speak(buffer.strip())
    for call in calls:
        func = TOOLS.get(call.function.name)
        if func:
            try:
                result = func(**call.function.arguments)
            except TypeError:
                result = "I didn't understand that action."
            speak(result)
            reply += " " + result
    history.append({"role": "assistant", "content": reply.strip()})
    del history[1:-10]  # keep memory short

# ---------- main loop ----------
if __name__ == "__main__":
    voice = PiperVoice.load("en_US-lessac-medium.onnx")
    stt = WhisperModel(STT_MODEL, device="cpu", compute_type="int8")
    print("Loading the model...")
    ollama.generate(model=MODEL, keep_alive=-1)

    print("Stay quiet for a second...")
    noise = sd.rec(RATE, samplerate=RATE, channels=1, dtype="float32")
    sd.wait()
    threshold = max(volume(noise) * 3, 0.01)

    speak("I'm ready.")
    while True:
        input("\nPress Enter, then speak (Ctrl+C to quit)")
        audio = listen(threshold)
        if audio is None:
            print("I didn't hear anything.")
            continue
        start = time.time()
        text = transcribe(audio)
        print(f"You: {text}  ({time.time() - start:.1f}s)")
        if not text:
            continue
        result = quick_command(text)
        if result:
            speak(result)
        else:
            try:
                ask_llm(text)
            except ollama.ResponseError as e:
                print("Ollama error:", e)
