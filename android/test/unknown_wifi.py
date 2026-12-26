#!/usr/bin/env python3
"""A phone on a wifi nobody said anything about (`net::Use::Quiet`), with made-up networks
on this computer. It pairs at home, and then

1. connects again by itself after the wifi was gone, without asking and without telling
   anyone else there that it exists,
2. finds the computer at a new address,
3. is lured by a stranger who has the computer's address and claims to be it,
4. is on a stranger's wifi that passes everything on to the real computer at home.

    sudo unknown_wifi.py OTHER_END      (needs ip and tcpdump)
"""

import atexit
import json
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

other_end = str(Path(sys.argv[1]).resolve())
tmp = Path(tempfile.mkdtemp())
SECRET = "not for strangers"
running = []


def run(command, check=True):
    return subprocess.run(command.split(), check=check, capture_output=True, text=True).stdout


def clean():
    for p in running:
        p.kill()
    for name in ("hphone", "hcomputer", "hstranger", "hhelper"):
        run(f"ip netns del {name}", check=False)
    for bridge in ("hhome", "hcafe"):
        run(f"ip link del {bridge}", check=False)


def join(who, adapter, bridge, address):
    """`who` gets an adapter on that network."""
    plug = f"h{address.split('.')[-1]}{bridge[1]}"
    run(f"ip link add {plug} type veth peer name {adapter} netns {who}")
    run(f"ip link set {plug} master {bridge} up")
    run(f"ip -n {who} addr add {address}/24 broadcast + dev {adapter}")
    run(f"ip -n {who} link set {adapter} up")


