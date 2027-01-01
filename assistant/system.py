"""Laptop controls. Only the actions written here can ever run."""
import asyncio
import ctypes
import os
import re
import subprocess

STEP = 10  # percent for "volume up" / "brightness down"

UP = r"(?:increase|raise|turn up|up)"
DOWN = r"(?:decrease|lower|reduce|turn down|down)"


def change_level(text, thing):
    """Work out 'volume up', 'reduce brightness to 20' and so on. Returns (amount, is_exact)."""
    verb = rf"(?:set|put|change|make|turn|{UP}|{DOWN})"
    name = rf"(?:the |my )?{thing}(?: level)?"
    number = r"(\d+) ?(?:%|percent)?"

    # an exact level: "increase volume to 70%", "turn the volume down to 20"
    m = re.fullmatch(rf"(?:{verb} )?{name}(?: up| down)? (?:to|at) {number}", text)
    if m:
        return int(m.group(1)), True
    m = re.fullmatch(rf"(?:{verb} )?{name} (?:to )?(max|maximum|full|minimum)", text)
    if m:
        return (0 if m.group(1) == "minimum" else 100), True

    # a change: "volume up", "lower the brightness by 30"
    for words, sign in ((UP, 1), (DOWN, -1)):
        m = re.fullmatch(rf"(?:turn )?(?:{words} {name}|{name} {words})(?: by {number})?", text)
        if m:
            return sign * int(m.group(1) or STEP), False
    return None


def volume(amount, exact):
    from pycaw.pycaw import AudioUtilities
    speakers = AudioUtilities.GetSpeakers().EndpointVolume
    now = speakers.GetMasterVolumeLevelScalar() * 100
    new = max(0, min(100, amount if exact else round(now) + amount))
    speakers.SetMute(0, None)
    speakers.SetMasterVolumeLevelScalar(new / 100, None)
    return f"Volume is at {new} percent."


def mute(on):
    from pycaw.pycaw import AudioUtilities
    AudioUtilities.GetSpeakers().EndpointVolume.SetMute(int(on), None)
    return "Muted." if on else "Sound is back on."


def brightness(amount, exact):
    import screen_brightness_control as sbc
    new = max(0, min(100, amount if exact else sbc.get_brightness()[0] + amount))
    sbc.set_brightness(new)
    return f"Brightness is at {new} percent."


async def _set_radio(kind_name, on):
    from winrt.windows.devices.radios import Radio, RadioKind, RadioState, RadioAccessStatus
    kind = RadioKind.WI_FI if kind_name == "Wi-Fi" else RadioKind.BLUETOOTH
    for radio in await Radio.get_radios_async():
        if radio.kind == kind:
            result = await radio.set_state_async(RadioState.ON if on else RadioState.OFF)
            return result == RadioAccessStatus.ALLOWED
    return False


def radio(kind_name, on):
    if not asyncio.run(_set_radio(kind_name, on)):
        return f"Windows didn't let me change {kind_name}."
    return f"{kind_name} is {'on' if on else 'off'}."


def keys(*codes):
    """Press a keyboard shortcut."""
    for code in codes:
        ctypes.windll.user32.keybd_event(code, 0, 0, 0)
    for code in reversed(codes):
        ctypes.windll.user32.keybd_event(code, 0, 2, 0)


def run(text, confirm):
    level = change_level(text, "volume")
    if level:
        return volume(*level)
    level = change_level(text, "(?:screen )?brightness")
    if level:
        return brightness(*level)
    if text in ("mute", "mute the volume", "mute the sound", "mute the laptop"):
        return mute(True)
    if text in ("unmute", "unmute the volume", "unmute the sound"):
        return mute(False)

    thing = r"(wi[- ]?fi|internet|bluetooth)"
    m = (re.fullmatch(rf"(?:turn|switch) (on|off) (?:the |my )?{thing}", text)
         or re.fullmatch(rf"(?:turn|switch) (?:the |my )?(?P<t>{thing[1:-1]}) (on|off)", text))
    if m:
        state, name = (m.group(2), m.group(1)) if "t" in m.groupdict() else (m.group(1), m.group(2))
        return radio("Bluetooth" if name == "bluetooth" else "Wi-Fi", state == "on")

    device = r"(?: (?:the|my|this))?(?: (?:laptop|computer|pc|device|system|screen))?"
    if re.fullmatch("lock" + device, text):
        ctypes.windll.user32.LockWorkStation()
        return "Locking."
    if re.fullmatch(r"cancel (?:the )?(?:shut ?down|restart)", text):
        done = subprocess.run(["shutdown", "/a"], capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW).returncode == 0
        return "Cancelled." if done else "There was nothing to cancel."

    # these can lose work, so they always ask first
    for pattern, question, command, reply in (
        (r"(?:shut ?down|power off|turn off)" + device.replace("|screen", ""), "shut down",
         ["shutdown", "/s", "/t", "30"], "Shutting down in 30 seconds. Say cancel shutdown to stop."),
        (r"(?:restart|reboot)" + device, "restart",
         ["shutdown", "/r", "/t", "30"], "Restarting in 30 seconds. Say cancel restart to stop."),
        (r"(?:sleep|put)" + device + r"(?: to sleep)?|go to sleep", "put the laptop to sleep",
         ["rundll32.exe", "powrprof.dll,SetSuspendState", "0,1,0"], "Going to sleep."),
    ):
        if re.fullmatch(pattern, text) and text not in ("sleep", "put"):
            if not confirm(f"Do you want me to {question}? Say yes to confirm."):
                return "Okay, I won't."
            subprocess.run(command, creationflags=subprocess.CREATE_NO_WINDOW)
            return reply

    if text in ("take a screenshot", "take screenshot", "screenshot"):
        keys(0x5B, 0x2C)  # Windows + Print Screen saves to Pictures\\Screenshots
        return "Screenshot saved."
    if text in ("show desktop", "show the desktop", "minimize everything", "minimise everything"):
        keys(0x5B, 0x44)  # Windows + D
        return "Done."
    return None


def system_command(text, confirm):
    """Returns a reply if the text was a laptop command, otherwise None."""
    try:
        return run(text, confirm)
    except Exception as error:  # a missing package or unsupported hardware
        print("System control failed:", error)
        return "Sorry, that didn't work on this laptop."
