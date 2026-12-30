"use client";
import { useEffect, useRef } from "react";
import { circleHalftone } from "../shared-circle-halftone";

/**
 * Halftone Circle emblem synced directly from `frontend/src/lib/circleHalftone.ts`:
 * renders the generative Circle mark in 5-step round dots with orbiting member stars.
 */
export function CircleHalftoneEmblem({
  circleId = "research-lab",
  members = [true, true, true, true, true],
  running = true,
  className,
}: {
  circleId?: string;
  members?: boolean[];
  running?: boolean;
  className?: string;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const memberKey = members.map((m) => (m ? "1" : "0")).join("");

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    return circleHalftone(canvas, { id: circleId, members, running });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [circleId, memberKey, running]);

  return <canvas ref={ref} className={className} aria-hidden="true" />;
}