class Hubba:
    def __init__(self, who, adapter, *flags):
        self.state = {}
        self.happened = []
        self.p = subprocess.Popen(
            ["ip", "netns", "exec", who, other_end, str(tmp / who), who, adapter, "192.168.77.1", *flags],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        running.append(self.p)
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.p.stdout:
            kind, _, rest = line.partition(" ")
            if kind == "STATE":
                self.state = json.loads(rest)
            elif kind == "HAPPENED":
                self.happened += json.loads(rest)

    def ask(self, **what):
        self.p.stdin.write(json.dumps(what) + "\n")
        self.p.stdin.flush()

    def connected(self):
        return any(d["paired"] and d["connected"] for d in self.state.get("devices", []))

    def stop(self):
        self.p.kill()
        self.p.wait()


class Heard:
    """Everything the phone sends, as the others on its wifi can hear it."""

    def __init__(self):
        self.file = tmp / f"heard-{time.time()}.pcap"
        self.p = subprocess.Popen(
            ["ip", "netns", "exec", "hphone", "tcpdump", "-U", "-Q", "out", "-w", str(self.file)],
            stderr=subprocess.PIPE, text=True,
        )
        running.append(self.p)
        while "listening on" not in self.p.stderr.readline():
            assert self.p.poll() is None, "tcpdump doesn't run"

    def check(self):
        time.sleep(1)
        self.p.terminate()
        self.p.wait()
        lines = run(f"tcpdump -nn -r {self.file} udp or icmp").splitlines()
        assert not lines, f"the phone made itself heard: {lines[:5]}"
        said = self.file.read_bytes()
        assert said.count(b"hphone") == 0, "its name could be read"
        assert SECRET.encode() not in said
        assert phone_id[:16].encode() not in said and bytes.fromhex(phone_id)[:8] not in said
        ports = set(re.findall(r"> \S+\.(\d+): Flags \[S\]", run(f"tcpdump -nn -r {self.file} tcp")))
        print("   the phone was silent, and only knocked on port", ports or "nothing")


def until(what, look, seconds=40):
    end = time.time() + seconds
    while time.time() < end:
        if look():
            print("ok:", what, flush=True)
            return
        time.sleep(0.1)
    print("phone:", json.dumps(phone.state, indent=1))
    raise SystemExit(f"FAILED: {what}")


def text_arrives():
    # (The same text again wouldn't be put on the clipboard again.)
    text = f"{SECRET} {time.time()}"
    phone.ask(t="send_text", device="*", text=text)
    until("a text comes across", lambda: {"t": "clipboard", "text": text} in computer.happened)


def unasked():
    assert phone.state["network"]["state"] == "new", phone.state["network"]


clean()
atexit.register(clean)
for name in ("hphone", "hcomputer", "hstranger"):
    run(f"ip netns add {name}")
    run(f"ip -n {name} link set lo up")
for bridge in ("hhome", "hcafe"):
    run(f"ip link add {bridge} type bridge")
    run(f"ip link set {bridge} up")
join("hphone", "wlan0", "hhome", "192.168.77.5")
join("hcomputer", "eth0", "hhome", "192.168.77.20")

print("-- at home: the person says yes to the wifi and to the code")
computer = Hubba("hcomputer", "eth0", "--trust", "--yes")
phone = Hubba("hphone", "wlan0", "--trust", "--yes")
until("the phone finds the computer", lambda: phone.state.get("devices"))
phone.ask(t="pair", device="*")
until("paired", phone.connected)
phone_id = computer.state["devices"][0]["id"]
computer_id = phone.state["devices"][0]["id"]
text_arrives()

print("-- 1. the wifi was gone, and the person isn't asked")
phone.stop()
heard = Heard()
phone = Hubba("hphone", "wlan0", "--again")
until("connected by itself", phone.connected)
unasked()
phone.ask(t="rescan")
text_arrives()
heard.check()

print("-- 2. the computer got another address")
phone.stop()
run("ip -n hcomputer addr flush dev eth0")
run("ip -n hcomputer addr add 192.168.77.21/24 broadcast + dev eth0")
heard = Heard()
phone = Hubba("hphone", "wlan0", "--again")
until("connected by itself, when the computer said where it is", phone.connected, 60)
unasked()
heard.check()

print("-- 3. a stranger's wifi with the same addresses: they say they are the computer")
phone.stop()
run("ip -n hphone link del wlan0")
join("hphone", "wlan0", "hcafe", "192.168.77.5")
join("hstranger", "eth0", "hcafe", "192.168.77.21")
stranger = Hubba("hstranger", "eth0", "--trust", "--yes")
until("the stranger listens", lambda: stranger.state.get("port"))
heard = Heard()
phone = Hubba("hphone", "wlan0", "--again")
time.sleep(1)
claim = json.dumps({"hubba": 1, "id": computer_id, "name": "hcomputer",
                    "port": stranger.state["port"]})
script = ("import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); "
          "s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1); "
          f"s.sendto({claim.encode()!r}, ('192.168.77.255', 41820))")
for _ in range(4):
    subprocess.run(["ip", "netns", "exec", "hstranger", sys.executable, "-c", script], check=True)
    time.sleep(2)
assert not phone.connected()
met = [d for d in stranger.state["devices"] if d["id"] != computer_id]  # (its own claim)
assert not met, f"the stranger met {met}"
print("ok: the stranger learned nothing")
heard.check()

print("-- 4. the stranger passes everything on to the real computer")
phone.stop()
stranger.stop()
run("ip netns add hhelper")
join("hhelper", "eth0", "hhome", "192.168.77.99")
PASS_ON = """
import socket, sys, threading
where, to, port, log = sys.argv[1], sys.argv[2], int(sys.argv[3]), open(sys.argv[4], 'ab', 0)
def pump(a, b):
    try:
        while data := a.recv(65536):
            log.write(data)
            b.sendall(data)
    except OSError:
        pass
if where == 'wifi':
    l = socket.create_server((to, port))
else:
    l = socket.socket(socket.AF_UNIX)
    l.bind(sys.argv[5])
    l.listen()
print('ready', flush=True)
while True:
    a, _ = l.accept()
    if where == 'wifi':
        b = socket.socket(socket.AF_UNIX)
        b.connect(sys.argv[5])
    else:
        b = socket.create_connection((to, port))
    for x, y in ((a, b), (b, a)):
        threading.Thread(target=pump, args=(x, y), daemon=True).start()
"""
passed = tmp / "passed"
for who, where in (("hhelper", "home"), ("hstranger", "wifi")):
    p = subprocess.Popen(
        ["ip", "netns", "exec", who, sys.executable, "-c", PASS_ON, where, "192.168.77.21",
         str(computer.state["port"]), str(passed), str(tmp / "between")],
        stdout=subprocess.PIPE, text=True,
    )
    running.append(p)
    assert p.stdout.readline() == "ready\n"
heard = Heard()
phone = Hubba("hphone", "wlan0", "--again")
until("the phone talks to the real computer, through the stranger", phone.connected)
unasked()
phone.ask(t="rescan")
text_arrives()
heard.check()
through = passed.read_bytes()
assert len(through) > 1000, "nothing went through the stranger"
for what in (SECRET.encode(), b"hphone", b"hcomputer", phone_id.encode(), bytes.fromhex(phone_id)):
    assert what not in through, f"the stranger could read {what}"
print(f"ok: the stranger passed on {len(through)} bytes and could read none of it")
print("ALL OK")
