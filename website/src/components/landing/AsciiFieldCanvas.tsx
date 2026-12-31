"use client";
import { useEffect, useRef } from "react";
import { cssVar, prefersCalm } from "../shared-halftone";

const GLYPHS = [" ", "·", "·", ":", "-", "+", "*"] as const;

/**
 * Lightweight procedural ASCII topographic wave field inspired by modern
 * technical/Swiss developer landing pages (Oxide / Factory / Departure Mono).
 *
 * Renders slow interference contours on a strict character cell grid (`· : - + *`),
 * parts gently under the pointer, pauses off-screen, and keeps a wide clear
 * zone in the center/copy area so typography stays 100% effortless to read.
 */
export function AsciiFieldCanvas({
  variant = "hero",
  className,
}: {
  variant?: "hero" | "closing";
  className?: string;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;

    const parent = canvas.parentElement;
    if (!parent) return;

    let W = 0;
    let H = 0;
    let color = "#b7b3a8";
    let accent = "#6d6a62";
    let rafId = 0;
    let lastDraw = 0;
    let visible = true;
    let ptrX = -9999;
    let ptrY = -9999;
    let smoothX = -9999;
    let smoothY = -9999;

    const CELL_W = 16;
    const CELL_H = 18;

    const readColors = () => {
      color = cssVar("--dot-scrim", canvas) || "#b7b3a8";
      accent = cssVar("--fg-slate", canvas) || "#6d6a62";
    };

    const resize = () => {
      const r = parent.getBoundingClientRect();
      W = Math.max(1, Math.round(r.width));
      H = Math.max(1, Math.round(r.height));
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
      canvas.style.width = `${W}px`;
      canvas.style.height = `${H}px`;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };

    readColors();
    resize();

    const render = (now: number) => {
      if (!W || !H) return;
      const calm = prefersCalm();
      const t = calm ? 1.4 : now * 0.00055;

      if (ptrX > -900) {
        smoothX = smoothX < -900 ? ptrX : smoothX + (ptrX - smoothX) * 0.14;
        smoothY = smoothY < -900 ? ptrY : smoothY + (ptrY - smoothY) * 0.14;
      } else {
        smoothX = -9999;
        smoothY = -9999;
      }

      ctx.clearRect(0, 0, W, H);
      ctx.font = '500 11px "JetBrains Mono", ui-monospace, monospace';
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";

      const cols = Math.ceil(W / CELL_W);
      const rows = Math.ceil(H / CELL_H);

      for (let r = 0; r < rows; r++) {
        const y = r * CELL_H + CELL_H / 2;
        const ny = y / H;

        for (let c = 0; c < cols; c++) {
          const x = c * CELL_W + CELL_W / 2;
          const nx = x / W;

          // Content-aware spatial mask: keep headlines, cards, and central emblems spotless.
          let mask = 1;
          if (variant === "hero") {
            // Clear behind the left copy column & right canvas center; live along top/bottom/outer margins & seam
            const dxLeft = (nx - 0.25) / 0.28;
            const dyLeft = (ny - 0.52) / 0.44;
            const clearLeft = Math.min(1, Math.hypot(dxLeft, dyLeft));
            const dxRight = (nx - 0.75) / 0.24;
            const dyRight = (ny - 0.5) / 0.42;
            const clearRight = Math.min(1, Math.hypot(dxRight, dyRight));
            mask =
              Math.pow(clearLeft, 2.2) *
              Math.pow(clearRight, 2.0);
          } else {
            // Closing: frame the lateral & bottom horizons while leaving a wide spotless oval in the center
            const dx = (nx - 0.5) / 0.38;
            const dy = (ny - 0.46) / 0.42;
            const radial = Math.min(1.25, Math.hypot(dx, dy));
            mask = radial < 0.78 ? 0 : Math.min(1, (radial - 0.78) / 0.42);
          }

          if (mask < 0.08) continue;

          // Smooth topographic interference field
          const w1 = Math.sin(c * 0.19 + r * 0.14 + t * 1.3);
          const w2 = Math.cos(c * 0.12 - r * 0.21 + t * 0.9);
          const w3 = Math.sin((c + r) * 0.09 - t * 0.7);
          let val = (w1 * 0.42 + w2 * 0.36 + w3 * 0.22) * 0.5 + 0.5;

          // Cursor ripple
          let boost = 0;
          if (smoothX > -900) {
            const dist = Math.hypot(x - smoothX, y - smoothY);
            if (dist < 170) {
              const ripple =
                (1 - dist / 170) *
                (0.65 + 0.35 * Math.sin(dist * 0.08 - now * 0.006));
              boost = Math.max(0, ripple * 0.55);
            }
          }

          const intensity = (val * 0.82 + boost) * mask;
          if (intensity < 0.24) continue;

          const idx = Math.min(
            GLYPHS.length - 1,
            Math.floor(intensity * GLYPHS.length),
          );
          const ch = GLYPHS[idx];
          if (ch === " ") continue;

          ctx.fillStyle = boost > 0.18 ? accent : color;
          ctx.globalAlpha = Math.min(0.75, 0.22 + intensity * 0.58);
          ctx.fillText(ch, x, y);
        }
      }
      ctx.globalAlpha = 1;
    };

    const loop = (now: number) => {
      if (now - lastDraw >= 36) {
        lastDraw = now;
        render(now);
      }
      if (visible && !prefersCalm()) {
        rafId = requestAnimationFrame(loop);
      }
    };

    const onMove = (e: PointerEvent) => {
      const box = parent.getBoundingClientRect();
      ptrX = e.clientX - box.left;
      ptrY = e.clientY - box.top;
    };
    const onLeave = () => {
      ptrX = -9999;
      ptrY = -9999;
    };

    parent.addEventListener("pointermove", onMove, { passive: true });
    parent.addEventListener("pointerleave", onLeave, { passive: true });

    render(performance.now());
    if (!prefersCalm()) {
      rafId = requestAnimationFrame(loop);
    }

    const ro = new ResizeObserver(() => {
      resize();
      render(performance.now());
    });
    ro.observe(parent);

    const mo = new MutationObserver(() => {
      readColors();
      render(performance.now());
    });
    mo.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "data-theme"],
    });

    const io = new IntersectionObserver(([entry]) => {
      const was = visible;
      visible = entry.isIntersecting;
      if (visible && !was && !prefersCalm()) {
        cancelAnimationFrame(rafId);
        rafId = requestAnimationFrame(loop);
      }
    });
    io.observe(parent);

    return () => {
      cancelAnimationFrame(rafId);
      parent.removeEventListener("pointermove", onMove);
      parent.removeEventListener("pointerleave", onLeave);
      ro.disconnect();
      mo.disconnect();
      io.disconnect();
    };
  }, [variant]);

  return <canvas ref={canvasRef} className={className} aria-hidden="true" />;
}
