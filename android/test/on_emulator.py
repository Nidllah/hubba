#!/usr/bin/env python3
"""Tries the app in a running emulator, the way a person would: pairs it with hubba on
this computer (`other_end`, the same code), sends files both ways, also while the app
is left, and looks that hubba rests after that.

    on_emulator.py APP.apk OTHER_END
"""

import atexit
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
from pathlib import Path

APP = "io.github.nidllah.hubba.test"
apk, other_end = sys.argv[1:3]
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
        self.state, self.happened = {}, []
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
            else:
                print("computer:", line.strip())

    def ask(self, **what):
        self.p.stdin.write(json.dumps(what) + "\n")
        self.p.stdin.flush()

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
    return next((n for n in screen() if text in n["text"]), None)


def press(text, seconds=60):
    def look():
        n = find(text)
        if n is None:
            sh("input swipe 500 1200 500 700 200")
        return n

    tap(until(f"“{text}” is on the screen", look, seconds))


def picture(name):
    """Into the log: that is the only place it can be read from everywhere."""
    subprocess.run(["bash", "-c", f"adb exec-out screencap -p > {name}.png; echo PICTURE {name}; "
                    f"base64 -w 2000 {name}.png; echo END"], check=False)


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
computer = Computer()
until("the computer is on its network", lambda: computer.state.get("port"))
adb("install", "-r", apk)
sh(f"pm grant {APP} android.permission.POST_NOTIFICATIONS", check=False)
from_phone, from_phone_sha = new_file("from-phone.bin", 5_000_000)
adb("push", str(from_phone), "/sdcard/Download/from-phone.bin")
sh("am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/from-phone.bin")
sh("logcat -c", check=False)

sh(f"am start -n {APP}/io.github.nidllah.hubba.MainActivity")
until("it asks about the wifi", lambda: find("Is this your own wifi?"))
picture("1-wifi")
assert not find("Found on this wifi"), "it may not look for anyone before the answer"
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
picture("2-found")

press("Connect by address")
until("the address can be typed", lambda: find("The computer"))
sh("input text " + f"{computer.ip}:{computer.state['port']}")
press("Connect")
press("Pair with CI computer")
until("both show a code", lambda: find("The code matches"))
picture("3-code")
code = until("the computer has one", lambda: (computer.phone() or {}).get("code"))
assert find(code), f"another code than {code}"
print("ok: the same code on both")
press("The code matches")
until("paired and connected", lambda: find("CI computer: connected"))
picture("4-paired")

press("Send files to CI computer")
press("from-phone")
got = tmp / "computer" / "arrivals" / "from-phone.bin"
until("the phone's file arrived whole", lambda: got.exists()
      and hashlib.sha256(got.read_bytes()).hexdigest() == from_phone_sha)
until("back in hubba", lambda: find("hubba test"))

_, sha = new_file("to-phone.bin", 20_000_000)
arrives("to-phone.bin", sha)
computer.ask(t="send_text", device="*", text="hej")
picture("5-files")

print("-- the app is left: what is on its way comes whole, then hubba rests")
_, sha = new_file("while-leaving.bin", 80_000_000)
computer.ask(t="send_files", device="*", files=[str(tmp / "while-leaving.bin")])
until("it is on its way", lambda: any(t["name"] == "while-leaving.bin" and t["done"]
                                      for t in computer.state["transfers"]))
sh("input keyevent KEYCODE_HOME")
sh("input keyevent KEYCODE_SLEEP")
until("while-leaving.bin is in the phone's Downloads", lambda: sha in sh(
    "sha256sum /sdcard/Download/hubba/while-leaving.bin", check=False), 90)
until("hubba rests", lambda: "HubbaService" not in sh(f"dumpsys activity services {APP}"), 120)
until("the computer lost it", lambda: not (computer.phone() or {}).get("connected"), 30)

print("-- opened again: connected without asking anything")
sh("input keyevent KEYCODE_WAKEUP")
sh("wm dismiss-keyguard", check=False)
sh(f"am start -n {APP}/io.github.nidllah.hubba.MainActivity")
until("connected by itself", lambda: find("CI computer: connected"), 30)
memory = re.search(r"TOTAL PSS:\s+(\d+)", sh(f"dumpsys meminfo {APP}"))
print("MEASURED memory:", memory and f"{int(memory[1]) / 1000:.0f} MB")

print("-- after wifi off and on it hides again until asked")
sh("svc wifi disable")
until("the computer lost it", lambda: not (computer.phone() or {}).get("connected"), 90)
sh("svc wifi enable")
sh(f"am start -n {APP}/io.github.nidllah.hubba.MainActivity")
press("Yes, it", 120)
until("connected again by itself", lambda: find("CI computer: connected"), 120)

log = sh("logcat -d", check=False)
assert "FATAL EXCEPTION" not in log and "Fatal signal" not in log, log[-20000:]
print("ALL OK")
