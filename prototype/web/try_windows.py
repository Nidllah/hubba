"""PROTOTYPE (T-208): opens hubba on Windows, uses the web page like a person, measures."""
import base64, ctypes as C, ctypes.wintypes as W, io, json, os, shutil, subprocess, sys, time, urllib.request
import psutil
from PIL import ImageGrab
exe, gl = sys.argv[1], sys.argv[2:]
u = C.windll.user32
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))
here = os.path.dirname(os.path.abspath(__file__))
data = os.path.join(os.environ["TEMP"], "hubba-web-try" + "".join(gl))
shutil.rmtree(data, ignore_errors=True); os.makedirs(data)
log = open("server.log", "w+")
server = subprocess.Popen(["node", os.path.join(here, "server.js"), "8124"], stdout=log)
SHOTS = os.environ.get("SHOTS", "1") == "1"

import atexit
atexit.register(lambda: print("LOG", open("hubba.log").read() if os.path.exists("hubba.log") else "none", said()[-3000:], os.listdir(os.path.join(data, "my-plugins")), flush=True))
def said(): return open("server.log").read()
def state(): return json.load(urllib.request.urlopen("http://localhost:8124/state"))
os.makedirs(os.path.join(data, "my-plugins"))
shutil.copy(os.path.join(here, "plugin", "target", "wasm32-unknown-unknown", "release", "webdemo.wasm"), os.path.join(data, "my-plugins"))
json.dump({"plugins": {"webdemo": {"web": {"http://localhost:8124": {"allowed": True, "also": ["127.0.0.2"]}}}}}, open(os.path.join(data, "my-plugins", "permissions.json"), "w"))
WEB = os.path.join(data, "my-plugins", ".web")
print("PLUGIN", [(f, os.path.getsize(os.path.join(data, "my-plugins", f))) for f in os.listdir(os.path.join(data, "my-plugins"))], subprocess.run([exe, "tools"], env=dict(os.environ, HUBBA_DATA_DIR=data), capture_output=True, text=True, encoding="utf-8").stderr, flush=True)
def start(page):
    json.dump({"last_plugin": page, "check_updates": False}, open(os.path.join(data, "settings.json"), "w"))
    env = dict(os.environ, HUBBA_DATA_DIR=data, HUBBA_PERF="1")
    p = subprocess.Popen([exe], env=env, stderr=open("hubba.log", "a"))
    for _ in range(100):
        time.sleep(0.2); h = find(p.pid)
        if h: break
    print('GL loaded', [m.path for m in psutil.Process(p.pid).memory_maps() if 'opengl32' in m.path or 'gallium' in m.path] if p.poll() is None else ('DIED', p.poll(), open('hubba.log').read()), flush=True)
    time.sleep(1); u.SetWindowPos(h, 0, 0, 0, 1010, 720, 0x40); u.SetForegroundWindow(h); time.sleep(1)
    return p, h
CB = C.WINFUNCTYPE(C.c_bool, W.HWND, W.LPARAM)
def find(pid):
    out = []
    def f(h, _):
        q = W.DWORD(); u.GetWindowThreadProcessId(h, C.byref(q)); t = C.create_unicode_buffer(50); u.GetWindowTextW(h, t, 50)
        if q.value == pid and u.IsWindowVisible(h) and t.value == "hubba": out.append(h)
        return True
    u.EnumWindows(CB(f), 0); return out[0] if out else None
def web(h):
    c = u.FindWindowExW(h, None, "hubba-web", None)
    if not c: return None
    r = W.RECT(); u.GetWindowRect(c, C.byref(r)); return (r.left, r.top, r.right - r.left, r.bottom - r.top, bool(u.IsWindowVisible(c)))
def click(x, y, wait=0.6):
    u.SetCursorPos(int(x), int(y)); time.sleep(0.2); u.mouse_event(2, 0, 0, 0, 0); time.sleep(0.05); u.mouse_event(4, 0, 0, 0, 0); time.sleep(wait)
def key(*vks):
    for v in vks: u.keybd_event(v, 0, 0, 0)
    for v in reversed(vks): u.keybd_event(v, 0, 2, 0)
    time.sleep(0.3)
def typ(s):
    for ch in s: key(ord(ch.upper())); time.sleep(0.03)
def shot(name):
    im = ImageGrab.grab(); b = io.BytesIO(); im.convert("RGB").save(b, "JPEG", quality=72)
    if SHOTS: print(f"SHOT {name} {base64.b64encode(b.getvalue()).decode()}", flush=True)
    return im
def mem(p, what):
    me = psutil.Process(p.pid); kids = me.children(recursive=True)
    f = lambda q: q.memory_info()
    own = f(me); k = []
    for q in kids:
        try: k.append((q.name(), f(q)))
        except psutil.Error: pass
    mb = lambda n: round(n / 1048576)
    print(f"MEM {what}: hubba private {mb(own.private)} working {mb(own.wset)} | web view {len(k)} processes private {mb(sum(m.private for _, m in k))} working {mb(sum(m.wset for _, m in k))}", flush=True)
def lamp(r, sx, sy):
    x, y, w, h, _ = r; top = 43; s = min(w / 1000, (h - top) / 660)
    return x + w / 2 + (sx - 500) * s, y + top + (h - top) / 2 + (sy - 280) * s
def check(what, ok): print(("PASS " if ok else "FAIL ") + what, flush=True)

U = "http://localhost:8124"
p, h = start("webdemo"); time.sleep(5); x, y, w, hh, _ = web(h)
click(x + 167, y - 24, 2); u.SetCursorPos(x + 300, y + 60)
for _ in range(20):
    if web(h)[1] < 400: break
    u.mouse_event(0x800, 0, 0, C.c_ulong(-120 & 0xffffffff), 0); time.sleep(0.4)
time.sleep(1); q = web(h); shot("11-second"); print("SECOND", q)
click(q[0] + 48, q[1] + 166, 2); shot("12-link-out"); q2 = web(h); print("STRIP", q, q2, "ESCAPED" in said()); check("a link out is stopped and offered", q2[1] > q[1] and "ESCAPED" not in said())
click(q2[0] + 70, q2[1] + 140, 2); check("a new window to the same address opens here", said().count("page opened") >= 3); shot("13-home-again")
p.kill(); time.sleep(2)
server.kill()
