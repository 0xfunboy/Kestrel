import { setLanguage } from "./i18n.js";
import { connect, visibleText } from "./shared.js";

const canvas = document.getElementById("stage");
const ctx = canvas.getContext("2d");
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
let origin;
let scale;
let cursor = null;
let target = null;
let phase = "idle";
let voice = 0;
let marks = [];
let previous = null;

// Windows addresses individual physical pixels. Round global action coordinates
// exactly as Rust f64::round(), including negative half-way values.
const pixel = (n) => Math.sign(n) * Math.round(Math.abs(n));
const extent = (n) => Math.round(n * scale);
function point(value) {
  if (!Number.isFinite(value?.x) || !Number.isFinite(value?.y)) return null;
  return { x: pixel(value.x), y: pixel(value.y) };
}

function local(position) {
  if (!origin || !position) return null;
  const x = position.x - origin[0];
  const y = position.y - origin[1];
  // Clip the drawing at an edge, never change the position to keep it visible.
  return x >= 0 && x < canvas.width && y >= 0 && y < canvas.height ? { x, y } : null;
}

function resize() {
  // innerWidth/innerHeight are integer CSS pixels and can lose a physical
  // pixel at fractional DPI. Measure the actual fractional canvas rectangle.
  const box = canvas.getBoundingClientRect();
  const dpr = devicePixelRatio || 1;
  const width = Math.round(box.width * dpr);
  const height = Math.round(box.height * dpr);
  if (width === canvas.width && height === canvas.height && dpr === scale) return;
  canvas.width = width;
  canvas.height = height;
  scale = dpr;
  sprites.clear();
  previous = null;
  render();
}

// Keep the lens, highlights and soft halo in a tiny cached bitmap. Its odd
// physical dimensions put the exact centre of the transparent aperture on
// (x+0.5,y+0.5) without resampling on every cursor update.
const sprites = new Map();
const tones = {
  blue:   ["#36cdff", "#2375fa", "#b8ffff", "#042751"],
  gold:   ["#ffbf35", "#e67512", "#fff4af", "#572400"],
  aqua:   ["#43f1cb", "#0292be", "#c5fffa", "#004248"],
  violet: ["#ae96ff", "#5262e4", "#e1ddff", "#271850"],
  rose:   ["#ff8199", "#cb3565", "#ffe4ea", "#51122a"]
};

function lens(kind, tone, level) {
  const follow = kind === "cursor";
  const [light, deep, shine, edge] = tones[tone];
  const radius = follow ? 11 : 15;
  const half = extent(29);
  const sprite = document.createElement("canvas");
  sprite.width = sprite.height = 2 * half + 1;
  const g = sprite.getContext("2d");
  g.translate(half + 0.5, half + 0.5);
  g.scale(scale, scale);

  // The halo is fully transparent inside the aperture. A narrow dark rim
  // preserves contrast on white or busy backgrounds.
  const halo = g.createRadialGradient(0, 0, 6, 0, 0, radius + 14);
  const rim = (radius - 6) / (radius + 8);
  halo.addColorStop(0, light + "00");
  halo.addColorStop(rim, light + "a8");
  halo.addColorStop(rim + 0.18, light + ["48", "62", "7c", "96"][level]);
  halo.addColorStop(rim + 0.36, deep + ["1e", "32", "46", "5a"][level]);
  halo.addColorStop(1, deep + "00");
  g.fillStyle = halo;
  g.fillRect(-29, -29, 58, 58);

  const glass = g.createLinearGradient(-5, -radius, 5, radius);
  for (const [stop, color] of [
    [0, "#ffffff"], [0.19, shine], [0.42, light], [0.7, deep], [0.95, light], [1, shine]
  ]) glass.addColorStop(stop, color);
  function stroke(width, color) {
    g.lineWidth = width;
    g.strokeStyle = color;
    g.stroke();
  }
  g.beginPath();
  g.arc(0, 0, radius, 0, Math.PI * 2);
  stroke(4, edge + "cc");
  stroke(2.6, glass);
  g.beginPath();
  g.arc(0, 0, radius + 1, 0, Math.PI * 2);
  stroke(0.7, shine + "d9");

  g.lineCap = "round";
  g.beginPath();
  g.arc(0, 0, radius + 0.1, 3.64, 4.35);
  stroke(1.2, "#ffffff");
  g.beginPath();
  g.arc(0, 0, radius - 0.55, 0.48, 1.22);
  stroke(0.9, shine + "df");

  // Fixed targets have an outer segmented ring. Gold is reserved for
  // actions awaiting confirmation, never the moving Windows pointer.
  for (let side = 0; side < 4; side++) {
    if (kind === "target" || kind === "confirm") {
      g.beginPath();
      g.arc(0, 0, radius + 4.5, 0.46, 1.11);
      stroke(2.7, edge + "b0");
      stroke(1.5, shine);
    }
    g.beginPath();
    g.moveTo(follow ? 7.5 : 8.5, 0);
    g.lineTo(follow ? 16 : 21, 0);
    stroke(3.2, edge + "eb");
    stroke(1.65, light);
    g.beginPath();
    g.moveTo(follow ? 7.5 : 8.5, 0);
    g.lineTo(12, 0);
    stroke(1.05, "#ffffff");
    g.rotate(Math.PI / 2);
  }
  return sprite;
}

