"use client";
import { useEffect, useRef, type ReactNode } from "react";
import Link from "next/link";
import clsx from "clsx";
import {
  bayer4,
  clamp01,
  cssVar,
  onPaletteChange,
  prefersCalm,
} from "../shared-halftone";

const CELL = 3;
const ease = (from: number, to: number, k: number) =>
  Math.abs(to - from) < 0.004 ? to : from + (to - from) * k;

/**
 * High-contrast solid obsidian primary CTA (`background: var(--enox-fg)`)
 * with a subtle, luminous variable-radius round halftone wave (`--on-acc`)
 * following the cursor across the button surface:
 * - Zero edge/corner seams (solid background edge-to-edge)
 * - Zero white cutout box around the label
 * - Effortless legibility & unmistakable primary hierarchy
 */
export function HalftoneLink({
  href,
  className,
  children,
}: {
  href: string;
  className?: string;
  children: ReactNode;
}) {
  const linkRef = useRef<HTMLAnchorElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const el = linkRef.current;
    const canvas = canvasRef.current;
    if (!el || !canvas) return;

    let raf = 0;
    let last = 0;
    let over = false;
    let down = false;
    let near = 0;
    let press = 0;
    let x = 0;
    let y = 0;
    let toX = 0;
    let toY = 0;
    let sizeKey = "";
    let dotColor = "#ffffff";

    const wake = () => {
      if (!raf) {
        last = performance.now();
        raf = requestAnimationFrame(step);
      }
    };

    const point = (event: PointerEvent): [number, number] => {
      const box = el.getBoundingClientRect();
      return [event.clientX - box.left, event.clientY - box.top];
    };

    const step = (now: number) => {
      raf = 0;
      const ctx = canvas.getContext("2d");
      const width = canvas.clientWidth || el.clientWidth;
      const height = canvas.clientHeight || el.clientHeight;
      if (!ctx || !width || !el.isConnected) return;

      const dt = Math.min(50, now - last);
      const calm = prefersCalm();
      const goal = over || el.matches(":focus-visible") ? 1 : 0;
      last = now;

      near = ease(near, goal, calm ? 1 : 1 - Math.exp(-dt / 120));
      press = ease(press, down ? 1 : 0, calm ? 1 : 1 - Math.exp(-dt / 90));
      x = ease(x, toX, calm ? 1 : 1 - Math.exp(-dt / 75));
      y = ease(y, toY, calm ? 1 : 1 - Math.exp(-dt / 75));

      const scale = Math.min(2.5, window.devicePixelRatio || 1);
      const cell = Math.max(4, Math.round(CELL * scale));
      const w = Math.round(width * scale);
      const h = Math.round(height * scale);
      const key = `${w}x${h}`;
      if (sizeKey !== key) {
        sizeKey = key;
        canvas.width = w;
        canvas.height = h;
        dotColor = cssVar("--on-acc", el) || "#ffffff";
      }

      const cols = Math.ceil(w / cell);
      const rows = Math.ceil(h / cell);
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = dotColor;

      for (let j = 0; j < rows; j++) {
        for (let i = 0; i < cols; i++) {
          const cx = i * cell + cell / 2;
          const cy = j * cell + cell / 2;
          const deep =
            (Math.min(i, j, cols - 1 - i, rows - 1 - j) * cell) / scale;

          // Quiet halftone rim at rest + smooth radial spotlight under the pointer
          const rim = Math.exp(-deep / 3.8) * (0.16 + 0.16 * near);
          const dist = Math.hypot(cx - x * scale, cy - y * scale) / scale;
          const spot =
            Math.exp(-((dist / (52 + press * 26)) ** 2)) *
            (near * 0.34 + press * 0.18);
          const wave = calm
            ? 0
            : 0.04 *
              near *
              Math.sin(i * 0.45 + now * 0.0025) *
              Math.cos(j * 0.6 - now * 0.002);

          const tone = rim + spot + wave;
          const v = clamp01(tone * 1.15 - bayer4(i, j) * 0.32);
          if (v < 0.05) continue;

          ctx.globalAlpha = 0.12 + 0.24 * v;
          ctx.beginPath();
          ctx.arc(cx, cy, cell * (0.14 + 0.24 * v), 0, Math.PI * 2);
          ctx.fill();
        }
      }
      ctx.globalAlpha = 1;

      if (!calm && (near !== goal || goal || down || press > 0.01)) {
        raf = requestAnimationFrame(step);
      }
    };

    const on: [string, (event: PointerEvent) => void][] = [
      [
        "pointerenter",
        (event) => {
          [toX, toY] = point(event);
          x = toX;
          y = toY;
          over = true;
        },
      ],
      [
        "pointermove",
        (event) => {
          [toX, toY] = point(event);
        },
      ],
      [
        "pointerleave",
        () => {
          over = false;
          down = false;
        },
      ],
      [
        "pointerdown",
        (event) => {
          if (!event.button) {
            [toX, toY] = point(event);
            down = true;
          }
        },
      ],
      [
        "pointerup",
        () => {
          down = false;
        },
      ],
      [
        "pointercancel",
        () => {
          over = false;
          down = false;
        },
      ],
      ["focus", () => {}],
      ["blur", () => {}],
    ];

    const bound = on.map(
      ([type, act]) =>
        [
          type,
          (event: Event) => {
            act(event as PointerEvent);
            wake();
          },
        ] as const,
    );
    bound.forEach(([type, listener]) => el.addEventListener(type, listener));

    const repaint = () => {
      sizeKey = "";
      dotColor = cssVar("--on-acc", el) || "#ffffff";
      wake();
    };
    const unwatch = onPaletteChange(repaint);
    const resize =
      typeof ResizeObserver === "function" ? new ResizeObserver(repaint) : null;
    resize?.observe(el);
    wake();

    return () => {
      cancelAnimationFrame(raf);
      bound.forEach(([type, listener]) =>
        el.removeEventListener(type, listener),
      );
      unwatch();
      resize?.disconnect();
    };
  }, []);

  return (
    <Link ref={linkRef} href={href} className={clsx("halftone", className)}>
      <canvas ref={canvasRef} className="halftone-dots" aria-hidden="true" />
      <span style={{ position: "relative", zIndex: 1 }}>{children}</span>
    </Link>
  );
}
