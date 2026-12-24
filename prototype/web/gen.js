// Draws the painted flat (home.svg.html is pasted into home.html): walls and furniture in
// isometric view, one light pool per room.   node gen.js
const fs = require("fs");
const X = (x, y, z) => [500 + (x - y) * 46, 90 + (x + y) * 23 - z * 46].map((n) => +n.toFixed(1)).join(",");
const poly = (pts, fill, more = "") => `<polygon points="${pts.map((p) => X(...p)).join(" ")}" fill="${fill}" ${more}/>`;
const box = (x, y, z, a, b, c, top, left, right) => poly([[x, y, z + c], [x + a, y, z + c], [x + a, y + b, z + c], [x, y + b, z + c]], top) + poly([[x, y + b, z], [x + a, y + b, z], [x + a, y + b, z + c], [x, y + b, z + c]], left) + poly([[x + a, y, z], [x + a, y + b, z], [x + a, y + b, z + c], [x + a, y, z + c]], right);
const floor = (x, y, a, b, c) => poly([[x, y, 0], [x + a, y, 0], [x + a, y + b, 0], [x, y + b, 0]], c, 'stroke="#2a2320" stroke-width="1"');
let s = "";
s += box(-0.2, -0.2, -0.35, 10.4, 10.4, 0.34, "#3b332d", "#241e1a", "#1c1714");
s += floor(0, 0, 5, 5, "url(#wood)") + floor(5, 0, 5, 5, "#5b6b68") + floor(0, 5, 5, 5, "#6a5a72") + floor(5, 5, 5, 5, "#73624d");
for (let i = 1; i < 10; i++) s += `<polyline points="${X(i * 0.5, 0, 0)} ${X(i * 0.5, 5, 0)}" stroke="#7d5a3c" stroke-width=".8" fill="none" opacity=".7"/>`;
const wall = "#d9cfc2", wl = "#b3a798", wr = "#978b7d";
s += box(-0.2, -0.2, 0, 10.4, 0.2, 2.3, wall, wl, wr) + box(-0.2, 0, 0, 0.2, 10.2, 2.3, wall, wl, wr);
s += poly([[1, 0, 0.9], [3.8, 0, 0.9], [3.8, 0, 1.9], [1, 0, 1.9]], "#26374f", 'stroke="#efe6da" stroke-width="3"') + poly([[6.4, 0, 0.9], [8.6, 0, 0.9], [8.6, 0, 1.9], [6.4, 0, 1.9]], "#26374f", 'stroke="#efe6da" stroke-width="3"') + poly([[0, 6.6, 0.9], [0, 8.8, 0.9], [0, 8.8, 1.9], [0, 6.6, 1.9]], "#1f2f45", 'stroke="#d8cec1" stroke-width="3"');
// living room: rug, sofa, table, plant
s += floor(1.3, 1.5, 2.8, 2.6, "#a8543f") + floor(1.5, 1.7, 2.4, 2.2, "#c06a4e") + box(0.3, 1.2, 0, 1, 3, 0.45, "#4f7a86", "#3d626d", "#335560") + box(0.1, 1.2, 0, 0.35, 3, 1, "#5b8995", "#446b76", "#3a5f69") + box(2.2, 2.1, 0, 1, 1.4, 0.4, "#d9a066", "#b07d49", "#94683c");
s += box(4.1, 0.3, 0, 0.5, 0.5, 0.5, "#c9b9a6", "#a08f7c", "#857666") + `<ellipse cx="${X(4.35, 0.55, 1.1).split(",")[0]}" cy="${X(4.35, 0.55, 1.1).split(",")[1]}" rx="24" ry="30" fill="#4d7d4a"/><ellipse cx="${+X(4.35, 0.55, 1.4).split(",")[0] - 6}" cy="${X(4.35, 0.55, 1.4).split(",")[1]}" rx="15" ry="19" fill="#639a5d"/>`;
// kitchen: counter, fridge, table
s += box(5.4, 0.1, 0, 3.4, 0.9, 0.9, "#efe8dc", "#c98f5a", "#a97545") + box(8.9, 0.1, 0, 0.9, 0.9, 1.9, "#eef1f2", "#c7ced1", "#a7b0b4") + box(6.6, 2.6, 0, 1.8, 1.2, 0.7, "#e0b27c", "#b38450", "#966d41") + box(6, 3, 0, 0.45, 0.45, 0.45, "#d8674f", "#ad4d39", "#913e2d") + box(8.7, 3, 0, 0.45, 0.45, 0.45, "#d8674f", "#ad4d39", "#913e2d");
// inner walls, low so you see over them
s += box(4.9, 0, 0, 0.2, 3.2, 0.7, wall, wl, wr) + box(0, 4.9, 0, 3.4, 0.2, 0.7, wall, wl, wr) + box(6.6, 4.9, 0, 3.4, 0.2, 0.7, wall, wl, wr);
// bedroom: bed
s += box(0.3, 6.2, 0, 3.2, 2.5, 0.5, "#e9e2ee", "#8f7fa3", "#75678a") + box(1.4, 6.2, 0.5, 2.1, 2.5, 0.12, "#8a6fb0", "#6d5690", "#5b477a") + box(0.45, 6.4, 0.5, 0.7, 0.95, 0.18, "#fff", "#d8d2de", "#c1bac9") + box(0.45, 7.55, 0.5, 0.7, 0.95, 0.18, "#fff", "#d8d2de", "#c1bac9") + box(4.9, 6.8, 0, 0.2, 3.2, 0.7, wall, wl, wr);
// hall: bench, mat
s += floor(7.4, 7.6, 1.8, 1.3, "#3f5a52") + box(8.9, 5.3, 0, 0.8, 2, 0.5, "#c08c57", "#96693d", "#7b5530") + box(5.4, 5.2, 0, 0.9, 0.5, 1.4, "#7f5b3e", "#5f4330", "#4d3626");
const rooms = { vardagsrum: [2.5, 2.5], kok: [7.5, 2.5], sovrum: [2.5, 7.5], hall: [7.5, 7.5] };
let lights = "", shades = "", hot = "";
for (const [n, [x, y]] of Object.entries(rooms)) {
  const fl = [[x - 2.5, y - 2.5, 0], [x + 2.5, y - 2.5, 0], [x + 2.5, y + 2.5, 0], [x - 2.5, y + 2.5, 0]].map((p) => X(...p)).join(" ");
  const [cx, cy] = X(x, y, 1.9).split(","), [fx, fy] = X(x, y, 0).split(",");
  shades += `<polygon class="dark ${n}" points="${fl}" fill="#0b1020"/>`;
  lights += `<g class="light ${n}"><ellipse cx="${fx}" cy="${fy}" rx="215" ry="108" fill="url(#glow)"/><circle cx="${cx}" cy="${cy}" r="60" fill="url(#glow)"/></g>`;
  hot += `<g class="lamp ${n}" data-l="${n}"><line x1="${cx}" y1="${cy - 44}" x2="${cx}" y2="${cy - 8}" stroke="#221c18" stroke-width="2"/><path d="M${cx - 20} ${+cy + 8} q20 -34 40 0z" class="shade"/><circle cx="${cx}" cy="${+cy + 9}" r="7" class="bulb"/><circle cx="${cx}" cy="${cy}" r="34" fill="transparent"/></g>`;
}
const svg = `<svg viewBox="0 -50 1000 660" preserveAspectRatio="xMidYMid meet"><defs><radialGradient id="glow"><stop offset="0" stop-color="#ffd98a" stop-opacity=".85"/><stop offset=".45" stop-color="#ffb84d" stop-opacity=".32"/><stop offset="1" stop-color="#ffb84d" stop-opacity="0"/></radialGradient><linearGradient id="wood" x2="1" y2="1"><stop stop-color="#a77c55"/><stop offset="1" stop-color="#8b6341"/></linearGradient></defs>${s}${shades}${lights}${hot}</svg>`;
fs.writeFileSync(__dirname + "/home.html", fs.readFileSync(__dirname + "/home.src.html", "utf8").replace("<!--SVG-->", svg));
