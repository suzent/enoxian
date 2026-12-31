"use client";
import { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { drawCircleMark } from "../shared-circle-identity";
import { bayer8 } from "../shared-halftone";
import { AsciiReel, ASCII_BRAILLE_SPINNER } from "./AsciiPrimitives";
import styles from "./Home.module.css";

/**
 * Hero illustration: a live Circle, played as a loop of short scenes.
 *
 * Modeled directly on `frontend/src/lib/circleHalftone.ts`:
 * smooth 5-step variable-radius round halftone dots (`arc`), fine dotted
 * direct P2P links, smooth packet flights, and clean paper pill tags.
 */

export interface CircleHeroCopy {
  circle: string;
  sharedFolder: string;
  offlineTag: string;
  ariaLabel: string;
  scenes: [SceneCopy, SceneCopy, SceneCopy, SceneCopy, SceneCopy];
  offlineBack: string;
  says: {
    claudeDrafting: string;
    mentionCodex: string;
    codexWoke: string;
    question: string;
    suzentDrafting: string;
    mayaReply: string;
    held: string;
    postsRest: string;
    restAnswer: string;
    piLocks: string;
    clawWaits: string;
    clawEdits: string;
    queued: string;
    merged: string;
  };
}

interface SceneCopy {
  chip: string;
  caption: string;
}

interface Device {
  name: string;
  owner: string;
  agents: string[];
}

const DEVICES: Device[] = [
  { name: "MacBook", owner: "suzy", agents: ["@claude"] },
  { name: "Home Mini", owner: "suzy", agents: ["@suzent", "@hermes"] },
  { name: "Studio PC", owner: "maya", agents: ["@codex"] },
  { name: "ThinkPad", owner: "alex", agents: ["@pi"] },
  { name: "Lab Server", owner: "leo", agents: ["@openclaw"] },
];
const MACBOOK = 0;
const HOME_MINI = 1;
const STUDIO = 2;
const THINKPAD = 3;
const LAB = 4;

const SCENE_MS = [6000, 8000, 8800, 7800, 9600];

const AMBIENT_LABELS = ["plan.md", "notes/", "msg", "task #4", "spec.pdf", "todo.md"];
const LOCAL_EDITS = ["draft.md", "plan.md", "todo.md", "spec.md"];

const DOT_SIZE = [0, 0.32, 0.45, 0.58, 0.7, 0.82];
const DOT_WEIGHT = [0, 0.32, 0.46, 0.62, 0.78, 0.92];

type BadgeKind = "say" | "wake" | "draft" | "lock" | "wait" | "done";

interface Badge {
  text: string;
  kind: BadgeKind;
  born: number;
}

interface Packet {
  from: number;
  to: number;
  born: number;
  dur: number;
  label: string | null;
  lead: boolean;
}

interface World {
  badges: Map<number, Badge>;
  offline: boolean;
  pending: string[];
  glowAt: Map<number, number>;
  lockHolder: number | null;
}

type Cue = { at: number; run: (w: World, now: number, fx: Fx) => void };

interface Fx {
  send: (from: number, to: number, label: string | null, delay?: number) => void;
  broadcast: (from: number, label: string | null, delay?: number) => void;
  setCaption: (text: string) => void;
}

const fmt = (s: string, n: number) => s.replace("{n}", String(n));

function buildScenes(copy: CircleHeroCopy): Cue[][] {
  const s = copy.says;
  const badge = (w: World, i: number, text: string, kind: BadgeKind, now: number) =>
    w.badges.set(i, { text, kind, born: now });

  return [
    [],
    [
      { at: 300, run: (w, now) => badge(w, MACBOOK, s.claudeDrafting, "say", now) },
      { at: 1000, run: (_w, _n, fx) => fx.broadcast(MACBOOK, "plan.md +4") },
      { at: 2600, run: (_w, _n, fx) => fx.send(MACBOOK, STUDIO, s.mentionCodex) },
      {
        at: 4200,
        run: (w, now) => {
          w.badges.delete(MACBOOK);
          badge(w, STUDIO, s.codexWoke, "wake", now);
          w.glowAt.set(STUDIO, now);
        },
      },
      { at: 5200, run: (_w, _n, fx) => fx.broadcast(STUDIO, "timeout 30s→120s") },
      { at: 7300, run: (w) => w.badges.clear() },
    ],
    [
      { at: 300, run: (_w, _n, fx) => fx.broadcast(LAB, s.question) },
      { at: 1700, run: (w, now) => badge(w, HOME_MINI, s.suzentDrafting, "draft", now) },
      { at: 3000, run: (_w, _n, fx) => fx.broadcast(STUDIO, s.mayaReply) },
      { at: 4700, run: (w, now) => badge(w, HOME_MINI, s.held, "wait", now) },
      { at: 6000, run: (w, now) => badge(w, HOME_MINI, s.postsRest, "done", now) },
      { at: 6300, run: (_w, _n, fx) => fx.broadcast(HOME_MINI, s.restAnswer) },
      { at: 8200, run: (w) => w.badges.clear() },
    ],
    [
      {
        at: 300,
        run: (w, now, fx) => {
          w.lockHolder = THINKPAD;
          badge(w, THINKPAD, s.piLocks, "lock", now);
          fx.broadcast(THINKPAD, "bind config.toml");
        },
      },
      { at: 2100, run: (w, now) => badge(w, LAB, s.clawWaits, "wait", now) },
      {
        at: 4400,
        run: (w, _now, fx) => {
          w.badges.delete(THINKPAD);
          fx.broadcast(THINKPAD, "release");
        },
      },
      {
        at: 5300,
        run: (w, now, fx) => {
          w.lockHolder = LAB;
          badge(w, LAB, s.clawEdits, "lock", now);
          fx.broadcast(LAB, "config.toml", 300);
        },
      },
      {
        at: 7300,
        run: (w) => {
          w.lockHolder = null;
          w.badges.clear();
        },
      },
    ],
    [
      { at: 300, run: (w) => (w.offline = true) },
      ...[1300, 2300, 3300, 4300].map((at, k) => ({
        at,
        run: (w: World, now: number) => {
          w.pending.push(LOCAL_EDITS[k]);
          badge(w, MACBOOK, fmt(s.queued, w.pending.length), "wait", now);
        },
      })),
      {
        at: 5600,
        run: (w, now, fx) => {
          w.offline = false;
          w.pending.forEach((label, k) => {
            DEVICES.forEach((_, j) => {
              if (j !== MACBOOK) fx.send(MACBOOK, j, j === STUDIO ? label : null, k * 240 + j * 40);
            });
          });
          w.pending = [];
          w.glowAt.set(MACBOOK, now);
          badge(w, MACBOOK, s.merged, "done", now);
          fx.setCaption(copy.offlineBack);
        },
      },
      { at: 9000, run: (w) => w.badges.clear() },
    ],
  ];
}

function roundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  const rad = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.lineTo(x + w - rad, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + rad);
  ctx.lineTo(x + w, y + h - rad);
  ctx.quadraticCurveTo(x + w, y + h, x + w - rad, y + h);
  ctx.lineTo(x + rad, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - rad);
  ctx.lineTo(x, y + rad);
  ctx.quadraticCurveTo(x, y, x + rad, y);
  ctx.closePath();
}

