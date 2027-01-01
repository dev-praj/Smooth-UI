"""Best effort events for Smooth. Running without Smooth remains supported."""
import functools
import json
import sys

phase = "idle"
in_turn = False
last_reply = ""
_output = sys.stdout


class SafeOutput:
    def write(self, value):
        try:
            return _output.write(value)
        except (OSError, ValueError):
            return len(value)

    def flush(self):
        try:
            _output.flush()
        except (OSError, ValueError):
            pass

    def __getattr__(self, name):
        return getattr(_output, name)


if _output is not None:
    sys.stdout = SafeOutput()


def emit(kind, **fields):
    try:
        sys.stdout.write("@smooth " + json.dumps({"kind": kind, **fields}, ensure_ascii=True) + "\n")
        sys.stdout.flush()
    except Exception:
        pass


def status(value):
    global phase
    phase = value
    emit("status", value=value)


def user(text):
    global in_turn, last_reply
    in_turn = True
    last_reply = ""
    emit("user", text=text)


def reply(text):
    global last_reply
    if in_turn:
        last_reply = text
        emit("reply", text=text)


def finish():
    global in_turn
    completed = last_reply if in_turn else ""
    in_turn = False
    status("question" if completed.rstrip().endswith("?") else "finished" if completed else "idle")


def tool_phase(value):
    def decorate(fn):
        @functools.wraps(fn)
        def wrapped(*args, **kwargs):
            previous = phase
            status(value)
            try:
                return fn(*args, **kwargs)
            finally:
                status(previous)
        return wrapped
    return decorate
