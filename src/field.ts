/**
 * Снег на рабочем столе (R-0591 «snow on Mac» → Windows): частицы падают, копятся сугробами на верхних кромках окон
 * и на панели задач; резкое движение окна срывает сугроб, курсор смахивает и толкает снег.
 *
 * Координаты — пиксели стола. Окна («полки») отдаёт хозяин через `hosts()`: прямоугольник + порядок по глубине.
 * Сугроб полки — карта высот по столбцам шириной CW, привязанная к левому краю окна (едет вместе с окном).
 * Рисует на двух холстах: `back` — дальний снег под окнами, `front` — снег и сугробы поверх окон.
 */

export type Rect = { x: number; y: number; w: number; h: number };
/** noLand — окно закрывает то, что под ним, но снег на нём не копится (развёрнутое: кромка у самого верха экрана) */
export type Host = { id: string; rect: Rect; z: number; radius?: number; bar?: boolean; noLand?: boolean };

export type SnowOptions = {
  width: number;
  height: number;
  res?: number;          // плотность пикселей холста
  rate?: number;         // снежинок в секунду на 1000 px ширины (передний слой)
  accum?: number;        // сколько площади оставляет одна снежинка (ускорение накопления для показа)
  maxDepth?: number;     // предел высоты сугроба, px
  seed?: number;
  wind?: number;         // px/с, постоянный ветер
  onEvent?: (e: { t: number; kind: 'shed' | 'brush' | 'spill'; mass: number; x: number; y: number }) => void;
  /** оверлей поверх настоящего стола (snow-app): дальний снег не рисуется внутри окон — окна «закрывают» его */
  overlay?: boolean;
};

const CW = 2;            // ширина столбца сугроба, px
const G = 1900;          // ускорение свободного падения комков, px/с²

type P = {
  x: number; y: number; vx: number; vy: number;
  r: number; a: number;
  d?: number;             // глубина снежинки 0..1 (оверлей): решает, на какое из окон друг под другом она сядет
  kind: 0 | 1 | 2 | 3;     // 0 — снежинка, 1 — комок/пыль (летит по баллистике), 2 — дальняя снежинка
  mass: number;          // сколько площади отдаст сугробу при приземлении
  ph: number;            // фаза покачивания
  life: number;
  from?: string;         // сорван с этого окна — летит перед ним и на него не садится
};

type Ledge = {
  host: Host;
  h: Float32Array;       // высота сугроба в столбце
  n: number;
  x: number; y: number;  // где была полка в прошлом шаге
  vx: number; vy: number; ax: number; ay: number;
  spillL: number; spillR: number;
  seen: number;
  glint: Float32Array;   // искры на поверхности
  top?: Float32Array; base?: Float32Array;  // буферы отрисовки (без выделения памяти каждый кадр)
};

