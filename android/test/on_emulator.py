#!/usr/bin/env python3
"""Tries the app in a running emulator, the way a person would: lets an older version update
itself to it, pairs it with hubba on this computer (`other_end`, the same code), sends files both ways, uses its task board,
sends while the app is left, looks that hubba rests after that, shares to it while it
rests, and makes a task without wifi.

    on_emulator.py APP.apk OTHER_END OLDER.apk

OLDER.apk is built with -PpretendGithub=http://10.0.2.2:8765 (what the phone calls this
computer) and signed with the same key.
"""

import atexit
import hashlib
import http.server
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
from pathlib import Path

APP = "io.github.nidllah.hubba"
apk, other_end, older = sys.argv[1:4]
tmp = Path(tempfile.mkdtemp())


def adb(*args, check=True, binary=False):
    r = subprocess.run(["adb", *args], capture_output=True, timeout=120)
    if check and r.returncode:
        raise SystemExit(f"adb {args}: {r.stderr.decode()} {r.stdout.decode()}")
    return r.stdout if binary else r.stdout.decode(errors="replace")


def sh(command, check=True):
    return adb("shell", command, check=check)


class Computer:
    """hubba on this computer."""

    def __init__(self):
        route = subprocess.check_output(["ip", "route", "get", "1.1.1.1"], text=True)
        self.ip = re.search(r"src (\S+)", route)[1]
        router, adapter = re.search(r"via (\S+) dev (\S+)", route).groups()
        self.state, self.happened, self.tasks, self.asked = {}, [], [], []
        self.p = subprocess.Popen(
            [other_end, str(tmp / "computer"), "CI computer", adapter, router, "--trust", "--yes"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        atexit.register(self.p.kill)
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.p.stdout:
            kind, _, rest = line.partition(" ")
            if kind == "STATE":
                self.state = json.loads(rest)
            elif kind == "HAPPENED":
                self.happened += json.loads(rest)
            elif kind == "TASKS":
                self.tasks = json.loads(rest)["tasks"]
            elif kind == "ASKED":
                self.asked.append(json.loads(rest))
            else:
                print("computer:", line.strip())

    def ask(self, **what):
        self.p.stdin.write(json.dumps(what) + "\n")
        self.p.stdin.flush()

    def say(self, *events):
        """In the chat with the assistant (hubba_core::chat::Event)."""
        for event in events:
            self.ask(say=event)

    def task(self, title):
        return next((t for t in self.tasks if t["title"] == title), {})

    def phone(self):
        return next((d for d in self.state.get("devices", []) if d["address"]), None)


def until(what, look, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        found = look()
        if found:
            print("ok:", what, flush=True)
            return found
        time.sleep(0.5)
    picture("failed")
    print(sh("ip -4 addr", check=False))
    print(sh("logcat -d -s hubba", check=False))
    print(sh("logcat -d -t 300", check=False))
    raise SystemExit(f"FAILED: {what}")


def screen():
    sh("uiautomator dump /data/local/tmp/ui.xml", check=False)
    xml = sh("cat /data/local/tmp/ui.xml", check=False)
    try:
        nodes = [n.attrib for n in ET.fromstring(xml).iter("node")]
    except ET.ParseError:
        return []
    # A slow emulator says this about its other apps, on top of ours.
    slow = next((n["text"] for n in nodes if "isn't responding" in n["text"]), None)
    if slow:
        assert "hubba" not in slow, slow
        print("the emulator:", slow)
        wait = next((n for n in nodes if n["text"] == "Wait"), None)
        if wait:
            tap(wait)
        return []
    return nodes


def tap(node):
    x1, y1, x2, y2 = map(int, re.findall(r"\d+", node["bounds"]))
    sh(f"input tap {(x1 + x2) // 2} {(y1 + y2) // 2}")


def find(text):
    """What is on the screen, or what is said about it to those who can't see it."""
    return next((n for n in screen() if text in n["text"] or text in n["content-desc"]), None)


def press(text, seconds=60):
    def look():
        n = find(text)
        if n is None:
            sh("input swipe 500 1200 500 700 200")
        return n

    tap(until(f"“{text}” is on the screen", look, seconds))


def press_only(text):
    """The button that says this and nothing more."""
    tap(until(f"“{text}” can be pressed", lambda: next(
        (n for n in screen() if text in (n["text"], n["content-desc"]) and n["clickable"] == "true"), None)))


def write(text):
    # Not a moment before the field is there: this types faster than anyone can.
    until("a field is waiting", lambda: next(
        (n for n in screen() if n["focused"] == "true" and "EditText" in n["class"]), None))
    sh(f"input text {text.replace(' ', '%s')}")
    until(f"“{text}” is written", lambda: find(text))


def card(title):
    """A task on the board (not the field where its title was written)."""
    return next((n for n in screen() if n["text"] == title and "EditText" not in n["class"]), None)


def throw(title, way):
    """Holds the card and throws it: 1 is to the right."""
    x1, y1, _, y2 = map(int, re.findall(r"\d+", until(f"“{title}” is there", lambda: card(title))["bounds"]))
    x, y = (x1 + 60 if way > 0 else 900), (y1 + y2) // 2
    sh(f"input draganddrop {x} {y} {x + way * 600} {y} 500")


def new_task(title):
    press("New task")
    until("it can be written", lambda: find("gives it a tag"))
    write(title)
    press("Add")
    until("it is on the board", lambda: card(title))


def picture(name):
    """Into the log: that is the only place it can be read from everywhere."""
    subprocess.run(["bash", "-c", f"adb exec-out screencap -p > {name}.png; echo PICTURE {name}; "
                    f"base64 -w 2000 {name}.png; echo END"], check=False)


def open_hubba():
    sh(f"am start -n {APP}/io.github.nidllah.hubba.MainActivity")


def share(what):
    """The way another app's share menu does it."""
    sh(f"am start -a android.intent.action.SEND -n {APP}/io.github.nidllah.hubba.ShareActivity {what}")


def on_the_phones_wifi(port):
    """The emulator's phone knows this computer as 10.0.2.2, on the same wifi as itself, and
    ends up at 127.0.0.1 here. hubba only listens on its real network, so pass it on."""
    def carry(a, b):
        try:
            while data := a.recv(65536):
                b.sendall(data)
        except OSError:
            pass
        for s in (a, b):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def serve():
        while True:
            phone, _ = here.accept()
            try:
                there = socket.create_connection((computer.ip, port))
            except OSError:
                phone.close()
                continue
            for pair in ((phone, there), (there, phone)):
                threading.Thread(target=carry, args=pair, daemon=True).start()

    here = socket.create_server(("127.0.0.1", port))
    threading.Thread(target=serve, daemon=True).start()
    return f"10.0.2.2:{port}"


class Github(http.server.BaseHTTPRequestHandler):
    """As much of GitHub as the app asks for its updates. The file doesn't come whole at once."""
    app = Path(apk).read_bytes()
    version = re.search(r'versionName = "(.*)"', (Path(__file__).parents[1] / "app/build.gradle.kts").read_text())[1]
    sha256 = "0" * 64
    ranges = []

    def do_GET(self):
        here = "/repos/Nidllah/hubba"
        if self.path == f"{here}/git/matching-refs/tags/android-":
            self.answer(json.dumps([{"ref": f"refs/tags/android-{v}"} for v in ("0.0.1", self.version, "0.0.2", "test-10")]))
        elif self.path == f"{here}/releases/tags/android-{self.version}":
            self.answer(json.dumps({"body": "**New**\n\n- The **pretend** news.\n", "assets": [{
                "name": "hubba-android.apk", "size": len(self.app), "digest": f"sha256:{self.sha256}",
                "browser_download_url": f"http://{self.headers['Host']}/app"}]}))
        elif self.path == "/app":
            start = int(re.search(r"\d+", self.headers.get("Range", "0"))[0])
            self.ranges.append(start)
            self.send_response(206 if start else 200)
            self.send_header("Content-Length", str(len(self.app) - start))
            self.end_headers()
            self.wfile.write(self.app[start:] if start else self.app[: len(self.app) // 2])
        else:
            self.send_error(404)

    def answer(self, text):
        self.send_response(200)
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text.encode())


def new_file(name, size):
    path = tmp / name
    path.write_bytes(os.urandom(size))
    return path, hashlib.sha256(path.read_bytes()).hexdigest()


def arrives(name, sha, seconds=90):
    """From the computer to the phone's Downloads, whole."""
    computer.ask(t="send_files", device="*", files=[str(tmp / name)])
    until(f"{name} is in the phone's Downloads", lambda: sha in sh(
        f"sha256sum /sdcard/Download/hubba/{name}", check=False), seconds)


print("Android", sh("getprop ro.build.version.release").strip())
# A slow emulator's other apps ("Pixel Launcher isn't responding") may not get in between.
# (Android reads this again when something else about its looks changes: hence the night.)
sh("settings put global hide_error_dialogs 1")
sh("cmd uimode night yes")
computer = Computer()
address = on_the_phones_wifi(until("the computer is on its network", lambda: computer.state.get("port")))
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", 8765), Github).serve_forever, daemon=True).start()
for _ in range(3):
    # Now and then the emulator starts with a wifi that leads nowhere, and hubba uses nothing else.
    end = time.time() + 25
    while not (works := re.search(r"Transports: WIFI.*&VALIDATED", sh("dumpsys connectivity"))) and time.time() < end:
        time.sleep(1)
    print("the phone's wifi works" if works else "the phone's wifi leads nowhere: off and on again", flush=True)
    if works:
        break
    sh("svc wifi disable")
    time.sleep(3)
    sh("svc wifi enable")
adb("install", "-r", older)
sh(f"pm grant {APP} android.permission.POST_NOTIFICATIONS", check=False)
from_phone, from_phone_sha = new_file("from-phone.bin", 5_000_000)
adb("push", str(from_phone), "/sdcard/Download/from-phone.bin")
sh("am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/from-phone.bin")
sh("logcat -c", check=False)

print("-- an older version updates itself")
new = f"Update to {Github.version}"
open_hubba()
# (The phone has just started, and its wifi may not be quite there yet.)
press(new, 150)
until("it says that Android wants a yes", lambda: find("Let hubba update itself"))
picture("0-allow")
press("Open Android's settings")


def allowed():
    if "allow" in sh(f"appops get {APP} REQUEST_INSTALL_PACKAGES"):
        return True
    # (A press while the page still slides in does nothing. Is hubba's own question still
    # there, press its button again: its text also says "Allow from this source".)
    switch = find("Open Android's settings") or find("Allow from this source")
    if switch:
        tap(switch)
        time.sleep(2)


until("it is allowed", allowed)
open_hubba()


def refused():
    # (Some versions of Android close the app when that is allowed. Then it is pressed again.)
    again = find(new)
    if again:
        tap(again)
    return find("Update not installed")


until("a file with another checksum is thrown away", refused)
assert "versionName=0.0.1" in sh(f"dumpsys package {APP}")
press("Update not installed")
until("it says why", lambda: find("hubba threw it away"))
picture("0-refused")
Github.sha256 = hashlib.sha256(Github.app).hexdigest()
press("Check for updates")
until("it says what is new", lambda: find("The pretend news."))
picture("0-news")
press(new)
press("Restart to update")
until("the new version is there, without another question",
      lambda: f"versionName={Github.version}" in sh(f"dumpsys package {APP}"))
assert any(Github.ranges), "the download never went on where it stopped"
# Right after an update Android sometimes fails to list its notifications: ask again.
until("it tells that it is",
      lambda: "hubba is updated" in sh("dumpsys notification --noredact", check=False))
sh("cmd statusbar expand-notifications")
time.sleep(2)
picture("0-updated")
sh("cmd statusbar collapse")

print("-- the new version, for the first time")
open_hubba()
until("it says what it is for", lambda: find("Send things to your computer"))
picture("1-first")
press("Find my computer")
until("it asks about the wifi", lambda: find("Is this your own wifi?"))
picture("2-wifi")
assert not find("Looking for"), "it may not look for anyone before the answer"
press("Yes, it")

# "Here I am", the way a computer on the wifi answers the phone. (Nothing but the emulator
# is on its wifi, so it comes from the phone's own address there.)
phone_ip = re.search(r"inet (\S+)/", sh("ip -4 addr show wlan0"))[1]
here_i_am = json.dumps({"hubba": 1, "id": "ab" * 32, "name": "Another one", "port": 41821})


def listed():
    # Again and again, as a computer does: the phone may not listen yet the first time.
    sh(f"echo '{here_i_am}' | timeout 1 nc -u -s {phone_ip} {phone_ip} 41820", check=False)
    return find("Pair with Another one")


until("a computer that says it is here is listed", listed, 30)
picture("3-found")

press("Type its address")
until("the address can be typed", lambda: find("The computer's address"))
sh(f"input text {address}")
until("it is typed", lambda: find(address))
picture("4-address")
press("Connect")
press("Pair with CI computer")
until("both show a code", lambda: find("The code matches"))
picture("5-code")
code = until("the computer has one", lambda: (computer.phone() or {}).get("code"))
assert find(code), f"another code than {code}"
print("ok: the same code on both")
press("The code matches")
until("paired and connected", lambda: find("Connected"))
until("back on the first page", lambda: find("Send files to CI computer"))
picture("6-paired")

press("Send files to CI computer")
press("from-phone")
arrivals = tmp / "computer" / "arrivals"


def came(name, sha):
    return lambda: (arrivals / name).exists() and hashlib.sha256((arrivals / name).read_bytes()).hexdigest() == sha


until("the phone's file arrived whole", came("from-phone.bin", from_phone_sha))
until("hubba tells that it did", lambda: find("To CI computer"))

_, sha = new_file("to-phone.bin", 20_000_000)
arrives("to-phone.bin", sha)
until("hubba tells that it came", lambda: find("tap to open"))
computer.ask(t="send_text", device="*", text="hej")
picture("7-files")

print("-- the task board")
computer.ask(tool="create_board", args={"name": "Garden"})
computer.ask(tool="create_task", args={"board": "Garden", "title": "Water the tomatoes", "steps": ["Fill the can", "Pour"]})
press("Tasks")
until("the computer's task is on the phone", lambda: card("Water the tomatoes"))
key = until("the computer has it", lambda: computer.task("Water the tomatoes").get("key"))
new_task("From the phone")
until("the computer has the phone's", lambda: computer.task("From the phone"))
picture("8-board")
throw("From the phone", 1)
until("thrown to the next column, on the computer too", lambda: computer.task("From the phone")["status"] == "in_progress")
picture("8-thrown")
press("Undo")
until("not moved after all", lambda: computer.task("From the phone")["status"] == "todo")
throw("From the phone", 1)
until("thrown again", lambda: computer.task("From the phone")["status"] == "in_progress")
sh("input swipe 900 1300 200 1300 200")
until("a swipe goes to the next column", lambda: card("From the phone") and not card("Water the tomatoes"))
assert computer.task("From the phone")["status"] == "in_progress", "a swipe moves no task"
throw("From the phone", 1)
until("thrown to Done", lambda: computer.task("From the phone")["status"] == "done")
sh("input swipe 200 1300 900 1300 200")
until("and back to To do", lambda: card("Water the tomatoes"))
press(f"{key} · ")
hint = "Swipe up for the whole task"
until("the task comes up over the board", lambda: find(hint))
picture("9-task")
# (Not faster: a busy emulator may then tell only of where it began and ended, which is no swipe.)
sh("input swipe 500 1700 500 900 400")
until("swiped up, it takes the whole screen", lambda: find("Write a note") and not find(hint))
sh("input swipe 500 900 500 1700 400")
until("and down again", lambda: find(hint))
press("Mark step “Fill the can” as done")
until("the step is done on the computer", lambda: computer.task("Water the tomatoes")["steps_done"] == [1, 2])
press("Describe it")
write("Every morning")
until("saved without a button", lambda: computer.task("Water the tomatoes")["description"] == "Every morning")
press("Write a note")
write("Dry today")
picture("9-task-whole")
# (One closes the keyboard, if there is one.)
for _ in range(3):
    if not find("Make it bigger or smaller"):
        break
    sh("input keyevent KEYCODE_BACK")
until("a note that nobody sent is a note", lambda: computer.task("Water the tomatoes")["notes"] == ["Dry today"])
about = {"board": "Garden", "id": key, "author": "Claude"}
computer.ask(tool="add_note", args={**about, "text": "Dry again. The can is empty."})
until("the latest note's first sentence is on the card", lambda: find("Dry again.") and not find("The can is empty"))
computer.ask(tool="save_ai_note", args={**about, "title": "Decided", "text": "Rain water only"})
computer.ask(tool="ask_person", args={**about, "question": "Rain water only?"})
until("the question is on the card", lambda: find("Rain water only?"))
picture("9-question")
press("Answered")
until("the computer knows that it is answered", lambda: computer.task("Water the tomatoes")["notes"][-1] == "Answered")
until("and the question is gone", lambda: not find("Rain water only?"))
press(f"{key} · ")
until("the task is open again", lambda: find("Make it bigger or smaller") or find(hint))
sh("input swipe 500 1700 500 900 400")
press("AI notes (1)")
until("what the AI needs to know has its own tab", lambda: find("Rain water only"))
picture("9-ai-notes")
for _ in range(3):
    if not find("Make it bigger or smaller"):
        break
    sh("input keyevent KEYCODE_BACK")

print("-- the assistant on the computer (a pretend one)")
until("back on the board", lambda: card("Water the tomatoes"))
bubble = "Open the assistant"
assert not find(bubble), "nobody has let this phone use an assistant"
computer.ask(assistant=True)
until("now there is a bubble", lambda: find(bubble))
picture("20-bubble")
press_only(bubble)
until("the computer is asked for a chat", lambda: "open" in computer.asked)
computer.say("waking", {"manner": {"manner": {}, "chosen": False}})
until("first it asks how to write", lambda: find("How should I write to you?"))
picture("21-first")
press("Tone: calm and factual")
until("two to choose between", lambda: find("cheerful"))
picture("22-pick")
press("cheerful")
until("that is in the sentence", lambda: find("Tone: cheerful"))
press_only("Save")
until("the computer is told", lambda: any(
    isinstance(a, dict) and a.get("do", {}) != "start_anyway" and a["do"].get("manner", {}).get("cheerful") for a in computer.asked))
until("the model is on its way", lambda: find("Loading the model on CI computer."))
picture("23-waking")
computer.say("ready")
until("it is there", lambda: find("Ready"))


def tell(text):
    press("Ask or tell hubba")
    write(text)
    press_only("Send")
    until("the computer has it", lambda: {"do": {"say": text}} in computer.asked)


tell("What about the garden")
computer.say(
    {"changed": [0, {"text": f"Changed {key} · Water the tomatoes", "task": key, "can_undo": True}]},
    {"text": "It is on your list now:\n\n"}, {"text": f"- **{key}** Water the tomatoes\n- 1 of 2 steps is left\n\n"},
    {"text": "When will you do it?"},
    {"choices": [{"label": "Today", "say": "Today"}, {"label": "Tomorrow", "say": "Tomorrow"}]}, "ready")
until("it answers", lambda: find("When will you do it?") and find("Tomorrow"))
picture("24-answer")
press(f"Changed {key}")
until("the task opens over the chat", lambda: find("Make it bigger or smaller"))
picture("25-task")
sh("input keyevent KEYCODE_BACK")
until("and the chat is still there", lambda: find("Tomorrow") and not find("Make it bigger or smaller"))
press_only("Undo")
until("the computer takes it back", lambda: {"do": {"undo": 0}} in computer.asked)
computer.say({"undone": 0}, "ready")
until("it says so", lambda: find("Taken back: Changed"))
press_only("Tomorrow")
until("a press is an answer", lambda: {"do": {"say": "Tomorrow"}} in computer.asked)
computer.say({"ask": {"title": "Delete this task?", "about": f"{key} · Water the tomatoes",
                      "yes": "Delete", "no": "Keep it", "danger": True}})
until("it asks before it deletes", lambda: find("Delete this task?") and find("Waiting for you"))
picture("26-question")
press_only("Keep it")
until("the computer hears no", lambda: {"do": {"answer": False}} in computer.asked)
computer.say({"use": {"tool": "devices_run_command", "args": {"device": "CI computer", "command": "lock"}}})
until("the phone runs no commands for it", lambda: any("can't open links or run" in json.dumps(a) for a in computer.asked))
computer.say({"use": {"tool": "devices_send_text", "args": {"device": "CI computer", "text": "from the assistant"}}})
until("the phone asks before it sends", lambda: find("Send this to CI computer?"))
sent = {"t": "clipboard", "text": "from the assistant"}
assert sent not in computer.happened, "sent without a yes"
picture("27-send")
press_only("Send")
until("sent after a yes", lambda: sent in computer.happened)
until("and it says so", lambda: find("Sent text to CI computer"))
computer.say({"text": "Done."}, "ready")
press_only("How it writes")
until("the sentence is there again", lambda: find("How I write to you"))
picture("28-how")
press_only("Save")
until("back in the chat", lambda: find("Done."))
press_only("Close the assistant")
until("closed on the computer too", lambda: computer.asked[-1] == "close")
until("the board is there", lambda: card("Water the tomatoes"))
press_only(bubble)
until("a new chat", lambda: computer.asked[-1] == "open")
computer.ask(assistant=False)
until("not allowed any more: the chat ends at once", lambda: find("Can't reach CI computer"))
picture("29-gone")
press_only("Close the assistant")
until("and the bubble is gone", lambda: card("Water the tomatoes") and not find(bubble))

press("Devices")
press("Settings")
until("the settings", lambda: find("Name and wifi"))
picture("10-settings")
press("Computers")
until("the computers", lambda: find("Unpair"))
sh("input keyevent KEYCODE_BACK")
until("back to the menu", lambda: find("Name and wifi"))
press("Appearance")
until("the phone is dark, and so is hubba", lambda: find("Fjord, in use now"))
picture("10-appearance")
press("Dark theme")
until("the one in use comes first", lambda: find("Keep Fjord"))
picture("10-swipe")
sh("input swipe 900 1000 200 1000 200")
press("Use Relay")
until("another dark theme", lambda: find("Relay, in use now"))
sh("cmd uimode night no")
until("the phone is light, and so is hubba", lambda: find("Folio, in use now"))
picture("10-light")
sh("cmd uimode night yes")
until("and dark again", lambda: find("Relay, in use now"))
press("Dark theme")
until("where it was", lambda: find("Keep Relay"))
picture("10-relay")
sh("input swipe 200 1000 900 1000 200")
press("Use Fjord")
until("as from the start", lambda: find("Fjord, in use now"))
sh("input keyevent KEYCODE_BACK")
until("the menu again", lambda: find("Name and wifi"))
sh("input keyevent KEYCODE_BACK")
until("back goes back", lambda: find("Send files to CI computer"))

print("-- the app is left: what is on its way comes whole, then hubba rests")
_, sha = new_file("while-leaving.bin", 80_000_000)
computer.ask(t="send_files", device="*", files=[str(tmp / "while-leaving.bin")])
until("it is on its way", lambda: any(t["name"] == "while-leaving.bin" and t["done"]
                                      for t in computer.state["transfers"]))
sh("input keyevent KEYCODE_HOME")
sh("input keyevent KEYCODE_SLEEP")
until("while-leaving.bin is in the phone's Downloads", lambda: sha in sh(
    "sha256sum /sdcard/Download/hubba/while-leaving.bin", check=False), 90)


def rests():
    until("hubba rests", lambda: "HubbaService" not in sh(f"dumpsys activity services {APP}"), 120)
    until("the computer lost it", lambda: not (computer.phone() or {}).get("connected"), 30)


rests()

print("-- shared from another app while it rests: hubba itself never opens")
sh("input keyevent KEYCODE_WAKEUP")
sh("wm dismiss-keyguard", check=False)
# (A file hubba got itself is one it may read without another app's permission.)
files = sh("content query --uri content://media/external/downloads --projection _id:_display_name")
number = re.search(r"_id=(\d+), _display_name=to-phone.bin", files)[1]
to_phone_sha = hashlib.sha256((tmp / "to-phone.bin").read_bytes()).hexdigest()
share(f"-t application/octet-stream --eu android.intent.extra.STREAM content://media/external/downloads/{number}")
time.sleep(0.5)
picture("11-share")
time.sleep(0.5)
picture("12-share")
until("the shared file arrived whole", came("to-phone.bin", to_phone_sha))


def gone():
    now = sh("dumpsys activity activities")
    return not re.search(rf"ResumedActivity.*{re.escape(APP)}", now)


until("the sheet went away by itself", gone, 30)
share("-t text/plain --es android.intent.extra.TEXT shared-words")
until("the shared words are on the computer's clipboard",
      lambda: {"t": "clipboard", "text": "shared-words"} in computer.happened, 30)
until("the sheet went away again", gone, 30)

print("-- opened again: connected without asking anything")
open_hubba()
until("connected by itself", lambda: find("Connected"), 30)
memory = re.search(r"TOTAL PSS:\s+(\d+)", sh(f"dumpsys meminfo {APP}"))
print("MEASURED memory:", memory and f"{int(memory[1]) / 1000:.0f} MB")

print("-- a new wifi, that nobody said anything about: the computer is found all the same")
sh("svc wifi disable")
until("the computer lost it", lambda: not (computer.phone() or {}).get("connected"), 90)
until("it says why", lambda: find("Not on wifi"), 30)
press("Tasks")
new_task("Without wifi")
computer.ask(tool="create_task", args={"board": "Garden", "title": "At home meanwhile"})
press("Devices")
sh("svc wifi enable")
open_hubba()
until("connected again without a question", lambda: find("Connected"), 120)
until("the task made without wifi came along", lambda: computer.task("Without wifi"))
press("Tasks")
until("and the other way", lambda: card("At home meanwhile"))
press("Settings")
press("This phone")
until("and nobody else can see the phone", lambda: find("Only your own computers can see the phone"))

# Android's own apps crash now and then as well: shown, so nobody has to guess whose it was.
crashes = sh("logcat -d -b crash", check=False)
if crashes.count("\n") > 1:
    print("crashed on the phone:", crashes, sep="\n")
assert f"Process: {APP}," not in crashes and f">>> {APP} <<<" not in crashes, "hubba crashed"
assert f"ANR in {APP}" not in sh("logcat -d", check=False), "hubba hung for a while"
print("ALL OK")