function reticle({ x, y }, kind) {
  const stateTone = { listening: "aqua", done: "aqua", thinking: "violet", error: "rose" };
  const tone = kind === "confirm" ? "gold" : kind === "cursor" ? stateTone[phase] || "blue" : "blue";
  const level = kind === "cursor" && phase === "listening" ? voice : 0;
  const key = kind + tone + level;
  if (!sprites.has(key)) sprites.set(key, lens(kind, tone, level));
  const half = extent(29);
  ctx.drawImage(sprites.get(key), x - half, y - half);
}

function drawLabel({ x, y }, label) {
  ctx.font = "600 " + extent(13) + "px 'Segoe UI', sans-serif";
  const space = extent(30);
  const padding = extent(10);
  const right = x < canvas.width / 2;
  const available = (right ? canvas.width - x : x) - space - 2 * padding - extent(4);
  const width = Math.min(available, extent(420), Math.ceil(ctx.measureText(label).width));
  if (width <= 0) return;
  const left = right ? x + space : x - space - width - 2 * padding;
  const top = Math.max(0, Math.min(canvas.height - extent(28), y - extent(14)));
  const glass = ctx.createLinearGradient(0, top, 0, top + extent(28));
  glass.addColorStop(0, "#224867ee");
  glass.addColorStop(1, "#101c2ff5");
  ctx.fillStyle = glass;
  ctx.beginPath();
  ctx.roundRect(left, top, width + 2 * padding, extent(28), extent(7));
  ctx.fill();
  ctx.strokeStyle = "#85e0ffad";
  ctx.lineWidth = Math.max(1, scale);
  ctx.stroke();
  ctx.fillStyle = "#f8fafc";
  ctx.fillText(label, left + padding, top + extent(19), width);
}

function drawShape(mark) {
  const x = mark.x - origin[0];
  const y = mark.y - origin[1];
  ctx.beginPath();
  if (mark.kind === "circle") {
    ctx.arc(pixel(mark.x) - origin[0] + 0.5, pixel(mark.y) - origin[1] + 0.5, mark.r, 0, Math.PI * 2);
  } else if (mark.kind === "highlight") {
    ctx.roundRect(x, y, mark.w, mark.h, extent(8));
    ctx.fillStyle = "rgba(56,189,248,.15)";
    ctx.fill();
  } else if (mark.kind === "arrow") {
    const endX = pixel(mark.x2) - origin[0] + 0.5;
    const endY = pixel(mark.y2) - origin[1] + 0.5;
    const angle = Math.atan2(mark.y2 - mark.y1, mark.x2 - mark.x1);
    ctx.moveTo(pixel(mark.x1) - origin[0] + 0.5, pixel(mark.y1) - origin[1] + 0.5);
    ctx.lineTo(endX, endY);
    for (const delta of [-0.45, 0.45]) {
      ctx.moveTo(endX, endY);
      ctx.lineTo(endX - extent(16) * Math.cos(angle + delta), endY - extent(16) * Math.sin(angle + delta));
    }
  }
  ctx.strokeStyle = "#071827";
  ctx.lineWidth = extent(5);
  ctx.stroke();
  ctx.strokeStyle = "#48d2ff";
  ctx.lineWidth = extent(2.5);
  ctx.stroke();
}

