"""Turn other apps down while you talk to the assistant, then restore them."""
import os
from contextlib import contextmanager

from pycaw.pycaw import AudioUtilities

DUCK_TO = 0.15  # other apps drop to 15% of their current volume


@contextmanager
def quieter():
    changed = []
    try:
        for session in AudioUtilities.GetAllSessions():
            if session.ProcessId == os.getpid():  # keep the assistant's own voice loud
                continue
            volume = session.SimpleAudioVolume
            level = volume.GetMasterVolume()
            volume.SetMasterVolume(level * DUCK_TO, None)
            changed.append((volume, level))
    except Exception as error:  # never let volume control stop the assistant
        print("Couldn't lower the volume:", error)
    try:
        yield
    finally:  # runs even after an error or Ctrl+C
        for volume, level in changed:
            try:
                volume.SetMasterVolume(level, None)
            except Exception:
                pass  # that app was closed in the meantime
