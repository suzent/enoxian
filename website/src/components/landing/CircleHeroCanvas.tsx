"use client";
import { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { drawCircleMark } from "../shared-circle-identity";
import styles from "./Home.module.css";

/**
 * Hero illustration: a live Circle, played as a loop of short scenes.
 *
 * Five devices sit on a ring and sync directly with each other (every pair is
 * linked; there is no hub). Each scene scripts one thing a Circle does —
 * sync, a cross-device hand-off, a veiled draft, a file lock, an offline
 * device catching up — and ends back at the resting state, so the last scene
 * runs straight into the first.
 */

export interface CircleHeroCopy {
  circle: string;
  sharedFolder: string;
  offlineTag: string;
  ariaLabel: string;
  /** Chip labels and captions, one per scene, in play order. */
  scenes: [SceneCopy, SceneCopy, SceneCopy, SceneCopy, SceneCopy];
  /** Caption shown once the offline device is back. */
  offlineBack: string;
  /** Short texts used inside the animation. "{n}" is a count. */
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

/** Scene lengths in ms, in play order. */
const SCENE_MS = [6000, 8000, 8800, 7800, 9600];

const AMBIENT_LABELS = ["plan.md", "notes/", "msg", "task #4", "spec.pdf", "todo.md"];
const LOCAL_EDITS = ["draft.md", "plan.md", "todo.md", "spec.md"];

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
  /** Scripted packets are drawn larger than ambient traffic. */
  lead: boolean;
}

/** Everything a scene can change; reset at every scene boundary. */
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
    // 0 · Sync: ambient traffic only.
    [],

    // 1 · Hand-off: @claude drafts, mentions @codex, @codex edits.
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

    // 2 · Veil: @suzent drafts privately, Maya answers half, @suzent adapts.
    [
      { at: 300, run: (_w, _n, fx) => fx.broadcast(LAB, s.question) },
      { at: 1700, run: (w, now) => badge(w, HOME_MINI, s.suzentDrafting, "draft", now) },
      { at: 3000, run: (_w, _n, fx) => fx.broadcast(STUDIO, s.mayaReply) },
      { at: 4700, run: (w, now) => badge(w, HOME_MINI, s.held, "wait", now) },
      { at: 6000, run: (w, now) => badge(w, HOME_MINI, s.postsRest, "done", now) },
      { at: 6300, run: (_w, _n, fx) => fx.broadcast(HOME_MINI, s.restAnswer) },
      { at: 8200, run: (w) => w.badges.clear() },
    ],

    // 3 · Locks: @pi holds config.toml, @openclaw waits, then takes its turn.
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

    // 4 · Offline: MacBook drops, keeps editing, comes back and merges.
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

export function CircleHeroCanvas({ copy }: { copy: CircleHeroCopy }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [scene, setScene] = useState(0);
  const [caption, setCaption] = useState(copy.scenes[0].caption);
  /** Bumped on every scene start so the chip's progress bar restarts. */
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
    let fg = "#0a0a0a";
    let muted = "#52524e";
    let bg = "#f4f3ef";

    const readTheme = () => {
      const cs = getComputedStyle(wrap);
      fg = cs.getPropertyValue("--enox-fg").trim() || fg;
      muted = cs.getPropertyValue("--enox-muted").trim() || muted;
      bg = cs.getPropertyValue("--enox-bg").trim() || bg;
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
        // One label per broadcast, on the packet with the longest flight.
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

    /** Reduced motion: show each scene as one still, its cues applied. */
    const settleScene = (idx: number, now: number) => {
      startScene(idx, now);
      packets.length = 0;
      const stillAt = SCENE_MS[idx] * 0.62;
      for (const cue of scenes[idx]) if (cue.at <= stillAt) cue.run(world, now, fx(now));
      packets.length = 0;
    };

    const geometry = () => {
      const compact = W < 520;
      const cx = W / 2;
      const cy = H / 2 + (compact ? 4 : 8);
      const R = Math.min(W * 0.3, H * 0.34);
      const nodes = DEVICES.map((_, i) => {
        const a = -Math.PI / 2 + (i * Math.PI * 2) / DEVICES.length;
        return { x: cx + Math.cos(a) * R, y: cy + Math.sin(a) * R, a };
      });
      return { cx, cy, R, nodes, compact };
    };

    /** Dotted line, drawn as small squares so it matches the dithered look. */
    const dotted = (x1: number, y1: number, x2: number, y2: number, gap: number, size: number) => {
      const len = Math.hypot(x2 - x1, y2 - y1);
      const n = Math.floor(len / gap);
      for (let i = 0; i <= n; i++) {
        const t = i / Math.max(1, n);
        ctx.fillRect(
          Math.round(x1 + (x2 - x1) * t - size / 2),
          Math.round(y1 + (y2 - y1) * t - size / 2),
          size,
          size,
        );
      }
    };

    /** Bayer-dithered disc: the same 4×4 matrix the app's shaders use. */
    const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    const ditherDisc = (x: number, y: number, r: number, density: number) => {
      const step = 2;
      for (let yy = -r; yy <= r; yy += step) {
        for (let xx = -r; xx <= r; xx += step) {
          const d = Math.hypot(xx, yy) / r;
          if (d > 1) continue;
          const local = density * (1 - d * d);
          const bx = ((xx / step) | 0) & 3;
          const by = ((yy / step) | 0) & 3;
          if (local > (BAYER[by * 4 + bx] + 0.5) / 16) {
            ctx.fillRect(Math.round(x + xx), Math.round(y + yy), 1.2, 1.2);
          }
        }
      }
    };

    const mono = (weight: number, px: number) =>
      `${weight} ${px}px "JetBrains Mono", ui-monospace, monospace`;

    type Rect = { left: number; top: number; w: number; h: number };
    const overlaps = (a: Rect, b: Rect) =>
      a.left < b.left + b.w && b.left < a.left + a.w && a.top < b.top + b.h && b.top < a.top + a.h;

    /** Where a tag centred on (x, y) lands, kept inside the canvas. */
    const tagRect = (text: string, x: number, y: number, px: number): Rect => {
      ctx.font = mono(600, px);
      const w = ctx.measureText(text).width + 12;
      const h = px + 9;
      return {
        left: Math.round(Math.min(W - 6 - w, Math.max(6, x - w / 2))),
        top: Math.round(y - h / 2),
        w,
        h,
      };
    };

    /** A boxed tag: inverted (solid) or outlined. */
    const tag = (text: string, x: number, y: number, px: number, solid: boolean, alpha: number) => {
      const { left, top, w, h } = tagRect(text, x, y, px);
      ctx.font = mono(600, px);
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.globalAlpha = alpha;
      ctx.fillStyle = solid ? fg : bg;
      ctx.fillRect(left, top, Math.round(w), h);
      if (!solid) {
        ctx.strokeStyle = fg;
        ctx.lineWidth = 1;
        ctx.strokeRect(left + 0.5, top + 0.5, Math.round(w) - 1, h - 1);
      }
      ctx.fillStyle = solid ? bg : fg;
      ctx.fillText(text, left + w / 2, top + h / 2 + 0.5);
      ctx.globalAlpha = 1;
    };

    const frame = (now: number) => {
      // Coming back from off-screen: carry the scene on where it left off
      // instead of firing every missed cue at once.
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

      // Ambient traffic between online devices: busy and labelled in the sync
      // scene, quieter elsewhere so the scripted packets stand out.
      const syncScene = sceneIdx === 0;
      if (now - lastSpawn > (syncScene ? 360 : 900)) {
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

      // Outer orbit, slowly turning.
      ctx.fillStyle = fg;
      ctx.globalAlpha = 0.28;
      const turn = reduced ? 0 : now / 26000;
      for (let i = 0; i < 120; i++) {
        const a = turn + (i * Math.PI * 2) / 120;
        const big = i % 10 === 0;
        const rr = R + 26 + (big ? 4 : 0);
        const s = big ? 2.4 : 1.2;
        ctx.fillRect(cx + Math.cos(a) * rr - s / 2, cy + Math.sin(a) * rr - s / 2, s, s);
      }

      // Mesh: every pair of devices is linked directly.
      for (let i = 0; i < nodes.length; i++) {
        for (let j = i + 1; j < nodes.length; j++) {
          const cut = off && (i === MACBOOK || j === MACBOOK);
          ctx.globalAlpha = cut ? 0.1 : 0.3;
          dotted(nodes[i].x, nodes[i].y, nodes[j].x, nodes[j].y, cut ? 9 : 5, 1.4);
        }
      }

      // Shared folder: the Circle's mark, the same on every device.
      ctx.globalAlpha = 1;
      const markR = Math.max(26, R * 0.3);
      drawCircleMark(ctx, cx, cy, markR, "research-lab", "halo", fg, 1, turn * 3);
      ctx.font = mono(500, compact ? 9 : 10);
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      ctx.fillStyle = fg;
      ctx.fillText(copy.circle, cx, cy + markR + 10);
      ctx.fillStyle = muted;
      ctx.fillText(copy.sharedFolder, cx, cy + markR + 24);

      // Packets.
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
        const size = p.lead ? 6 : 4;
        ctx.fillStyle = fg;
        for (let s = 1; s <= 4; s++) {
          const te = Math.max(0, e - s * 0.025);
          ctx.globalAlpha = (p.lead ? 0.6 : 0.4) - s * 0.09;
          ctx.fillRect(a.x + (b.x - a.x) * te - 1, a.y + (b.y - a.y) * te - 1, 2, 2);
        }
        ctx.globalAlpha = p.lead ? 1 : 0.75;
        ctx.fillRect(Math.round(x - size / 2), Math.round(y - size / 2), size, size);
        ctx.globalAlpha = 1;
        if (p.label && !(compact && !p.lead)) {
          // Mid-flight only, so a label never covers a device name.
          const fade = Math.max(0, Math.min(1, (Math.min(t, 1 - t) - 0.14) * 8));
          if (fade > 0) tag(p.label, x + 40, y - 12, compact ? 8.5 : 9.5, false, fade);
        }
      }

      // Devices. Each one records the box its name takes, so badges avoid it.
      const labelRects: Rect[] = [];
      nodes.forEach((n, i) => {
        const d = DEVICES[i];
        const down = off && i === MACBOOK;
        const size = compact ? 11 : 14;

        const glow = world.glowAt.get(i);
        if (glow !== undefined) {
          const k = (now - glow) / 2600;
          if (k < 1) {
            ctx.fillStyle = fg;
            ctx.globalAlpha = 0.55 * (1 - k);
            ditherDisc(n.x, n.y, 28 + k * 18, 0.9);
          } else {
            world.glowAt.delete(i);
          }
        }

        // A veiled draft: a dashed ring turning around the device.
        const badge = world.badges.get(i);
        if (badge?.kind === "draft") {
          ctx.globalAlpha = 0.9;
          ctx.strokeStyle = fg;
          ctx.lineWidth = 1;
          ctx.setLineDash([3, 4]);
          ctx.lineDashOffset = -now / 60;
          ctx.beginPath();
          ctx.arc(n.x, n.y, size + 9, 0, Math.PI * 2);
          ctx.stroke();
          ctx.setLineDash([]);
          ctx.lineDashOffset = 0;
        }

        ctx.globalAlpha = 1;
        ctx.fillStyle = bg;
        ctx.fillRect(n.x - size / 2 - 3, n.y - size / 2 - 3, size + 6, size + 6);
        ctx.strokeStyle = fg;
        ctx.lineWidth = 1.2;
        if (down) ctx.setLineDash([2, 2]);
        ctx.strokeRect(Math.round(n.x - size / 2) + 0.5, Math.round(n.y - size / 2) + 0.5, size, size);
        ctx.setLineDash([]);
        if (!down) {
          ctx.fillStyle = fg;
          ctx.fillRect(n.x - size / 2 + 3, n.y - size / 2 + 3, size - 6, size - 6);
        }

        // Lock holder: a small padlock beside the device.
        if (world.lockHolder === i) {
          const lx = n.x + size / 2 + 4;
          const ly = n.y - size / 2 - 10;
          ctx.strokeStyle = fg;
          ctx.lineWidth = 1.2;
          ctx.beginPath();
          ctx.arc(lx + 4, ly + 3, 3, Math.PI, 0);
          ctx.stroke();
          ctx.fillStyle = fg;
          ctx.fillRect(lx, ly + 3, 8, 6);
        }

        // Name and agents, outward from the centre.
        const lines: { text: string; color: string; weight: number }[] = [
          { text: d.name, color: fg, weight: 600 },
          { text: `${d.owner} · ${d.agents.join(" ")}`, color: muted, weight: 400 },
        ];
        if (down) lines.push({ text: copy.offlineTag, color: fg, weight: 600 });
        const fontPx = compact ? 9 : 10.5;
        const lh = compact ? 12 : 14;
        ctx.font = mono(600, fontPx);
        const textW = Math.max(...lines.map((ln) => ctx.measureText(ln.text).width));

        const ux = Math.cos(n.a);
        const uy = Math.sin(n.a);
        let align: CanvasTextAlign = Math.abs(ux) < 0.3 ? "center" : ux > 0 ? "left" : "right";
        let lx = n.x + ux * (size + 8);
        let ly = n.y + uy * (size + 8);
        let top = uy < -0.3;
        // A side label that would run off the canvas goes under the node.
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
          ctx.font = mono(ln.weight, fontPx);
          ctx.fillStyle = ln.color;
          ctx.fillText(ln.text, lx, startY + k * lh);
        });

        // Local edits waiting to sync, stacked beside the offline device.
        if (i === MACBOOK && world.pending.length) {
          ctx.fillStyle = fg;
          world.pending.forEach((_, k) => {
            ctx.fillRect(n.x + size / 2 + 6 + k * 7, n.y - 3, 5, 5);
          });
        }
      });

      // Badges: what an agent or device is doing. Try toward the centre,
      // then above, then below the device; take the first spot that leaves
      // every device name readable.
      const nodeSize = compact ? 11 : 14;
      world.badges.forEach((b, i) => {
        const n = nodes[i];
        const dx = cx - n.x;
        const dy = cy - n.y;
        const len = Math.hypot(dx, dy) || 1;
        const reach = compact ? 34 : 44;
        const px = compact ? 8.5 : 9.5;
        const prefix =
          b.kind === "lock" ? "■ " : b.kind === "wait" ? "… " : b.kind === "done" ? "✓ " : "";
        const text = prefix + b.text;
        const spots: [number, number][] = [
          [n.x + (dx / len) * reach, n.y + (dy / len) * reach],
          [n.x, n.y - nodeSize / 2 - 18],
          [n.x, n.y + nodeSize / 2 + 18],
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
        const fade = reduced ? 1 : Math.min(1, (now - b.born) / 260);
        const solid = b.kind === "wake" || b.kind === "done" || b.kind === "lock";
        tag(text, spot[0], spot[1], px, solid, fade);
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

    // Stop animating while the hero is scrolled out of view.
    const io = new IntersectionObserver(([entry]) => {
      const was = visible;
      visible = entry.isIntersecting;
      if (visible && !was && !reduced) {
        cancelAnimationFrame(rafId);
        rafId = requestAnimationFrame(frame);
      }
    });
    io.observe(wrap);

    // Reduced motion: chips switch between still frames.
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
        <p className={styles.circleCaption}>
          <span className={styles.circleCaptionIndex}>0{scene + 1}</span>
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
              {i === scene && (
                <span
                  key={run}
                  className={styles.sceneChipFill}
                  style={{ animationDuration: `${SCENE_MS[i]}ms` }}
                  aria-hidden="true"
                />
              )}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
