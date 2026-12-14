/**
 * Snow for Windows — прозрачный оверлей поверх всего монитора, клики насквозь.
 * Положения настоящих окон и панели задач отдаёт Rust (`scan`, раз в кадр), снег — тот же движок, что в ролике V-1726
 * (`src/snow/field.ts`). Настройки приходят из трея событием `snow:set`.
 * Без Tauri (обычный браузер, vite) — предпросмотр с нарисованными окнами, их можно таскать мышью.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { SnowField, type Host } from './src/field';

type R = { id: string; x: number; y: number; w: number; h: number; max: boolean };
type Scan = { ox: number; oy: number; wins: R[]; bar: R | null; cx: number; cy: number; btn: boolean };
type Settings = { level: number; over: boolean; paused: boolean; full?: boolean; clear?: boolean; toast?: boolean };
type Init = { level: number; over: boolean; paused: boolean; first: boolean; test: boolean };

const TAURI = '__TAURI_INTERNALS__' in window;
const INIT: Init = (window as unknown as { __SNOW__?: Init }).__SNOW__ ?? { level: 1, over: true, paused: false, first: true, test: false };
const q = new URLSearchParams(location.search);

// уровни снегопада: снежинок в секунду на 1000 px ширины и скорость накопления
const LEVELS = [
  { rate: 16, accum: 1.3 },  // Light
  { rate: 32, accum: 2.0 },  // Normal
  { rate: 75, accum: 3.2 },  // Blizzard
];

const W = innerWidth, H = innerHeight;
const dpr = devicePixelRatio || 1;
let hosts: Host[] = [];
const field = new SnowField(() => hosts, {
  width: W, height: H,
  res: Math.min(1.5, dpr),
  rate: LEVELS[INIT.level]?.rate ?? 32,
  maxDepth: 28,
  seed: Date.now() % 9973,
  overlay: true,
});
document.body.append(field.back, field.front);

const st: Settings = { level: INIT.level, over: INIT.over, paused: INIT.paused };
function apply() {
  const L = LEVELS[st.level] ?? LEVELS[1];
  field.rate = L.rate; field.accum = L.accum * (INIT.test ? 8 : 1);
  field.overWindows = st.over;
  const show = !st.paused && !st.full;
  field.back.style.display = field.front.style.display = show ? '' : 'none';
}
apply();

// ── подсказка при первом запуске / повторном запуске exe ──────────────
const toast = document.createElement('div');
toast.className = 'toast';
toast.innerHTML = '❄ <b>Snow for Windows</b> is running.<br>Fling or shake a window to knock the snow off.<br>Settings — the snowflake icon in the tray.';
document.body.appendChild(toast);
let toastT: number | undefined;
function showToast() {
  toast.classList.add('on');
  clearTimeout(toastT);
  toastT = window.setTimeout(() => toast.classList.remove('on'), 7000);
}

// ── окна ───────────────────────────────────────────────────────────────
let scan: Scan = { ox: 0, oy: 0, wins: [], bar: null, cx: -9999, cy: -9999, btn: false };
function toHosts(s: Scan): Host[] {
  const k = 1 / dpr, n = s.wins.length;
  const list: Host[] = s.wins.map((r, i) => ({
    id: r.id,
    rect: { x: (r.x - s.ox) * k, y: (r.y - s.oy) * k, w: r.w * k, h: r.h * k },
    z: n - i,                          // список идёт сверху вниз по глубине
    radius: r.max ? 0 : 8,
  }));
  if (s.bar) list.push({ id: 'bar', rect: { x: (s.bar.x - s.ox) * k, y: (s.bar.y - s.oy) * k, w: s.bar.w * k, h: s.bar.h * k }, z: 100000, bar: true });
  return list;
}

let inflight = false;
function poll() {
  if (!TAURI || inflight) return;
  inflight = true;
  invoke<Scan>('scan').then((s) => { scan = s; hosts = toHosts(s); }, () => {}).finally(() => { inflight = false; });
}

// ── предпросмотр в браузере ────────────────────────────────────────────
if (!TAURI) {
  document.body.classList.add('preview');
  const mocks = [
    { id: 'a', x: 140, y: 160, w: 760, h: 420 },
    { id: 'b', x: 620, y: 420, w: 520, h: 320 },
  ];
  const els = mocks.map((m) => { const el = document.createElement('div'); el.className = 'mock'; document.body.insertBefore(el, field.front); return el; });
  const order = mocks.map((m) => m.id);
  const sync = () => {
    mocks.forEach((m, i) => Object.assign(els[i].style, { left: `${m.x}px`, top: `${m.y}px`, width: `${m.w}px`, height: `${m.h}px`, zIndex: String(order.indexOf(m.id) + 1) }));
    const top = [...mocks].sort((a, b) => order.indexOf(b.id) - order.indexOf(a.id));
    scan = { ...scan, wins: top.map((m) => ({ ...m, max: false })), bar: { id: 'bar', x: 0, y: H - 48, w: W, h: 48, max: false } };
    hosts = toHosts(scan);
  };
  sync();
  let drag: { m: (typeof mocks)[0]; dx: number; dy: number } | null = null;
  addEventListener('pointerdown', (e) => {
    const hit = [...mocks].sort((a, b) => order.indexOf(b.id) - order.indexOf(a.id)).find((m) => e.clientX >= m.x && e.clientX <= m.x + m.w && e.clientY >= m.y && e.clientY <= m.y + 40);
    if (hit) { drag = { m: hit, dx: e.clientX - hit.x, dy: e.clientY - hit.y }; order.splice(order.indexOf(hit.id), 1); order.push(hit.id); sync(); }
  });
  addEventListener('pointermove', (e) => {
    scan.cx = e.clientX; scan.cy = e.clientY; scan.btn = !!drag;
    if (drag) { drag.m.x = e.clientX - drag.dx; drag.m.y = e.clientY - drag.dy; sync(); }
  });
  addEventListener('pointerup', () => { drag = null; scan.btn = false; });
  addEventListener('keydown', (e) => {
    if (e.key === 'f') field.fillTo(24);
    if (e.key === 'c') field.fillTo(0);
    if (e.key === '1' || e.key === '2' || e.key === '3') { st.level = Number(e.key) - 1; apply(); }
  });
  // для автопроверки (Playwright): двигать окно скриптом
  (window as unknown as { __mock: unknown }).__mock = { mocks, sync, field };
  if (q.has('fill')) field.fillTo(Number(q.get('fill')));
}

// ── события из Rust ────────────────────────────────────────────────────
if (TAURI) {
  listen<Settings>('snow:set', (e) => {
    const s = e.payload;
    st.level = s.level; st.over = s.over; st.paused = s.paused; st.full = !!s.full;
    if (s.clear) field.fillTo(0);
    if (s.toast) showToast();
    apply();
  });
  // сразу тонкий слой — эффект виден с первой секунды (окна появятся после первого scan)
  setTimeout(() => field.fillTo(INIT.test ? 18 : 7), 300);
}

// ── цикл ──────────────────────────────────────────────────────────────
let last = performance.now();
let frames = 0, fpsT = last, lastPoll = 0;
function frame(now: number) {
  const dt = Math.min(0.05, (now - last) / 1000);
  last = now;
  const idle = st.paused || st.full;
  if (!idle || now - lastPoll > 500) { poll(); lastPoll = now; }
  if (!idle) {
    // курсор смахивает снег, пока кнопка мыши не зажата (иначе — тащим окно, не чистим)
    const k = 1 / dpr;
    field.cursor((scan.cx - scan.ox) * k, (scan.cy - scan.oy) * k, !scan.btn);
    field.step(dt);
  }
  frames++;
  if (now - fpsT > 5000) {
    if (TAURI && INIT.test) invoke('snow_log', { line: JSON.stringify({ fps: Math.round((frames * 1000) / (now - fpsT)), hosts: hosts.length, ...field.stats(), ledges: field.ledgeStats() }) }).catch(() => {});
    frames = 0; fpsT = now;
  }
  requestAnimationFrame(frame);
}

if (TAURI) {
  invoke('snow_ready').catch(() => {});
  if (INIT.first) setTimeout(showToast, 800);
}
requestAnimationFrame(frame);
