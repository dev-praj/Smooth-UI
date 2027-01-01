"""Hands-free mode: say "hey Jarvis", then your command."""
import queue
import random
import time

import numpy as np
import sounddevice as sd
import ollama
from faster_whisper import WhisperModel
from piper_tts import PiperVoice
from openwakeword.model import Model

import assistant as a
import events
from ducking import quieter

WAKE = "hey_jarvis"
SENSITIVITY = 0.5  # raise if it triggers by mistake, lower if it misses you

def wait_for_wake_word(detector):
    q = queue.Queue()
    detector.reset()
    started = time.monotonic()
    sleeping = False
    with sd.InputStream(samplerate=a.RATE, channels=1, dtype="int16", blocksize=1280,
                        callback=lambda data, *_: q.put(data.copy())):
        print('\nSay "hey Jarvis"  (Ctrl+C to quit)')
        while True:
            try:
                frame = q.get(timeout=0.5)
            except queue.Empty:
                continue  # lets Ctrl+C work on Windows
            if not sleeping and time.monotonic() - started >= 300:
                events.status("sleeping")
                sleeping = True
            if detector.predict(frame.flatten())[WAKE] > SENSITIVITY:
                return

def main():
    a.voice = PiperVoice.load("en_US-lessac-medium.onnx")
    a.stt = WhisperModel(a.STT_MODEL, device="cpu", compute_type="int8")
    detector = Model(wakeword_models=[WAKE], inference_framework="onnx")
    print("Loading the model...")
    ollama.generate(model=a.MODEL, keep_alive=-1)

    print("Stay quiet for a second...")
    noise = sd.rec(a.RATE, samplerate=a.RATE, channels=1, dtype="float32")
    sd.wait()
    threshold = max(a.volume(noise) * 3, 0.01)

    a.speak("Hey! I'm ready when you are.")
    while True:
        wait_for_wake_word(detector)
        events.status("listening")
        with quieter():  # lower music until the reply is finished
            a.speak(random.choice(["Yeah?", "What's up?", "I'm listening.", "Go ahead."]))
            events.status("listening")
            audio = a.listen(threshold)
            if audio is None:
                events.finish()
                continue
            events.status("thinking")
            text = a.transcribe(audio)
            print("You:", text)
            if not text:
                events.finish()
                continue
            events.user(text)
            failure = None
            try:
                result = a.quick_command(text)
                if result:
                    a.speak(result)
                else:
                    try:
                        a.ask_llm(text)
                    except ollama.ResponseError as e:
                        print("Ollama error:", e)
                        failure = "ratelimit" if e.status_code == 429 else "error"
            finally:
                events.finish()
                if failure:
                    events.status(failure)

if __name__ == "__main__":
    # Keep the handle alive for the lifetime of this process.
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateMutexW.argtypes = (wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR)
    kernel.CreateMutexW.restype = wintypes.HANDLE
    assistant_mutex = kernel.CreateMutexW(None, False, "Local\\SmoothVoiceAssistant")
    if not assistant_mutex or ctypes.get_last_error() == 183:
        events.status("error")
        raise SystemExit(1)
    main()
