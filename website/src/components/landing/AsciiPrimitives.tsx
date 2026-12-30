"use client";
import { useEffect, useRef, type CSSProperties, type ReactNode } from "react";
import clsx from "clsx";
import { bayer4, cssVar, onPaletteChange } from "../shared-halftone";

export const ASCII_BRAILLE_SPINNER = [
  "⠋",
  "⠙",
  "⠹",
  "⠸",
  "⠼",
  "⠴",
  "⠦",
  "⠧",
  "⠇",
  "⠏",
] as const;

/**
 * Compositor-only ASCII glyph reel ported directly from `frontend/src/components/AsciiReel.tsx`.
 */
export function AsciiReel({
  frames = ASCII_BRAILLE_SPINNER,
  mode = "loop",
  durationMs,
  className,
}: {
  frames?: readonly string[];
  mode?: "once" | "loop";
  durationMs?: number;
  className?: string;
}) {
  const count = Math.max(1, frames.length);
  const widthCh = Math.max(1, ...frames.map((f) => Array.from(f).length));
  const style = {
    "--reel-end-once": `${-((count - 1) / count) * 100}%`,
    "--reel-duration": `${durationMs ?? (mode === "loop" ? count * 80 : 180)}ms`,
    minWidth: `${widthCh}ch`,
  } as CSSProperties;

  return (
    <span
      className={clsx("ascii-reel", `ascii-reel--${mode}`, className)}
      data-frames={count}
      style={style}
      aria-hidden="true"
    >
      <span className="ascii-reel__track">
        {frames.map((glyph, i) => (
          <span key={i} className="ascii-reel__cell">
            {glyph}
          </span>
        ))}
      </span>
    </span>
  );
}

/**
 * Round 8×8 pixel-dot status badge ported from `frontend/src/components/DotStatus.tsx`.
 */
const IN = Array.from({ length: 64 }, (_, i) => [i % 8, i >> 3]).filter(
  ([x, y]) => (x - 3.5) ** 2 + (y - 3.5) ** 2 < 17,
);
const CHECK = new Set(["2,4", "3,5", "4,4", "5,3", "5,2"]);

export function DotStatus({
  state,
  size = 15,
  className,
}: {
  state: "open" | "claimed" | "live" | "done";
  size?: number;
  className?: string;
}) {
  return (
    <svg
      className={clsx("dot-status", `dot-status--${state}`, className)}
      width={size}
      height={size}
      viewBox="0 0 8 8"
      aria-hidden="true"
    >
      {IN.map(([x, y]) => {
        const edge = (x - 3.5) ** 2 + (y - 3.5) ** 2 > 9;
        if (state !== "done" && !edge) return null;
        if (state === "done" && CHECK.has(`${x},${y}`)) return null;
        const a = (Math.atan2(y - 3.5, x - 3.5) / Math.PI / 2 + 1.25) % 1;
        return (
          <rect
            key={`${x}${y}`}
            x={x + 0.14}
            y={y + 0.14}
            width="0.72"
            height="0.72"
            style={state === "live" ? { opacity: 0.15 + 0.85 * a } : undefined}
          />
        );
      })}
    </svg>
  );
}

/**
 * Crisp 1-bit Bayer rim frame for live status pills (no rectangular text cutout).
 */
export function HalftoneFrameBadge({
  active = true,
  className,
  children,
}: {
  active?: boolean;
  className?: string;
  children: ReactNode;
}) {
  const boxRef = useRef<HTMLSpanElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    if (!active || !boxRef.current || !canvasRef.current) return;
    const el = boxRef.current;
    const canvas = canvasRef.current;

    const paint = () => {
      const ctx = canvas.getContext("2d");
      const width = canvas.clientWidth || el.clientWidth;
      const height = canvas.clientHeight || el.clientHeight;
      if (!ctx || !width || !height) return;
      const scale = Math.min(2, window.devicePixelRatio || 1);
      const cell = Math.max(2, Math.round(2 * scale));
      const w = Math.round(width * scale);
      const h = Math.round(height * scale);
      canvas.width = w;
      canvas.height = h;
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = cssVar("--fg-obsidian", el) || "#1b1a17";
      const cols = Math.ceil(w / cell);
      const rows = Math.ceil(h / cell);
      for (let j = 0; j < rows; j++) {
        for (let i = 0; i < cols; i++) {
          const deep = (Math.min(i, j, cols - 1 - i, rows - 1 - j) * cell) / scale;
          const density = 0.44 * Math.exp(-deep / 3.2);
          if (density > bayer4(i, j)) {
            const px = Math.max(1, Math.round(scale * 1.1));
            ctx.fillRect(i * cell, j * cell, px, px);
          }
        }
      }
    };

    paint();
    const unwatch = onPaletteChange(paint);
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(paint) : null;
    ro?.observe(el);
    return () => {
      unwatch();
      ro?.disconnect();
    };
  }, [active]);

  return (
    <span ref={boxRef} className={clsx(active && "halftone", className)}>
      {active && (
        <canvas ref={canvasRef} className="halftone-dots" aria-hidden="true" />
      )}
      {children}
    </span>
  );
}