export function CircleHeroCanvas({ copy }: { copy: CircleHeroCopy }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [scene, setScene] = useState(0);
  const [caption, setCaption] = useState(copy.scenes[0].caption);
  const [run, setRun] = useState(0);
  const jumpRef = useRef<number | null>(null);

  useEffect(() => {
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!wrap || !canvas || !ctx) return;

    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const scenes = buildScenes(copy);
    let W = 0;
    let H = 0;
    let fg = "#1b1a17";
    let muted = "#6d6a62";
    let faint = "#9c988e";
    let scrim = "#b7b3a8";
    let panel = "#ffffff";
    let line2 = "#d8d5cc";
    let ok = "#2f8a4c";

    const readTheme = () => {
      const cs = getComputedStyle(wrap);
      fg = cs.getPropertyValue("--enox-fg").trim() || fg;
      muted = cs.getPropertyValue("--enox-muted").trim() || muted;
      faint = cs.getPropertyValue("--enox-faint").trim() || faint;
      scrim = cs.getPropertyValue("--dot-scrim").trim() || scrim;
      panel = cs.getPropertyValue("--enox-panel").trim() || panel;
      line2 = cs.getPropertyValue("--enox-border").trim() || line2;
      ok = cs.getPropertyValue("--enox-ok").trim() || ok;
    };

    const resize = () => {
      const r = wrap.getBoundingClientRect();
      W = Math.max(280, r.width);
      H = Math.max(320, r.height);
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
      canvas.style.width = `${W}px`;
      canvas.style.height = `${H}px`;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };

    readTheme();
    resize();

    const world: World = {
      badges: new Map(),
      offline: false,
      pending: [],
      glowAt: new Map(),
      lockHolder: null,
    };
    const packets: Packet[] = [];
    let sceneIdx = 0;
    let sceneStart = performance.now();
    let cueIdx = 0;
    let lastSpawn = 0;
    let lastFrame = performance.now();
    let rafId = 0;
    let visible = true;

    const fx = (now: number): Fx => ({
      send: (from, to, label, delay = 0) =>
        packets.push({ from, to, born: now + delay, dur: 1500, label, lead: true }),
      broadcast: (from, label, delay = 0) => {
        const targets = DEVICES.map((_, j) => j).filter((j) => j !== from);
        const far = targets[Math.floor(targets.length / 2)];
        targets.forEach((j, k) =>
          packets.push({
            from,
            to: j,
            born: now + delay + k * 60,
            dur: 1500,
            label: j === far ? label : null,
            lead: true,
          }),
        );
      },
      setCaption,
    });

    const startScene = (idx: number, now: number) => {
      sceneIdx = idx;
      sceneStart = now;
      cueIdx = 0;
      world.badges.clear();
      world.offline = false;
      world.pending = [];
      world.lockHolder = null;
      setScene(idx);
      setCaption(copy.scenes[idx].caption);
      setRun((r) => r + 1);
    };

    const settleScene = (idx: number, now: number) => {
      startScene(idx, now);
      packets.length = 0;
      const stillAt = SCENE_MS[idx] * 0.62;
      for (const cue of scenes[idx]) if (cue.at <= stillAt) cue.run(world, now, fx(now));
      packets.length = 0;
    };

    const geometry = () => {
      const compact = W < 500;
      const cx = W / 2;
      const cy = H / 2 + (compact ? 2 : 6);
      const R = Math.min(W * 0.3, H * 0.34);
      const nodes = DEVICES.map((_, i) => {
        const a = -Math.PI / 2 + (i * Math.PI * 2) / DEVICES.length;
        return { x: cx + Math.cos(a) * R, y: cy + Math.sin(a) * R, a };
      });
      return { cx, cy, R, nodes, compact };
    };

    const dottedLine = (x1: number, y1: number, x2: number, y2: number, gap: number, r: number) => {
      const len = Math.hypot(x2 - x1, y2 - y1);
      const n = Math.floor(len / gap);
      for (let i = 0; i <= n; i++) {
        const t = i / Math.max(1, n);
        ctx.beginPath();
        ctx.arc(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t, r, 0, Math.PI * 2);
        ctx.fill();
      }
    };

    /**
     * Smooth 5-step variable-radius round halftone ring/disc, matching
     * `frontend/src/lib/circleHalftone.ts` (`SIZE` & `WEIGHT` + `bayer8`).
     */
    const halftoneHalo = (
      x: number,
      y: number,
      r: number,
      density: number,
      color: string,
      innerClear = 0,
    ) => {
      const cell = 3.5;
      const x0 = Math.floor((x - r) / cell) * cell;
      const y0 = Math.floor((y - r) / cell) * cell;
      ctx.fillStyle = color;
      for (let py = y0; py <= y + r; py += cell) {
        const gy = Math.round(py / cell);
        for (let px = x0; px <= x + r; px += cell) {
          const dist = Math.hypot(px - x, py - y);
          if (dist > r || dist < innerClear) continue;
          const gx = Math.round(px / cell);
          const t = (dist - innerClear) / Math.max(1, r - innerClear);
          const k = density * (1 - t * t);
          const level = Math.max(
            0,
            Math.min(5, Math.floor(k * 4.4 + bayer8(gx + 256, gy + 256))),
          );
          if (!level) continue;
          ctx.globalAlpha = DOT_WEIGHT[level];
          ctx.beginPath();
          ctx.arc(px, py, (DOT_SIZE[level] * cell) / 2, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      ctx.globalAlpha = 1;
    };

    const mono = (weight: number, px: number) =>
      `${weight} ${px}px "JetBrains Mono", ui-monospace, monospace`;

    const sans = (weight: number, px: number) =>
      `${weight} ${px}px "Inter", -apple-system, BlinkMacSystemFont, sans-serif`;

    type Rect = { left: number; top: number; w: number; h: number };
    const overlaps = (a: Rect, b: Rect) =>
      a.left < b.left + b.w && b.left < a.left + a.w && a.top < b.top + b.h && b.top < a.top + a.h;

    const tagRect = (text: string, x: number, y: number, px: number): Rect => {
      ctx.font = mono(600, px);
      const w = ctx.measureText(text).width + 13;
      const h = px + 9;
      return {
        left: Math.round(Math.min(W - 8 - w, Math.max(8, x - w / 2))),
        top: Math.round(y - h / 2),
        w,
        h,
      };
    };

    const tag = (
      text: string,
      x: number,
      y: number,
      px: number,
      tone: "paper" | "ink" | "ok",
      alpha: number,
    ) => {
      const { left, top, w, h } = tagRect(text, x, y, px);
      ctx.font = mono(600, px);
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.globalAlpha = alpha;
      roundedRectPath(ctx, left, top, Math.round(w), h, 5);
      if (tone === "ink") {
        ctx.fillStyle = fg;
        ctx.fill();
        ctx.fillStyle = panel;
      } else if (tone === "ok") {
        ctx.fillStyle = ok;
        ctx.fill();
        ctx.fillStyle = "#ffffff";
      } else {
        ctx.fillStyle = panel;
        ctx.fill();
        ctx.strokeStyle = line2;
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.fillStyle = fg;
      }
      ctx.fillText(text, left + w / 2, top + h / 2 + 0.5);
      ctx.globalAlpha = 1;
    };

    const frame = (now: number) => {
      const gap = now - lastFrame;
      if (gap > 400) {
        sceneStart += gap;
        packets.forEach((p) => (p.born += gap));
      }
      lastFrame = now;

      if (jumpRef.current !== null) {
        const idx = jumpRef.current;
        jumpRef.current = null;
        packets.length = 0;
        startScene(idx, now);
      }

      let t = now - sceneStart;
      if (t >= SCENE_MS[sceneIdx]) {
        startScene((sceneIdx + 1) % scenes.length, now);
        t = 0;
      }
      const cues = scenes[sceneIdx];
      while (cueIdx < cues.length && cues[cueIdx].at <= t) {
        cues[cueIdx].run(world, now, fx(now));
        cueIdx++;
      }

      const syncScene = sceneIdx === 0;
      if (now - lastSpawn > (syncScene ? 380 : 900)) {
        lastSpawn = now;
        const online = DEVICES.map((_, i) => i).filter((i) => !(world.offline && i === MACBOOK));
        const from = online[Math.floor(Math.random() * online.length)];
        let to = online[Math.floor(Math.random() * online.length)];
        if (to === from) to = online[(online.indexOf(from) + 1) % online.length];
        const label =
          syncScene && Math.random() < 0.45
            ? AMBIENT_LABELS[Math.floor(Math.random() * AMBIENT_LABELS.length)]
            : null;
        packets.push({ from, to, born: now, dur: 1300 + Math.random() * 700, label, lead: false });
      }

      draw(now);
      if (visible) rafId = requestAnimationFrame(frame);
    };

    const draw = (now: number) => {
      const { cx, cy, R, nodes, compact } = geometry();
      const off = world.offline;
      ctx.clearRect(0, 0, W, H);

      // 1. Quiet 5-step variable-radius halftone aura breathing around the central Circle mark
      const markR = Math.max(26, R * 0.3);
      const breath = reduced ? 0.5 : 0.5 + 0.5 * Math.sin(now / 1100);
      halftoneHalo(cx, cy, markR + 24 + breath * 5, 0.36 + breath * 0.1, scrim, markR + 3);

      // 2. Outer orbit, slowly turning in fine round dots
      ctx.fillStyle = faint;
      const turn = reduced ? 0 : now / 28000;
      for (let i = 0; i < 120; i++) {
        const a = turn + (i * Math.PI * 2) / 120;
        const big = i % 10 === 0;
        const rr = R + 26 + (big ? 3.5 : 0);
        ctx.globalAlpha = big ? 0.5 : 0.24;
        ctx.beginPath();
        ctx.arc(cx + Math.cos(a) * rr, cy + Math.sin(a) * rr, big ? 1.35 : 0.72, 0, Math.PI * 2);
        ctx.fill();
      }

      // 3. Direct P2P mesh links
      ctx.fillStyle = faint;
      for (let i = 0; i < nodes.length; i++) {
        for (let j = i + 1; j < nodes.length; j++) {
          const cut = off && (i === MACBOOK || j === MACBOOK);
          ctx.globalAlpha = cut ? 0.12 : 0.34;
          dottedLine(nodes[i].x, nodes[i].y, nodes[j].x, nodes[j].y, cut ? 10 : 5.5, 0.75);
        }
      }

      // 4. Central generative Circle mark
      ctx.globalAlpha = 1;
      drawCircleMark(ctx, cx, cy, markR, "research-lab", "halo", fg, 1, turn * 3);
      ctx.font = mono(600, compact ? 9 : 10);
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      ctx.fillStyle = fg;
      ctx.fillText(copy.circle, cx, cy + markR + 10);
      ctx.font = sans(450, compact ? 9.5 : 10.5);
      ctx.fillStyle = muted;
      ctx.fillText(copy.sharedFolder, cx, cy + markR + 24);

      // 5. Smooth cubic-eased packets with halftone dot wakes
      for (let k = packets.length - 1; k >= 0; k--) {
        const p = packets[k];
        const t = (now - p.born) / p.dur;
        if (t > 1) {
          packets.splice(k, 1);
          continue;
        }
        if (t < 0) continue;
        if (off && (p.from === MACBOOK || p.to === MACBOOK)) {
          packets.splice(k, 1);
          continue;
        }
        const a = nodes[p.from];
        const b = nodes[p.to];
        const e = t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2;
        const x = a.x + (b.x - a.x) * e;
        const y = a.y + (b.y - a.y) * e;
        const r = p.lead ? 3.1 : 2.0;
        ctx.fillStyle = fg;
        for (let s = 1; s <= 4; s++) {
          const te = Math.max(0, e - s * 0.025);
          ctx.globalAlpha = (p.lead ? 0.52 : 0.3) - s * 0.075;
          ctx.beginPath();
          ctx.arc(a.x + (b.x - a.x) * te, a.y + (b.y - a.y) * te, 1.25, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.globalAlpha = p.lead ? 1 : 0.68;
        ctx.beginPath();
        ctx.arc(x, y, r, 0, Math.PI * 2);
        ctx.fill();
        ctx.globalAlpha = 1;
        if (p.label && !(compact && !p.lead)) {
          const fade = Math.max(0, Math.min(1, (Math.min(t, 1 - t) - 0.14) * 8));
          if (fade > 0) tag(p.label, x + 40, y - 12, compact ? 8.5 : 9.5, "paper", fade);
        }
      }

      // 6. Devices: clean rounded paper tiles + soft 5-step halftone wake bloom
      const labelRects: Rect[] = [];
      nodes.forEach((n, i) => {
        const d = DEVICES[i];
        const down = off && i === MACBOOK;
        const size = compact ? 15 : 18;

        const glow = world.glowAt.get(i);
        if (glow !== undefined) {
          const k = (now - glow) / 2400;
          if (k < 1) {
            halftoneHalo(n.x, n.y, 24 + k * 20, 0.78 * (1 - k), fg, size * 0.45);
          } else {
            world.glowAt.delete(i);
          }
        }

        const badge = world.badges.get(i);
        if (badge?.kind === "draft") {
          ctx.globalAlpha = 0.88;
          ctx.strokeStyle = fg;
          ctx.lineWidth = 1.2;
          ctx.setLineDash([3, 4]);
          ctx.lineDashOffset = -now / 60;
          ctx.beginPath();
          ctx.arc(n.x, n.y, size * 0.85 + 6, 0, Math.PI * 2);
          ctx.stroke();
          ctx.setLineDash([]);
          ctx.lineDashOffset = 0;
        }

        ctx.globalAlpha = 1;
        roundedRectPath(ctx, n.x - size / 2, n.y - size / 2, size, size, 5);
        ctx.fillStyle = panel;
        ctx.fill();
        ctx.strokeStyle = down ? faint : badge ? fg : line2;
        ctx.lineWidth = badge ? 1.4 : 1.15;
        if (down) ctx.setLineDash([2.5, 2.5]);
        ctx.stroke();
        ctx.setLineDash([]);

        if (!down) {
          ctx.fillStyle = badge && (badge.kind === "wake" || badge.kind === "lock") ? fg : ok;
          ctx.beginPath();
          ctx.arc(n.x, n.y, compact ? 2.5 : 3, 0, Math.PI * 2);
          ctx.fill();
        }

        if (world.lockHolder === i) {
          const lx = n.x + size / 2 + 4;
          const ly = n.y - size / 2 - 8;
          ctx.strokeStyle = fg;
          ctx.lineWidth = 1.2;
          ctx.beginPath();
          ctx.arc(lx + 4, ly + 3, 2.8, Math.PI, 0);
          ctx.stroke();
          ctx.fillStyle = fg;
          roundedRectPath(ctx, lx, ly + 3, 8, 6, 1.5);
          ctx.fill();
        }

        const lines: { text: string; color: string; font: string }[] = [
          { text: d.name, color: fg, font: sans(600, compact ? 10 : 11.5) },
          {
            text: `${d.owner} · ${d.agents.join(" ")}`,
            color: muted,
            font: mono(450, compact ? 8.5 : 9.5),
          },
        ];
        if (down) {
          lines.push({
            text: copy.offlineTag,
            color: fg,
            font: mono(600, compact ? 8.5 : 9.5),
          });
        }
        const lh = compact ? 12.5 : 14.5;
        const textW = Math.max(
          ...lines.map((ln) => {
            ctx.font = ln.font;
            return ctx.measureText(ln.text).width;
          }),
        );

        const ux = Math.cos(n.a);
        const uy = Math.sin(n.a);
        let align: CanvasTextAlign = Math.abs(ux) < 0.3 ? "center" : ux > 0 ? "left" : "right";
        let lx = n.x + ux * (size * 0.72 + 8);
        let ly = n.y + uy * (size * 0.72 + 8);
        let top = uy < -0.3;
        const overflow =
          (align === "left" && lx + textW > W - 10) || (align === "right" && lx - textW < 10);
        if (overflow) {
          align = "center";
          lx = Math.min(W - 10 - textW / 2, Math.max(10 + textW / 2, n.x));
          ly = n.y + size / 2 + 12;
          top = false;
        }
        ctx.textAlign = align;
        ctx.textBaseline = "middle";
        const startY = top ? ly - (lines.length - 1) * lh : ly;
        labelRects[i] = {
          left: align === "center" ? lx - textW / 2 : align === "left" ? lx : lx - textW,
          top: startY - lh / 2,
          w: textW,
          h: lines.length * lh,
        };
        lines.forEach((ln, k) => {
          ctx.font = ln.font;
          ctx.fillStyle = ln.color;
          ctx.fillText(ln.text, lx, startY + k * lh);
        });

        if (i === MACBOOK && world.pending.length) {
          ctx.fillStyle = fg;
          world.pending.forEach((_, k) => {
            ctx.beginPath();
            ctx.arc(n.x + size / 2 + 8 + k * 7, n.y, 2.2, 0, Math.PI * 2);
            ctx.fill();
          });
        }
      });

      const nodeSize = compact ? 15 : 18;
      world.badges.forEach((b, i) => {
        const n = nodes[i];
        const dx = cx - n.x;
        const dy = cy - n.y;
        const len = Math.hypot(dx, dy) || 1;
        const reach = compact ? 36 : 46;
        const px = compact ? 8.5 : 9.5;
        const prefix =
          b.kind === "lock" ? "■ " : b.kind === "wait" ? "… " : b.kind === "done" ? "✓ " : "";
        const text = prefix + b.text;
        const spots: [number, number][] = [
          [n.x + (dx / len) * reach, n.y + (dy / len) * reach],
          [n.x, n.y - nodeSize / 2 - 20],
          [n.x, n.y + nodeSize / 2 + 20],
          [n.x + (dx / len) * reach * 1.7, n.y + (dy / len) * reach * 1.7],
        ];
        const nodeBox: Rect = {
          left: n.x - nodeSize / 2 - 4,
          top: n.y - nodeSize / 2 - 4,
          w: nodeSize + 8,
          h: nodeSize + 8,
        };
        const spot =
          spots.find(([x, y]) => {
            const r = tagRect(text, x, y, px);
            return !overlaps(r, nodeBox) && !labelRects.some((lr) => overlaps(r, lr));
          }) ?? spots[0];
        const fade = reduced ? 1 : Math.min(1, (now - b.born) / 240);
        const tone =
          b.kind === "done"
            ? "ok"
            : b.kind === "wake" || b.kind === "lock"
              ? "ink"
              : "paper";
        tag(text, spot[0], spot[1], px, tone, fade);
      });
    };

    if (reduced) {
      settleScene(0, performance.now());
      draw(performance.now());
    } else {
      startScene(0, performance.now());
      rafId = requestAnimationFrame(frame);
    }

    const resizeObserver = new ResizeObserver(() => {
      resize();
      if (reduced) draw(performance.now());
    });
    resizeObserver.observe(wrap);

    const themeObserver = new MutationObserver(() => {
      readTheme();
      if (reduced) draw(performance.now());
    });
    themeObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "data-theme"],
    });

    const io = new IntersectionObserver(([entry]) => {
      const was = visible;
      visible = entry.isIntersecting;
      if (visible && !was && !reduced) {
        cancelAnimationFrame(rafId);
        rafId = requestAnimationFrame(frame);
      }
    });
    io.observe(wrap);

    let reducedPoll = 0;
    if (reduced) {
      reducedPoll = window.setInterval(() => {
        if (jumpRef.current !== null) {
          const idx = jumpRef.current;
          jumpRef.current = null;
          settleScene(idx, performance.now());
          draw(performance.now());
        }
      }, 120);
    }

    return () => {
      cancelAnimationFrame(rafId);
      window.clearInterval(reducedPoll);
      resizeObserver.disconnect();
      themeObserver.disconnect();
      io.disconnect();
    };
  }, [copy]);

  return (
    <div className={styles.circleStage}>
      <div ref={wrapRef} className={styles.circleCanvasWrap}>
        <canvas ref={canvasRef} role="img" aria-label={copy.ariaLabel} />
      </div>
      <div className={styles.circleStatusBar}>
        <div className={styles.circleMeterRow} aria-hidden="true">
          <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" className={styles.asciiAccent} />
          <span className={styles.circleMeterTag}>0{scene + 1}</span>
          <span className={clsx("dot-bar", styles.circleDotMeter)}>
            <i
              key={run}
              className={styles.circleDotMeterFill}
              style={{ animationDuration: `${SCENE_MS[scene]}ms` }}
            />
          </span>
        </div>
        <p className={styles.circleCaption}>
          <span key={caption} className={styles.circleCaptionText}>
            {caption}
          </span>
        </p>
        <div className={styles.sceneChips}>
          {copy.scenes.map((sc, i) => (
            <button
              key={sc.chip}
              type="button"
              className={clsx(styles.sceneChip, i === scene && styles.sceneChipActive)}
              aria-pressed={i === scene}
              onClick={() => (jumpRef.current = i)}
            >
              <span className={styles.sceneChipLabel}>{sc.chip}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