function mulberry(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function sprite(r: number, soft: number) {
  const s = Math.ceil(r * 2 + soft * 2 + 2);
  const c = document.createElement('canvas');
  c.width = c.height = s;
  const g = c.getContext('2d')!;
  const gr = g.createRadialGradient(s / 2, s / 2, 0, s / 2, s / 2, s / 2);
  gr.addColorStop(0, 'rgba(255,255,255,1)');
  gr.addColorStop(Math.min(0.95, r / (r + soft)), 'rgba(245,249,255,.85)');
  gr.addColorStop(1, 'rgba(235,242,255,0)');
  g.fillStyle = gr;
  g.fillRect(0, 0, s, s);
  return c;
}

export class SnowField {
  readonly back: HTMLCanvasElement;
  readonly front: HTMLCanvasElement;
  private bctx: CanvasRenderingContext2D;
  private fctx: CanvasRenderingContext2D;
  private W: number; private H: number; private res: number;
  private rnd: () => number;
  private parts: P[] = [];
  private ledges = new Map<string, Ledge>();
  private sprites: HTMLCanvasElement[] = [];
  private spawnAcc = 0; private farAcc = 0;
  private cur: { x: number; y: number; vx: number; vy: number; on: boolean; t: number } = { x: -999, y: -999, vx: 0, vy: 0, on: false, t: 0 };
  /** где курсор чистил в прошлом шаге — чтобы вести срез сплошной полосой, а не точками кадров */
  private lastBrush: { x: number; y: number } | null = null;
  private hostsFn: () => Host[];
  private src: string | undefined;
  t = 0;
  rate: number; accum: number; maxDepth: number; wind: number;
  falling = true;
  overlay = false;
  /** оверлей: ближние снежинки летят и поверх окон (false — только над столом, сугробы на кромках остаются) */
  overWindows = true;
  /** сугроб на панели задач ниже, чем на окнах: он лежит над низом развёрнутых окон (строка ввода, статус) */
  barDepth = 0.6;
  onEvent?: SnowOptions['onEvent'];

  constructor(hosts: () => Host[], o: SnowOptions) {
    this.hostsFn = hosts;
    this.W = o.width; this.H = o.height; this.res = o.res ?? 1;
    this.rate = o.rate ?? 45; this.accum = o.accum ?? 1; this.maxDepth = o.maxDepth ?? 30; this.wind = o.wind ?? 8;
    this.rnd = mulberry(o.seed ?? 7);
    this.onEvent = o.onEvent;
    this.overlay = o.overlay ?? false;
    const mk = () => {
      const c = document.createElement('canvas');
      c.width = Math.round(this.W * this.res); c.height = Math.round(this.H * this.res);
      Object.assign(c.style, { position: 'absolute', left: '0', top: '0', width: `${this.W}px`, height: `${this.H}px`, pointerEvents: 'none' });
      return c;
    };
    // оверлей: всё поверх настоящих окон — хватает одного холста (вдвое меньше памяти и работы композитора)
    this.back = mk(); this.front = this.overlay ? this.back : mk();
    this.bctx = this.back.getContext('2d')!;
    this.fctx = this.front.getContext('2d')!;
    // спрайты: 0..3 — снежинки по размеру, 4 — пыль
    for (const [r, s] of [[1, 1.2], [1.6, 1.6], [2.3, 2.2], [3.2, 3.5], [0.8, 0.8]] as const) this.sprites.push(sprite(r * this.res, s * this.res));
    // начальная метель по всему экрану
    for (let i = 0; i < (this.W * this.H) / 14000; i++) this.spawnFlake(this.rnd() * this.H);
    for (let i = 0; i < (this.W * this.H) / 7000; i++) this.spawnFar(this.rnd() * this.H);
  }

  // ── снежинки ─────────────────────────────────────────────────────────
  private spawnFlake(y = -8) {
    const r = 0.9 + Math.pow(this.rnd(), 2.2) * 2.4;
    this.parts.push({ x: this.rnd() * (this.W + 200) - 100, y, vx: 0, vy: 38 + r * 22 + this.rnd() * 18, r, a: 0.55 + this.rnd() * 0.45, kind: 0, mass: r * r * 0.9, ph: this.rnd() * 6.28, life: 0, d: this.rnd() });
  }
  private spawnFar(y = -4) {
    const r = 0.55 + this.rnd() * 0.7;
    this.parts.push({ x: this.rnd() * this.W, y, vx: 0, vy: 18 + this.rnd() * 20, r, a: 0.25 + this.rnd() * 0.35, kind: 2, mass: 0, ph: this.rnd() * 6.28, life: 0 });
  }
  /** кусочек снега, сорванный с сугроба */
  private puff(x: number, y: number, vx: number, vy: number, mass: number, clumpy = 0) {
    // часть — плотные комки: летят дальше, тянут шлейф пыли, разваливаются в полёте
    while (clumpy > 0 && mass > 18 && this.rnd() < clumpy) {
      const m = Math.min(mass, 18 + this.rnd() * 50);
      mass -= m;
      const sp = 0.95 + this.rnd() * 0.15;
      this.parts.push({ x: x + (this.rnd() - 0.5) * 4, y: y + (this.rnd() - 0.5) * 3, vx: vx * sp + (this.rnd() - 0.5) * 40, vy: vy * sp + (this.rnd() - 0.5) * 40,
        r: 1.6 + Math.sqrt(m) * 0.28, a: 0.75, kind: 3, mass: m, ph: this.rnd() * 6.28, life: 0, from: this.src });
    }
    while (mass > 0) {
      const r = 0.5 + Math.pow(this.rnd(), 1.8) * 1.6;
      const m = Math.min(mass, 16 + this.rnd() * 26);
      mass -= m;
      const sp = 1 + this.rnd() * 0.25;
      this.parts.push({ x: x + (this.rnd() - 0.5) * 3, y: y + (this.rnd() - 0.5) * 3, vx: vx * sp + (this.rnd() - 0.5) * 70, vy: vy * sp + (this.rnd() - 0.5) * 70,
        r, a: 0.15 + this.rnd() * 0.4, kind: 1, mass: m, ph: this.rnd() * 6.28, life: 0, from: this.src });
    }
  }

  // ── полки ────────────────────────────────────────────────────────────
  private ledge(h: Host): Ledge {
    let L = this.ledges.get(h.id);
    if (!L) {
      const n = Math.max(1, Math.round(h.rect.w / CW));
      L = { host: h, h: new Float32Array(n), n, x: h.rect.x, y: h.rect.y, vx: 0, vy: 0, ax: 0, ay: 0, spillL: 0, spillR: 0, seen: 0, glint: new Float32Array(n) };
      for (let i = 0; i < n; i++) L.glint[i] = this.rnd() < 0.035 ? this.rnd() * 6.28 : -1;
      this.ledges.set(h.id, L);
    }
    L.host = h;
    return L;
  }
  /** опускание основания у скруглённых углов окна */
  private baseDrop(L: Ledge, i: number) {
    const R = L.host.radius ?? 0;
    if (!R) return 0;
    const x = (i + 0.5) * CW, d = Math.min(x, L.n * CW - x);
    if (d >= R) return 0;
    const k = R - d;
    return R - Math.sqrt(Math.max(0, R * R - k * k));
  }
  /** столбец открыт небу — его не закрывает окно спереди */
  private open(hosts: Host[], L: Ledge, x: number, y: number) {
    for (const o of hosts) {
      if (o.z <= L.host.z) continue;
      const r = o.rect;
      if (x >= r.x && x <= r.x + r.w && y >= r.y - 2 && y <= r.y + r.h) return false;
    }
    return true;
  }

  /** сколько окон ближе к нам (выше по z, не панель задач) стоят ниже точки в этом столбце */
  private frontBelow(hosts: Host[], L: Ledge, x: number, y: number) {
    let c = 0;
    for (const o of hosts) {
      if (o.bar || o.z <= L.host.z) continue;
      const r = o.rect;
      if (x >= r.x && x <= r.x + r.w && r.y > y + 2) c++;
    }
    return c;
  }

  /** ширина окна изменилась — то, что за краем, осыпается */
  private resizeLedge(L: Ledge) {
    const n = Math.max(1, Math.round(L.host.rect.w / CW));
    if (n === L.n) return;
    const h = new Float32Array(n), g = new Float32Array(n);
    const keep = Math.min(n, L.n);
    h.set(L.h.subarray(0, keep)); g.set(L.glint.subarray(0, keep));
    for (let i = keep; i < n; i++) g[i] = this.rnd() < 0.035 ? this.rnd() * 6.28 : -1;
    const r = L.host.rect;
    let lost = 0;
    for (let i = n; i < L.n; i++) {
      const m = L.h[i] * CW;
      if (m > 0.2) {
        // что было на отрезанной части — падает с края вниз
        this.puff(r.x + n * CW + (i - n) * CW * 0.3, r.y - L.h[i] * 0.5, L.vx * 0.3 + 20 + this.rnd() * 30, 10 + this.rnd() * 40, m, 0.4);
        lost += m;
      }
    }
    if (lost > 2) this.onEvent?.({ t: this.t, kind: 'spill', mass: lost, x: r.x + n * CW, y: r.y });
    L.h = h; L.glint = g; L.n = n;
  }

  // ── курсор ───────────────────────────────────────────────────────────
  cursor(x: number, y: number, on = true) {
    const c = this.cur;
    const dt = Math.max(1e-3, this.t - c.t);
    if (c.on && on) {
      const k = Math.min(1, dt / 0.03);
      c.vx += ((x - c.x) / dt - c.vx) * k;
      c.vy += ((y - c.y) / dt - c.vy) * k;
    } else { c.vx = 0; c.vy = 0; }
    c.x = x; c.y = y; c.on = on; c.t = this.t;
  }

  /** засыпать заранее: прогнать накопление без отрисовки */
  prefill(seconds: number, boost = 6) {
    const r = this.rate, a = this.accum;
    this.rate = r * boost; this.accum = a * 1.6;
    const step = 1 / 20;
    for (let s = 0; s < seconds; s += step) this.step(step, false);
    this.rate = r; this.accum = a;
    // снег в воздухе после ускоренной метели — лишний
    this.parts = this.parts.filter((p) => p.kind !== 1);
    let n = this.parts.filter((p) => p.kind === 0).length;
    const want = (this.W * this.H) / 14000;
    for (; n > want; n--) { const i = this.parts.findIndex((p) => p.kind === 0); this.parts.splice(i, 1); }
  }

  /** предел сугроба для полки */
  private depthOf(L: Ledge) { return L.host.bar ? this.maxDepth * this.barDepth : this.maxDepth; }

  /** «Очистить»: порыв ветра сдувает все сугробы в сторону (снег не исчезает мгновенно, а улетает) */
  gust(dir = 1) {
    this.src = '*';
    for (const L of this.ledges.values()) {
      const r = L.host.rect;
      const K = 6;
      for (let i0 = 0; i0 < L.n; i0 += K) {
        let m = 0, top = 0;
        for (let i = i0; i < Math.min(L.n, i0 + K); i++) { m += L.h[i] * CW; top = Math.max(top, L.h[i]); L.h[i] = 0; }
        // видимых комков — не больше ~40 площади на кусок: огромный сугроб не должен давать тысячи частиц
        if (m > 0.5) this.puff(r.x + (i0 + K / 2) * CW, r.y - top * 0.6, dir * (260 + this.rnd() * 380), -70 - this.rnd() * 140, Math.min(m, 40), 0.25);
      }
      L.spillL = L.spillR = 0;
    }
    this.src = undefined;
  }

  /** выровнять сугробы: высота ~ depth с бугорками (для превью и ролика) */
  fillTo(depth: number) {
    for (const h of this.hostsFn()) {
      const L = this.ledge(h);
      if (h.noLand) { L.h.fill(0); continue; }
      const d0 = Math.min(depth, this.depthOf(L));
      for (let i = 0; i < L.n; i++) {
        const x = i * CW;
        L.h[i] = Math.max(0, d0 * (0.7 + 0.1 * Math.sin(x / 47 + h.z) + 0.05 * Math.sin(x / 17.3 + 1.7 * h.z)) + (this.rnd() - 0.5) * 0.6);
      }
      if (d0 > 0) for (let b = 0; b < (L.n * CW) / 70; b++) {
        const c = this.rnd() * L.n, w = (26 + this.rnd() * 30) / CW, a = d0 * (0.1 + this.rnd() * 0.2);
        for (let i = Math.max(0, Math.floor(c - w * 2)); i < Math.min(L.n, c + w * 2); i++) L.h[i] += a * Math.exp(-((i - c) * (i - c)) / (w * w));
      }
      // края — скатом
      for (let k = 0; k < 4; k++) this.settle(L, 1);
    }
  }

  // ── шаг симуляции ─────────────────────────────────────────────────────
  step(dt: number, draw = true) {
    this.t += dt;
    const hosts = this.hostsFn().slice().sort((a, b) => a.z - b.z);
    const live = new Set(hosts.map((h) => h.id));
    for (const id of [...this.ledges.keys()]) if (!live.has(id)) this.ledges.delete(id);

    // движение полок → срыв снега
    for (const h of hosts) {
      const L = this.ledge(h);
      this.resizeLedge(L);
      const r = h.rect;
      if (!L.seen) { L.x = r.x; L.y = r.y; L.seen = 1; }
      const vx = (r.x - L.x) / dt, vy = (r.y - L.y) / dt;
      const k = Math.min(1, dt / 0.035);
      const nvx = L.vx + (vx - L.vx) * k, nvy = L.vy + (vy - L.vy) * k;
      L.ax = (nvx - L.vx) / dt; L.ay = (nvy - L.vy) / dt;
      const pvx = L.vx, pvy = L.vy;
      L.vx = nvx; L.vy = nvy; L.x = r.x; L.y = r.y;
      this.src = L.host.id; this.shake(L, pvx, pvy, dt); this.src = undefined;
    }

    // новые снежинки
    if (this.falling) {
      this.spawnAcc += dt * this.rate * (this.W / 1000);
      while (this.spawnAcc >= 1) { this.spawnAcc--; this.spawnFlake(); }
      this.farAcc += dt * this.rate * 1.3 * (this.W / 1000);
      while (this.farAcc >= 1) { this.farAcc--; this.spawnFar(); }
    }

    // частицы
    const ledges = hosts.map((h) => this.ledges.get(h.id)!);
    const keep: P[] = [];
    const born: P[] = [];
    for (const p of this.parts) {
      p.life += dt;
      const py = p.y, px = p.x;
      if (p.kind === 3) {
        // комок: плотный, тормозит слабее
        p.vx += (-p.vx * 1.1 + this.wind * 0.3) * dt;
        p.vy += (G * 0.8 - p.vy * 0.5) * dt;
        if (p.vy > 520) p.vy = 520;
        // шлейф: пыль отрывается и отстаёт
        const sp = Math.hypot(p.vx, p.vy);
        const n = sp * dt * 0.03;
        for (let k = 0; k < n + (this.rnd() < n % 1 ? 1 : 0) && p.mass > 6; k++) {
          const m = 2 + this.rnd() * 3;
          p.mass -= m;
          born.push({ x: p.x + (this.rnd() - 0.5) * p.r * 1.6, y: p.y + (this.rnd() - 0.5) * p.r * 1.6, vx: p.vx * (0.25 + this.rnd() * 0.3) + (this.rnd() - 0.5) * 30,
            vy: p.vy * (0.2 + this.rnd() * 0.3) + (this.rnd() - 0.5) * 30, r: 0.45 + this.rnd() * 0.7, a: 0.3 + this.rnd() * 0.45, kind: 1, mass: m, ph: 0, life: 0, from: p.from });
        }
        p.r = 1.6 + Math.sqrt(Math.max(1, p.mass)) * 0.28;
        // распад в полёте
        if (p.life > 0.3 && this.rnd() < dt * 2.2) {
          const parts = 2 + Math.floor(this.rnd() * 2);
          for (let k = 0; k < parts; k++) {
            born.push({ x: p.x, y: p.y, vx: p.vx + (this.rnd() - 0.5) * 120, vy: p.vy * 0.7 + (this.rnd() - 0.6) * 120, r: 0.8 + this.rnd() * 1.3,
              a: 0.6 + this.rnd() * 0.35, kind: 1, mass: p.mass / parts, ph: 0, life: 0, from: p.from });
          }
          continue;
        }
      } else if (p.kind === 1) {
        // комок: баллистика с сопротивлением, потом тормозит до снежинки
        const drag = 2.4;
        p.vx += (-p.vx * drag + this.wind * 0.3) * dt;
        p.vy += (G * 0.45 - p.vy * drag * 0.6) * dt;
        if (p.vy > 220 + p.r * 30) p.vy = 220 + p.r * 30;
      } else {
        p.ph += dt * (1.2 + p.r * 0.2);
        const sway = Math.sin(p.ph) * (10 + p.r * 4);
        p.vx += (this.wind + sway - p.vx) * Math.min(1, dt * 2);
      }
      p.x += p.vx * dt; p.y += p.vy * dt;
      if (p.y > this.H + 10 || p.x < -150 || p.x > this.W + 150) continue;
      if (p.kind === 2) { keep.push(p); continue; }
      // посадка на полку (сверху вниз по z: верхнее окно ловит первым)
      let landed = false;
      for (let li = ledges.length - 1; li >= 0 && !landed; li--) {
        const L = ledges[li];
        const r = L.host.rect;
        if (p.x < r.x || p.x >= r.x + L.n * CW) continue;
        if (p.from === L.host.id || p.from === '*' || L.host.noLand) continue;
        const i = Math.min(L.n - 1, Math.max(0, Math.floor((p.x - r.x) / CW)));
        const base = r.y + this.baseDrop(L, i);
        const top = base - L.h[i];
        if (py <= top + 0.5 && p.y >= top - 0.5 + (p.kind === 1 ? 0 : 0)) {
          if (!this.open(hosts, L, p.x, base)) continue;
          if (p.vy < 0) continue;
          // оверлей: ниже в этом столбце есть окна ближе к нам — снежинка «перед» дальним окном летит дальше
          if (this.overlay && p.kind === 0 && !L.host.bar) {
            const c = this.frontBelow(hosts, L, p.x, base);
            if (c > 0 && (p.d ?? 0) >= 1 / (c + 1)) continue;
          }
          this.deposit(L, i, p.mass * this.accum * (p.kind === 1 ? 0.9 : 1));
          landed = true;
        } else if (p.kind !== 0 && py > top && p.y > top && p.y < base + 1 && Math.abs(px - p.x) > 0) {
          // комок влетел в сугроб сбоку
          if (this.open(hosts, L, p.x, base) && p.y < base) { this.deposit(L, i, p.mass * 0.9); landed = true; }
        }
      }
      if (!landed) keep.push(p);
    }
    for (const b of born) keep.push(b);
    this.parts = keep;

    // курсор чистит
    // курсор чистит: быстрый курсор прыгает за кадр на 20+ px (шире своего «тела») — без подшагов
    // между прыжками остаются зубцы снега. Режем подшагами по ≤3 px вдоль пути.
    if (this.cur.on) {
      const c = this.cur, x1 = c.x, y1 = c.y;
      const p0 = this.lastBrush ?? { x: x1, y: y1 };
      const N = Math.max(1, Math.min(40, Math.ceil(Math.hypot(x1 - p0.x, y1 - p0.y) / 3)));
      for (let s = 1; s <= N; s++) {
        c.x = p0.x + ((x1 - p0.x) * s) / N; c.y = p0.y + ((y1 - p0.y) * s) / N;
        for (const L of ledges) { this.src = L.host.id; this.brush(L, hosts, dt / N); this.src = undefined; }
      }
      c.x = x1; c.y = y1;
      this.lastBrush = { x: x1, y: y1 };
    } else this.lastBrush = null;

    for (const L of ledges) this.settle(L, dt);
    if (draw) this.draw(hosts);
  }

  private deposit(L: Ledge, i: number, m: number) {
    // размазать по 3 столбцам; у предела — меньше прилипает
    // выше 1,25 предела — не прилипает совсем (иначе за рабочий день сугроб растёт без конца)
    const md = this.depthOf(L);
    const room = (k: number) => (L.h[k] >= md * 1.25 ? 0 : Math.max(0.08, 1 - L.h[k] / md));
    const w = [0.25, 0.5, 0.25];
    for (let d = -1; d <= 1; d++) {
      const k = i + d;
      if (k < 0 || k >= L.n) continue;
      L.h[k] += (m * w[d + 1] * room(k)) / CW;
    }
  }

  /** осыпание: склон не круче угла естественного откоса; что за краем — падает */
  private settle(L: Ledge, dt: number) {
    const n = L.n, h = L.h;
    const max = CW * 0.85;
    const it = 4;
    for (let s = 0; s < it; s++) {
      for (let i = 0; i < n - 1; i++) {
        const d = h[i] - h[i + 1];
        if (d > max) { const m = (d - max) * 0.5; h[i] -= m; h[i + 1] += m; }
        else if (-d > max) { const m = (-d - max) * 0.5; h[i + 1] -= m; h[i] += m; }
      }
    }
    // края: снаружи «пустота», нависание до ~3 px держится
    const edge = 3.2 + Math.min(4, this.maxDepth * 0.05);
    const r = L.host.rect;
    for (const side of [0, 1]) {
      const i = side ? n - 1 : 0;
      if (h[i] > edge) {
        const m = (h[i] - edge) * Math.min(1, dt * 6) * CW;
        h[i] -= m / CW;
        if (side) L.spillR += m; else L.spillL += m;
      }
    }
    if (L.spillL > 24) {
      this.puff(r.x - 1, r.y - 2, -15 + L.vx * 0.5, 10, L.spillL, 0.6);
      this.onEvent?.({ t: this.t, kind: 'spill', mass: L.spillL, x: r.x, y: r.y });
      L.spillL = 0;
    }
    if (L.spillR > 24) {
      this.puff(r.x + n * CW + 1, r.y - 2, 15 + L.vx * 0.5, 10, L.spillR, 0.6);
      this.onEvent?.({ t: this.t, kind: 'spill', mass: L.spillR, x: r.x + n * CW, y: r.y });
      L.spillR = 0;
    }
  }

  /** резкое движение окна: снег держится до ~6000 px/с² сбоку и до g вниз */
  private shake(L: Ledge, pvx: number, pvy: number, dt: number) {
    const ax = Math.abs(L.ax), ay = L.ay;
    const s = Math.max((ax - 5500) / 26000, (ay - 2600) / 15000, (-ay - 30000) / 30000);
    const speed = Math.hypot(L.vx, L.vy);
    const wind = Math.max(0, (speed - 1100) / 2500);       // встречный ветер сдувает верхушку
    if (s <= 0 && wind <= 0) return;
    const f = Math.min(0.95, Math.max(0, s) * Math.min(1, dt * 30) + wind * dt * 3);
    if (f <= 0.002) return;
    const r = L.host.rect;
    let total = 0, sx = 0;
    // снимаем снег кусками по 6 столбцов: каждый кусок — комки + пыль
    const K = 6;
    for (let i0 = 0; i0 < L.n; i0 += K) {
      let m = 0, ym = 0;
      for (let i = i0; i < Math.min(L.n, i0 + K); i++) {
        if (L.h[i] < 0.3) continue;
        const take = L.h[i] * f;
        if (take < 0.05) continue;
        L.h[i] -= take;
        m += take * CW;
        ym += (r.y + this.baseDrop(L, i) - L.h[i] - take * 0.5) * take * CW;
      }
      if (m <= 0) continue;
      total += m;
      const x = r.x + (i0 + K / 2) * CW;
      // снег продолжает лететь с прежней скоростью окна (инерция) + чуть вверх
      this.puff(x, ym / m, pvx * (0.85 + this.rnd() * 0.3), pvy * 0.9 - 15 - this.rnd() * 70, m, 0.3);
      sx += x * m / CW;
    }
    if (total > 3) this.onEvent?.({ t: this.t, kind: 'shed', mass: total, x: sx / (total / CW), y: r.y });
  }

  /** курсор: срезает снег, часть гонит перед собой, часть подбрасывает */
  private brush(L: Ledge, hosts: Host[], dt: number) {
    const c = this.cur;
    const sp = Math.hypot(c.vx, c.vy);
    if (sp < 40) return;
    const r = L.host.rect;
    const R = 11;                       // «тело» курсора: стрелка 32 px, кончик в (x,y)
    const cx = c.x + 5, cy = c.y + 9;
    const i0 = Math.max(0, Math.floor((cx - R - r.x) / CW)), i1 = Math.min(L.n - 1, Math.ceil((cx + R - r.x) / CW));
    if (i1 < 0 || i0 >= L.n) return;
    const dir = Math.sign(c.vx) || 1;
    let moved = 0, mx = 0, tumble = 0;
    for (let i = i0; i <= i1; i++) {
      const base = r.y + this.baseDrop(L, i);
      const top = base - L.h[i];
      const x = r.x + (i + 0.5) * CW;
      const dy = Math.sqrt(Math.max(0, R * R - (x - cx) * (x - cx)));
      const lo = cy + dy;               // низ курсора в этом столбце
      if (lo < top || cy - dy > base + 4) continue;
      if (!this.open(hosts, L, x, base)) continue;
      // всё, что выше низа курсора, сдвигается
      const cut = Math.min(L.h[i], Math.max(0, lo - top) * Math.min(1, (sp * dt) / 6 + 0.25));
      if (cut <= 0.01) continue;
      L.h[i] -= cut;
      const m = cut * CW;
      // плуг: при горизонтальном ходе 55 % снега едет вперёд
      const bar = !!L.host.bar;
      const plow = Math.min(bar ? 0.9 : 0.6, Math.abs(c.vx) / (sp + 1)) * (bar ? 1 : 0.92);
      const j = i + dir * Math.ceil(R / CW + 1);
      if (j >= 0 && j < L.n) {
        // вал не выше потолка: лишнее переваливается вперёд и садится дальше
        const cap = this.depthOf(L) * 1.15;
        for (let q = 0; q < 8; q++) {
          const jj = j + dir * q, add = (m * plow) / CW / 8;
          if (jj < 0) { L.spillL += add * CW; continue; }
          if (jj >= L.n) { L.spillR += add * CW; continue; }
          const put = Math.min(add, Math.max(0, cap - L.h[jj]));
          L.h[jj] += put;
          tumble += (add - put) * CW;
        }
      }
      else if (j < 0) L.spillL += m * plow;
      else L.spillR += m * plow;
      const fly = m * (1 - plow);
      // на панели задач снег не взлетает, а сползает и ссыпается; на окне — подбрасывается
      if (fly > 0.02) this.puff(x, top + 1, c.vx * (bar ? 0.35 : 0.5 + this.rnd() * 0.5), bar ? -10 - this.rnd() * 30 : Math.min(c.vy * 0.4, 0) - 90 - this.rnd() * 160, fly);
      moved += m; mx += x * m;
    }
    if (tumble > 0) { const keep = this.src; this.src = undefined; this.puff(c.x + dir * (R + 18), r.y - this.maxDepth * 1.1, c.vx * 0.9, -40, tumble, 0.5); this.src = keep; }
    if (moved > 0) for (let s2 = 0; s2 < 9; s2++) for (let i = Math.max(1, i0 - 22); i < Math.min(L.n - 1, i1 + 23); i++) L.h[i] = L.h[i] * 0.5 + (L.h[i - 1] + L.h[i + 1]) * 0.25;
    if (moved > 1.5) this.onEvent?.({ t: this.t, kind: 'brush', mass: moved, x: mx / moved, y: r.y });
  }

  // ── отрисовка ────────────────────────────────────────────────────────
  private draw(hosts: Host[]) {
    const b = this.bctx, f = this.fctx, s = this.res;
    b.setTransform(1, 0, 0, 1, 0, 0); b.clearRect(0, 0, this.back.width, this.back.height);
    f.setTransform(1, 0, 0, 1, 0, 0); f.clearRect(0, 0, this.front.width, this.front.height);
    b.setTransform(s, 0, 0, s, 0, 0); f.setTransform(s, 0, 0, s, 0, 0);

    // точка внутри окна (оверлей: окна непрозрачны, дальний снег за ними не виден)
    const inside = (p: P) => { for (const h of hosts) { const r = h.rect; if (p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h) return true; } return false; };
    for (const p of this.parts) if (p.kind === 2 && !(this.overlay && inside(p))) this.dot(b, p);
    // окна по глубине: стереть то, что закрыло окно спереди, нарисовать его сугроб
    for (const h of hosts) {
      const L = this.ledges.get(h.id);
      if (!L) continue;
      const r = h.rect, rad = h.radius ?? 0;
      f.save();
      f.globalCompositeOperation = 'destination-out';
      f.beginPath();
      f.roundRect(r.x, r.y, r.w, r.h, rad);
      f.fill();
      f.restore();
      this.drawLedge(f, L);
    }
    for (const p of this.parts) if (p.kind !== 2 && !(this.overlay && !this.overWindows && p.kind === 0 && inside(p))) this.dot(f, p);
  }

  private dot(g: CanvasRenderingContext2D, p: P) {
    if (p.kind === 3) {
      const spr = this.sprites[3], w = (spr.width / this.res) * Math.min(1.6, p.r / 3.2);
      const sp = Math.hypot(p.vx, p.vy), k = sp > 200 ? Math.min(9, sp / 120) / sp : 0;
      for (let j = 3; j >= 0; j--) {
        g.globalAlpha = (j ? 0.12 + 0.08 * (3 - j) : 0.7) * p.a;
        g.drawImage(spr, p.x - p.vx * k * j - w / 2, p.y - p.vy * k * j - w / 2, w, w);
      }
      g.globalAlpha = 0.5 * p.a;
      const o = p.r * 0.45;
      g.drawImage(spr, p.x + Math.cos(p.ph) * o - w * 0.35, p.y + Math.sin(p.ph) * o - w * 0.35, w * 0.7, w * 0.7);
      g.drawImage(spr, p.x - Math.cos(p.ph * 1.7) * o - w * 0.3, p.y + Math.sin(p.ph * 2.3) * o * 0.6 - w * 0.3, w * 0.6, w * 0.6);
      g.globalAlpha = 1;
      return;
    }
    const spr = p.kind === 1 ? this.sprites[p.r < 1.1 ? 1 : 2] : this.sprites[p.r < 1.3 ? 0 : p.r < 1.9 ? 1 : p.r < 2.6 ? 2 : 3];
    const w = spr.width / this.res;
    g.globalAlpha = p.a;
    g.drawImage(spr, p.x - w / 2, p.y - w / 2, w, w);
    if (p.kind === 1) {
      const sp = Math.hypot(p.vx, p.vy);
      if (sp > 110) {
        const len = Math.min(14, sp / 45);
        const ux = p.vx / sp, uy = p.vy / sp;
        const gr = g.createLinearGradient(p.x, p.y, p.x - ux * len, p.y - uy * len);
        gr.addColorStop(0, `rgba(245,249,255,${p.a * 0.8})`);
        gr.addColorStop(1, 'rgba(245,249,255,0)');
        g.strokeStyle = gr;
        g.lineWidth = Math.max(0.8, p.r * 1.3);
        g.lineCap = 'round';
        g.beginPath(); g.moveTo(p.x, p.y); g.lineTo(p.x - ux * len, p.y - uy * len); g.stroke();
      }
    }
    g.globalAlpha = 1;
  }

  private drawLedge(g: CanvasRenderingContext2D, L: Ledge) {
    const r = L.host.rect, n = L.n;
    let any = false;
    for (let i = 0; i < n; i++) if (L.h[i] > 0.35) { any = true; break; }
    if (!any) return;
    // поверхность: сгладить (снег мягкий) — бегущее среднее по 5 столбцам
    if (!L.top || L.top.length !== n) { L.top = new Float32Array(n); L.base = new Float32Array(n); }
    const top = L.top, base = L.base!;
    for (let i = 0; i < n; i++) {
      let s = 0, k = 0;
      for (let d = -6; d <= 6; d++) { const j = i + d; if (j >= 0 && j < n) { const w = Math.exp(-(d * d) / 14); s += L.h[j] * w; k += w; } }
      const hh = s / k;
      base[i] = r.y + this.baseDrop(L, i) + 0.6;
      top[i] = base[i] - (hh < 0.35 ? 0 : hh);
    }
    const x0 = r.x;
    const path = new Path2D();
    path.moveTo(x0, base[0]);
    path.lineTo(x0, top[0]);
    for (let i = 1; i < n; i++) {
      const xa = x0 + (i - 0.5) * CW, xb = x0 + (i + 0.5) * CW;
      path.quadraticCurveTo(xa, top[i - 1], (xa + xb) / 2, (top[i - 1] + top[i]) / 2);
    }
    path.lineTo(x0 + n * CW, top[n - 1]);
    path.lineTo(x0 + n * CW, base[n - 1]);
    for (let i = n - 1; i >= 0; i--) path.lineTo(x0 + (i + 0.5) * CW, base[i]);
    path.closePath();

    let maxH = 0;
    for (let i = 0; i < n; i++) maxH = Math.max(maxH, base[i] - top[i]);
    // мягкая тень на окне под сугробом
    g.save();
    g.shadowColor = 'rgba(8,14,40,.45)';
    g.shadowBlur = 7 * this.res;
    g.shadowOffsetY = 2.5 * this.res;
    g.fillStyle = '#eef4fc';
    g.fill(path);
    g.restore();
    // тело: сверху белый, к низу голубоватая тень (как в рефе)
    const gr = g.createLinearGradient(0, r.y - maxH, 0, r.y + 1);
    gr.addColorStop(0, '#ffffff');
    gr.addColorStop(0.45, '#f3f7fd');
    gr.addColorStop(0.8, '#d3deef');
    gr.addColorStop(1, '#a9bbd9');
    g.fillStyle = gr;
    g.fill(path);
    // кромка-блик по верху и нижняя голубая линия контакта
    g.save();
    g.clip(path);
    g.strokeStyle = 'rgba(160,182,215,.55)';
    g.lineWidth = 1.6;
    g.beginPath();
    g.moveTo(x0, r.y + 0.2);
    g.lineTo(x0 + n * CW, r.y + 0.2);
    g.stroke();
    g.restore();
    g.strokeStyle = 'rgba(255,255,255,.95)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(x0, top[0] + 0.5);
    for (let i = 1; i < n; i++) g.lineTo(x0 + (i + 0.5) * CW, top[i] + 0.5);
    g.stroke();
    // искры: редкие холодные блёстки на поверхности
    for (let i = 0; i < n; i++) {
      const ph = L.glint[i];
      if (ph < 0 || base[i] - top[i] < 3) continue;
      const a = Math.pow(Math.max(0, Math.sin(this.t * 2.2 + ph * 3)), 12);
      if (a < 0.05) continue;
      const x = x0 + (i + 0.5) * CW, y = top[i] + 2;
      g.globalAlpha = a;
      g.fillStyle = '#ffffff';
      g.fillRect(x - 0.6, y - 2.4, 1.2, 4.8);
      g.fillRect(x - 2.4, y - 0.6, 4.8, 1.2);
      g.globalAlpha = 1;
    }
  }

  /** сколько снега лежит (для HUD/отладки) */
  stats() {
    let m = 0, low = 0;
    for (const L of this.ledges.values()) for (let i = 0; i < L.n; i++) m += L.h[i] * CW;
    // снежинки в нижней половине экрана: долетают ли они вниз (развёрнутое окно не должно ловить весь снег у верха)
    for (const p of this.parts) if (p.kind === 0 && p.y > this.H / 2) low++;
    return { parts: this.parts.length, mass: Math.round(m), low };
  }
  /** для автотеста: окна и высота снега на каждом */
  ledgeStats() {
    return [...this.ledges.values()].map((L) => {
      let mx = 0; for (let i = 0; i < L.n; i++) mx = Math.max(mx, L.h[i]);
      const r = L.host.rect;
      return [L.host.id, Math.round(r.x), Math.round(r.y), Math.round(r.w), Math.round(r.h), L.host.z, Math.round(mx * 10) / 10, L.host.noLand ? 1 : 0];
    });
  }
}
