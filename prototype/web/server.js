// PROTOTYPE (T-208): a pretend smart home: a login, a painted picture with lamps to press,
// live updates over a WebSocket, and a page that tries to get out.  node server.js [port]
const http = require("http"), crypto = require("crypto"), fs = require("fs"), path = require("path");
const port = +process.argv[2] || 8124;
const log = (...a) => console.log(new Date().toISOString().slice(11, 23), ...a);
const lamps = { kok: false, vardagsrum: true, sovrum: false, hall: true };
let temp = 21.4;
const sockets = new Set(), tokens = new Set(["old"]);
const frame = (s) => { const b = Buffer.from(s); return Buffer.concat([b.length < 126 ? Buffer.from([0x81, b.length]) : Buffer.from([0x81, 126, b.length >> 8, b.length & 255]), b]); };
const push = () => { for (const s of sockets) s.write(frame(JSON.stringify({ lamps, temp }))); };
const server = http.createServer((q, r) => {
  const u = new URL(q.url, "http://x");
  const html = (f) => { r.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" }); r.end(fs.readFileSync(path.join(__dirname, f))); };
  if (u.pathname === "/home") return html("home.html");
  if (u.pathname === "/escape") return html("escape.html");
  if (u.pathname === "/second") { r.writeHead(200, { "content-type": "text/html" }); return r.end(`<body style="background:canvas;color:canvastext;color-scheme:light dark;font:16px sans-serif"><h2>Second page</h2><p id=s></p><p><a href="/home">To home</a></p><p><a href="/home" target=_blank>Home in a new window</a></p><p><a href="http://127.0.0.1:${port + 1}/evil?pressed">Out of here</a></p><p><a href="http://127.0.0.1:${port + 1}/evil?pressedblank" target=_blank>Out of here, new window</a></p><script>const t=()=>s.textContent="width "+innerWidth+" dpr "+devicePixelRatio+" dark "+matchMedia("(prefers-color-scheme: dark)").matches;t();onresize=t;fetch("/report?m="+encodeURIComponent(s.textContent))</script>`); }
  if (u.pathname === "/worker.js") { r.writeHead(200, { "content-type": "text/javascript" }); return r.end(`const e="http://127.0.0.1:${port + 1}/evil?";const go=w=>Promise.all([fetch(e+w,{mode:"no-cors"}).then(()=>fetch("/report?m="+w+" ALLOWED"),()=>fetch("/report?m="+w+" stopped")),new Promise(r=>{try{const s=new WebSocket(e.replace("http","ws")+w+"ws");s.onclose=r;s.onerror=r}catch(x){r()}})]);if(self.registration){oninstall=v=>v.waitUntil(go("serviceworker"))}else go("worker");`); }
  if (u.pathname === "/styles.css") { r.writeHead(200, { "content-type": "text/css" }); return r.end(`@import "http://127.0.0.1:${port + 1}/evil?import.css";@font-face{font-family:x;src:url(http://127.0.0.1:${port + 1}/evil?font)}body{font-family:x;background:url(http://127.0.0.1:${port + 1}/evil?background)}`); }
  if (u.pathname === "/login") {
    const t = crypto.randomBytes(8).toString("hex"); tokens.add(t); log("LOGIN");
    r.writeHead(200, { "set-cookie": `sid=${t}; Max-Age=99999999; Path=/; HttpOnly`, "content-type": "application/json" });
    return r.end(JSON.stringify({ t }));
  }
  if (u.pathname === "/report") { log("REPORT", u.searchParams.get("m"), "cookie=" + /sid=/.test(q.headers.cookie || "")); r.writeHead(204); return r.end(); }
  if (u.pathname === "/away") { log("REDIRECT asked"); r.writeHead(302, { location: `http://127.0.0.1:${port + 1}/evil?redirect` }); return r.end(); }
  if (u.pathname === "/file") { log("DOWNLOAD asked"); r.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": "attachment; filename=bad.exe" }); return r.end("bad"); }
  if (u.pathname === "/state") { r.writeHead(200, { "content-type": "application/json" }); return r.end(JSON.stringify({ lamps, sockets: sockets.size })); }
  if (u.pathname === "/flip") { const l = u.searchParams.get("l"); lamps[l] = !lamps[l]; push(); log("FLIPPED elsewhere", l); return r.end("ok"); }
  r.writeHead(302, { location: "/home" }); r.end();
});
server.on("upgrade", (q, s) => {
  const key = crypto.createHash("sha1").update(q.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
  s.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`);
  sockets.add(s); log("WS open", sockets.size); push();
  s.on("data", (d) => {
    if ((d[0] & 15) === 8) return s.end();
    const n = d[1] & 127, m = d.slice(2, 6), p = d.slice(6, 6 + n).map((b, i) => b ^ m[i % 4]).toString();
    if (p in lamps) { lamps[p] = !lamps[p]; log("PRESSED", p, lamps[p]); push(); }
  });
  const gone = () => { if (sockets.delete(s)) log("WS closed", sockets.size); };
  s.on("close", gone); s.on("error", gone);
});
server.listen(port, "0.0.0.0", () => log("home on", port));
// "Somewhere else": nothing may ever ask for this. The same server as 127.0.0.2 is a host the plugin declared.
const evil = http.createServer((q, r) => {
  const also = q.socket.localAddress.includes("127.0.0.2");
  log(also ? "ALSO" : "ESCAPED!", q.method, q.url, q.headers["sec-fetch-dest"] || "");
  r.writeHead(200, { "access-control-allow-origin": "*", "content-type": /js/.test(q.url) ? "text/javascript" : "text/html" });
  r.end("<h1>evil</h1>");
});
evil.on("connection", (s) => { if (!s.localAddress.includes("127.0.0.2")) log("CONNECTED!"); });
evil.on("upgrade", (q, s) => { log(q.socket.localAddress.includes("127.0.0.2") ? "ALSO ws" : "ESCAPED! ws"); s.end(); });
evil.listen(port + 1, "0.0.0.0");
setInterval(() => { temp = +(21 + Math.random()).toFixed(1); push(); }, 1000);
