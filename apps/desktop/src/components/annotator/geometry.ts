import type { AnnotationItem } from "../../model";

export type AnnotatorTool =
  | "select"
  | "arrow"
  | "rect"
  | "pen"
  | "highlight"
  | "text"
  | "redact_pixel"
  | "redact_solid";

export const PALETTE = ["#ff6b00", "#ffffff", "#3ecf8e", "#ff6b6b", "#38bdf8"] as const;
export const MIN_ZOOM = 1;
export const MAX_ZOOM = 5;
export const ZOOM_STEP = 1.25;

export function nextId(): string {
  return `a_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

export function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v));
}

export function polylineToSvgPoints(
  points: readonly [number, number][],
  imgW: number,
  imgH: number,
): string {
  return points
    .map(([x, y]) => `${(x * imgW).toFixed(1)},${(y * imgH).toFixed(1)}`)
    .join(" ");
}

export function normBox(x: number, y: number, w: number, h: number) {
  return {
    x: Math.min(x, x + w),
    y: Math.min(y, y + h),
    w: Math.abs(w),
    h: Math.abs(h),
  };
}

export interface SourceCanvasCache {
  url: string;
  canvas: HTMLCanvasElement;
}

export function drawRedactionsPreviewToCanvas(
  canvas: HTMLCanvasElement | null,
  img: HTMLImageElement | null,
  items: readonly AnnotationItem[],
  draftItem: AnnotationItem | null,
  imgUrl: string | null,
  cacheRef: { current: SourceCanvasCache | null },
): void {
  if (!canvas || !img || !img.complete || img.naturalWidth === 0) return;
  const w = img.naturalWidth;
  const h = img.naturalHeight;
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.clearRect(0, 0, w, h);

  const all = draftItem ? [...items, draftItem] : items;
  const redacts = all.filter(
    (i): i is Extract<AnnotationItem, { kind: "redact" }> => i.kind === "redact",
  );
  if (redacts.length === 0) return;

  let tctx: CanvasRenderingContext2D | null = null;
  const cacheKey = imgUrl ?? img.currentSrc;
  let cached = cacheRef.current;
  if (!cached || cached.url !== cacheKey || cached.canvas.width !== w || cached.canvas.height !== h) {
    const tmpCanvas = document.createElement("canvas");
    tmpCanvas.width = w;
    tmpCanvas.height = h;
    tctx = tmpCanvas.getContext("2d");
    if (!tctx) return;
    try {
      tctx.drawImage(img, 0, 0, w, h);
      cached = { url: cacheKey, canvas: tmpCanvas };
      cacheRef.current = cached;
    } catch {
      // If canvas is tainted in dev/demo, fall back to solid dark mask.
      for (const r of redacts) {
        const box = normBox(r.x, r.y, r.w, r.h);
        ctx.fillStyle = "#0a0a0c";
        ctx.fillRect(box.x * w, box.y * h, box.w * w, box.h * h);
      }
      return;
    }
  } else {
    tctx = cached.canvas.getContext("2d");
    if (!tctx) return;
  }

  for (const r of redacts) {
    const box = normBox(r.x, r.y, r.w, r.h);
    const x0 = Math.max(0, Math.floor(box.x * w));
    const y0 = Math.max(0, Math.floor(box.y * h));
    const bw = Math.max(1, Math.ceil(box.w * w));
    const bh = Math.max(1, Math.ceil(box.h * h));
    if (r.style === "solid") {
      ctx.fillStyle = "#0a0a0c";
      ctx.fillRect(x0, y0, bw, bh);
    } else {
      const block = Math.max(12, Math.round(Math.max(w, h) / 70));
      try {
        const data = tctx.getImageData(x0, y0, bw, bh);
        for (let by = 0; by < bh; by += block) {
          for (let bx = 0; bx < bw; bx += block) {
            const px = Math.min(bw - 1, bx + Math.floor(block / 2));
            const py = Math.min(bh - 1, by + Math.floor(block / 2));
            const idx = (py * bw + px) * 4;
            ctx.fillStyle = `rgb(${data.data[idx]},${data.data[idx + 1]},${data.data[idx + 2]})`;
            ctx.fillRect(
              x0 + bx,
              y0 + by,
              Math.min(block, bw - bx),
              Math.min(block, bh - by),
            );
          }
        }
      } catch {
        ctx.fillStyle = "#0a0a0c";
        ctx.fillRect(x0, y0, bw, bh);
      }
    }
  }
}