function drawGuide() {
  const points = [];
  for (const mark of marks) {
    if (mark.kind !== "point") {
      drawShape(mark);
      continue;
    }
    const p = local(point(mark));
    if (p) points.push({ ...p, label: mark.label });
  }
  // Prefer the latest point when two reticles would overlap. Labels and other
  // guide annotations must never obscure the centre of a point.
  const visible = [];
  for (const p of points.reverse()) {
    if (visible.some((q) => Math.hypot(p.x - q.x, p.y - q.y) < extent(58))) continue;
    visible.push(p);
    if (p.label) drawLabel(p, p.label);
  }
  for (const p of visible) {
    clearPoint(p);
    reticle(p, "guide");
  }
  return visible[0];
}

function clearPoint({ x, y }) {
  const radius = extent(29);
  ctx.clearRect(x - radius, y - radius, radius * 2 + 1, radius * 2 + 1);
}

function render() {
  // Repaint synchronously on the native event. A pointer move only needs to
  // clear the previous reticle, even on a large high-DPI monitor.
  if (previous === "guide") ctx.clearRect(0, 0, canvas.width, canvas.height);
  else if (previous) clearPoint(previous);
  previous = null;
  let position = null;
  let kind = "none";
  if (target || phase === "waiting-confirm") {
    // A keyboard-only confirmation has no pointer target. Never substitute
    // the cursor or an old guide mark for the missing position.
    position = local(target);
    kind = phase === "waiting-confirm" ? "confirm" : "target";
  } else if (origin && marks.length) {
    position = drawGuide();
    kind = "guide";
    previous = "guide";
  } else {
    position = local(cursor);
    kind = "cursor";
  }
  if (position && kind !== "guide") {
    reticle(position, kind);
    previous = position;
  }
  canvas.dataset.kind = position ? kind : "none";
  canvas.dataset.x = position ? String(position.x) : "";
  canvas.dataset.y = position ? String(position.y) : "";
}

function setOrigin(value) {
  if (!Array.isArray(value) || value.length !== 2 || !value.every(Number.isInteger)) return;
  if (origin && (origin[0] !== value[0] || origin[1] !== value[1])) {
    target = null;
    marks = [];
  }
  origin = value;
  render();
}

function setPhase(value) {
  phase = value;
  if (value !== "listening") voice = 0;
  if (value !== "waiting-confirm" && value !== "working") target = null;
  render();
}

function setMark(mark) {
  if (!mark || mark.kind === "clear") {
    marks = [];
  } else if (mark.kind !== "circle" || mark.r > 0) {
    // Guide emits avatar-target immediately followed by the labelled point.
    // Replace the temporary target so only the persistent guide is painted.
    const p = mark.kind === "point" && point(mark);
    if (p && p.x === target?.x && p.y === target.y && phase !== "waiting-confirm") target = null;
    const label = mark.label && visibleText(mark.label).slice(0, 160);
    marks.push({ ...mark, label });
    if (marks.length > 24) marks.shift();
  }
  render();
}

window.addEventListener("resize", resize);
new ResizeObserver(resize).observe(canvas, { box: "device-pixel-content-box" });
resize();
connect({
  language: setLanguage,
  "overlay-origin": setOrigin,
  "avatar-state": setPhase,
  "avatar-target": (value) => {
    target = point(value);
    render();
  },
  "cursor-position": (value) => {
    const next = point(value);
    if (next?.x === cursor?.x && next?.y === cursor?.y) return;
    cursor = next;
    if (!target && !marks.length && phase !== "waiting-confirm") render();
  },
  "mic-level": (value) => {
    // Audio affects only the outer glow, never the hotspot or aperture.
    if (phase !== "listening" || reduced.matches || !Number.isFinite(value)) return;
    const level = Math.round(Math.max(0, Math.min(1, value)) * 3);
    if (level === voice) return;
    voice = level;
    if (cursor && !target && !marks.length) render();
  },
  "overlay-mark": setMark,
  busy: (active) => { if (!active) setPhase("idle"); }
}, (status) => {
  if (!origin) setOrigin(status.overlay_origin);
}).catch(() => {
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  canvas.dataset.kind = "none";
});
