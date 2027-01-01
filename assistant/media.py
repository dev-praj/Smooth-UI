"""Playing music: YouTube videos, and resuming Spotify."""
import asyncio
import ctypes
import os
import re
import time
import webbrowser
import events
from urllib.parse import quote, quote_plus

from yt_dlp import YoutubeDL

# words that mean "no particular song"
ANYTHING = {"", "it", "music", "a song", "song", "songs", "some music", "some songs",
            "something", "any song", "the song", "my music", "the last song",
            "my last song", "last song", "this song", "last played song"}


@events.tool_phase("working")
def play_youtube(query: str) -> str:
    """Play the first YouTube result for a song or video.

    Args:
        query: the song or video to play, may be empty
    """
    query = "popular songs" if query.lower().strip() in ANYTHING else query
    try:
        with YoutubeDL({"quiet": True, "no_warnings": True, "extract_flat": True}) as ydl:
            video = ydl.extract_info(f"ytsearch1:{query}", download=False)["entries"][0]
    except Exception as error:  # no internet, or YouTube changed something
        print("YouTube lookup failed:", error)
        webbrowser.open_new_tab("https://www.youtube.com/results?search_query=" + quote_plus(query))
        return "I couldn't start it, so here are the search results."
    webbrowser.open_new_tab("https://www.youtube.com/watch?v=" + video["id"])
    return f"Playing {video['title']}."


async def _spotify_session_play():
    from winrt.windows.media.control import (
        GlobalSystemMediaTransportControlsSessionManager as Manager)
    manager = await Manager.request_async()
    for session in manager.get_sessions():
        if "spotify" in session.source_app_user_model_id.lower():
            return await session.try_play_async()
    return False


@events.tool_phase("working")
def resume_spotify() -> str:
    """Continue playing whatever was last playing in Spotify."""
    try:
        if asyncio.run(_spotify_session_play()):
            return "Playing Spotify."
        os.startfile("spotify:")  # not open yet, so open it and wait
        for _ in range(10):
            time.sleep(1)
            if asyncio.run(_spotify_session_play()):
                return "Playing Spotify."
    except (ImportError, OSError) as error:
        print("Spotify control failed:", error)
        return "I couldn't control Spotify."
    # Spotify is open but not listed yet: press the keyboard's play key once
    ctypes.windll.user32.keybd_event(0xB3, 0, 0, 0)
    ctypes.windll.user32.keybd_event(0xB3, 0, 2, 0)
    return "I pressed play. Check that Spotify started."


async def _control(action):
    from winrt.windows.media.control import (
        GlobalSystemMediaTransportControlsSessionManager as Manager)
    manager = await Manager.request_async()
    if action == "pause":  # pause everything that has media loaded
        results = [await s.try_pause_async() for s in manager.get_sessions()]
        return any(results)
    session = manager.get_current_session()
    if not session:
        return False
    if action == "resume":
        return await session.try_play_async()
    if action == "next":
        return await session.try_skip_next_async()
    return await session.try_skip_previous_async()


@events.tool_phase("working")
def control_playback(action: str) -> str:
    """Pause, resume or skip the music or video that is playing.

    Args:
        action: one of pause, resume, next, previous
    """
    if action not in ("pause", "resume", "next", "previous"):
        return "I can only pause, resume or skip."
    try:
        worked = asyncio.run(_control(action))
    except (ImportError, OSError) as error:
        print("Media control failed:", error)
        return "I couldn't control the player."
    if not worked:
        return "I couldn't find a player that would do that."
    return {"pause": "Paused.", "resume": "Back on.",
            "next": "Skipping ahead.", "previous": "Going back."}[action]


CONTROL = re.compile(
    r"(?:play )?(?:the )?(pause|stop|resume|continue|unpause|skip|next|previous)"
    r"(?: (?:the|this|that|my))?(?: (?:song|music|video|track|one|playback|it))?"
    r"(?: (?:on|in) (?:spotify|youtube))?")


def quick_media(text):
    """Handle playback commands. Returns a reply, or None if it isn't one."""
    control = CONTROL.fullmatch(text)
    if control:
        word = control.group(1)
        action = {"stop": "pause", "continue": "resume", "unpause": "resume",
                  "skip": "next"}.get(word, word)
        return control_playback(action)

    m = re.match(r"(?:open (youtube|spotify) (?:and )?|(youtube|spotify) )?play\b(.*)", text)
    if not m:
        return None
    app, name = m.group(1) or m.group(2), m.group(3).strip()
    end = re.search(r"\s*\b(?:on|from|in) (youtube|spotify)$", name)
    if end:
        app, name = end.group(1), name[:end.start()].strip()

    if name in ("spotify", "youtube"):  # "play spotify"
        app, name = name, ""
    if app is None and name in ("this song", "it", "the song"):  # carry on what's paused
        return control_playback("resume")
    if app == "youtube":
        return play_youtube(name)
    if name in ANYTHING:
        return resume_spotify()
    if app == "spotify" or "playlist" in name:
        os.startfile("spotify:search:" + quote(name))
        return f"I can't start a chosen song on Spotify yet, so I've searched for {name}."
    return play_youtube(name)
