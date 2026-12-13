import { useCallback, useEffect, useId, useRef, useState } from "react";

import { getStrings } from "../i18n";
import {
  formatMmSs,
  screenshotImageUrl,
  type AnnotationItem,
  type AnnotationsV1,
  type ScreenshotEntry,
  type ScreenshotStatus,
} from "../model";
import { IconClose, IconSparkles, IconTrash } from "./icons";

export type AnnotatorTool =
  | "select"
  | "arrow"
  | "rect"
  | "pen"
  | "highlight"
  | "text"
  | "redact_pixel"
  | "redact_solid";

const PALETTE = ["#ff6b00", "#ffffff", "#3ecf8e", "#ff6b6b", "#38bdf8"] as const;

export interface ScreenshotAnnotatorProps {
  conversationId: string;
  screenshot: ScreenshotEntry;
  audioBaseUrl: string | null;
  uiLanguage?: string;
  quickMode?: boolean;
  aiEnabled?: boolean;
  onSave: (annotations: AnnotationsV1, caption: string | null) => Promise<boolean> | Promise<void> | void;
  onClose: () => void;
  onJumpToAudio?: (ms: number) => void;
  onCopyImage?: (screenshotId: string) => void;
  onSetStatus?: (screenshotId: string, status: ScreenshotStatus) => void;
  onDescribeAi?: (screenshotId: string) => Promise<void>;
}

function nextId(): string {
  return `a_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v));
}

function polylineToSvgPoints(points: readonly [number, number][]): string {
  return points.map(([x, y]) => `${(x * 1000).toFixed(1)},${(y * 1000).toFixed(1)}`).join(" ");
}

function normBox(x: number, y: number, w: number, h: number) {
  return {
    x: Math.min(x, x + w),
    y: Math.min(y, y + h),
    w: Math.abs(w),
    h: Math.abs(h),
  };
}

export function ScreenshotAnnotator({
  conversationId,
  screenshot,
  audioBaseUrl,
  uiLanguage,
  quickMode = false,
  aiEnabled = false,
  onSave,
  onClose,
  onJumpToAudio,
  onCopyImage,
  onSetStatus,
  onDescribeAi,
}: ScreenshotAnnotatorProps) {
  const s = getStrings(uiLanguage).transcript;
  const arrowMarkerId = useId();
  const [tool, setTool] = useState<AnnotatorTool>("arrow");
  const [color, setColor] = useState<string>(PALETTE[0]);
  const [items, setItems] = useState<AnnotationItem[]>(
    () => screenshot.annotations?.items ?? [],
  );
  const [history, setHistory] = useState<AnnotationItem[][]>([]);
  const [redoStack, setRedoStack] = useState<AnnotationItem[][]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draftItem, setDraftItem] = useState<AnnotationItem | null>(null);
  const [caption, setCaption] = useState<string>(screenshot.caption ?? "");
  const [textDraft, setTextDraft] = useState<{ x: number; y: number; value: string } | null>(
    null,
  );
  const [saving, setSaving] = useState(false);
  const [describing, setDescribing] = useState(false);

  const stageRef = useRef<HTMLDivElement>(null);
  const imgRef = useRef<HTMLImageElement>(null);
  const pixelCanvasRef = useRef<HTMLCanvasElement>(null);
  const dragStartRef = useRef<[number, number] | null>(null);
  const itemsRef = useRef(items);
  itemsRef.current = items;
  const isDirtyRef = useRef(false);
  const lastServerCaptionRef = useRef<string>(screenshot.caption ?? "");
  const awaitingAiCaptionRef = useRef(false);

  const imgUrl = screenshotImageUrl(
    audioBaseUrl,
    conversationId,
    screenshot.relative_path,
  );

  // Full editor reset ONLY when switching to a different screenshot ID.
  // Background voxi://state pushes for the same screenshot ID must not wipe unsaved markup.
  useEffect(() => {
    setItems(screenshot.annotations?.items ?? []);
    setCaption(screenshot.caption ?? "");
    setHistory([]);
    setRedoStack([]);
    setSelectedId(null);
    setDraftItem(null);
    setTextDraft(null);
    isDirtyRef.current = false;
    lastServerCaptionRef.current = screenshot.caption ?? "";
    awaitingAiCaptionRef.current = false;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screenshot.id]);

  // Sync caption updates from backend (e.g. "Describe with AI") without touching drawings.
  useEffect(() => {
    const incoming = screenshot.caption ?? "";
    if (incoming === lastServerCaptionRef.current) return;
    lastServerCaptionRef.current = incoming;
    if (!isDirtyRef.current || awaitingAiCaptionRef.current) {
      setCaption(incoming);
      awaitingAiCaptionRef.current = false;
    }
  }, [screenshot.caption]);

  const commitNewItems = useCallback((next: AnnotationItem[]) => {
    isDirtyRef.current = true;
    setHistory((prev) => [...prev.slice(-30), itemsRef.current]);
    setRedoStack([]);
    setItems(next);
  }, []);

  const handleUndo = useCallback(() => {
    setHistory((prev) => {
      if (prev.length === 0) return prev;
      const last = prev[prev.length - 1];
      isDirtyRef.current = true;
      setRedoStack((r) => [...r, itemsRef.current]);
      setItems(last);
      setSelectedId(null);
      return prev.slice(0, -1);
    });
  }, []);

  const handleRedo = useCallback(() => {
    setRedoStack((prev) => {
      if (prev.length === 0) return prev;
      const next = prev[prev.length - 1];
      isDirtyRef.current = true;
      setHistory((h) => [...h, itemsRef.current]);
      setItems(next);
      setSelectedId(null);
      return prev.slice(0, -1);
    });
  }, []);

  const handleDeleteSelected = useCallback(() => {
    if (!selectedId) return;
    commitNewItems(itemsRef.current.filter((item) => item.id !== selectedId));
    setSelectedId(null);
  }, [selectedId, commitNewItems]);

  const drawRedactionsPreview = useCallback(() => {
    const canvas = pixelCanvasRef.current;
    const img = imgRef.current;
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

    const tmpCanvas = document.createElement("canvas");
    tmpCanvas.width = w;
    tmpCanvas.height = h;
    const tctx = tmpCanvas.getContext("2d");
    if (!tctx) return;
    try {
      tctx.drawImage(img, 0, 0, w, h);
    } catch {
      // If canvas is tainted in dev/demo, fall back to solid dark mask.
      for (const r of redacts) {
        const box = normBox(r.x, r.y, r.w, r.h);
        ctx.fillStyle = "#0a0a0c";
        ctx.fillRect(box.x * w, box.y * h, box.w * w, box.h * h);
      }
      return;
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
  }, [items, draftItem]);

  useEffect(() => {
    drawRedactionsPreview();
  }, [drawRedactionsPreview]);

  const saveAndOptionallyClose = useCallback(
    async (closeAfter: boolean) => {
      setSaving(true);
      try {
        const res = await onSave(
          { schema_version: 1, items: itemsRef.current },
          caption.trim() || null,
        );
        if (res !== false) {
          isDirtyRef.current = false;
        }
        if (closeAfter) {
          onClose();
        }
      } finally {
        setSaving(false);
      }
    },
    [caption, onClose, onSave],
  );

  const ensureSavedBeforeAction = useCallback(async () => {
    if (!isDirtyRef.current) return;
    setSaving(true);
    try {
      const res = await onSave(
        { schema_version: 1, items: itemsRef.current },
        caption.trim() || null,
      );
      if (res !== false) {
        isDirtyRef.current = false;
      }
    } finally {
      setSaving(false);
    }
  }, [caption, onSave]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (textDraft !== null) {
        if (e.key === "Escape") {
          e.preventDefault();
          setTextDraft(null);
        }
        return;
      }
      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";

      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
        return;
      }
      if (quickMode && e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        void saveAndOptionallyClose(true);
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) {
          handleRedo();
        } else {
          handleUndo();
        }
        return;
      }
      if (!inInput && (e.key === "Backspace" || e.key === "Delete")) {
        e.preventDefault();
        handleDeleteSelected();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    textDraft,
    quickMode,
    onClose,
    saveAndOptionallyClose,
    handleUndo,
    handleRedo,
    handleDeleteSelected,
  ]);

  const toNormPoint = (clientX: number, clientY: number): [number, number] => {
    const el = stageRef.current;
    if (!el) return [0, 0];
    const rect = el.getBoundingClientRect();
    return [
      clamp01((clientX - rect.left) / Math.max(1, rect.width)),
      clamp01((clientY - rect.top) / Math.max(1, rect.height)),
    ];
  };

  const handlePointerDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    const [x, y] = toNormPoint(e.clientX, e.clientY);
    if (tool === "select") {
      setSelectedId(null);
      return;
    }
    if (tool === "text") {
      setTextDraft({ x, y, value: "" });
      return;
    }

    e.currentTarget.setPointerCapture(e.pointerId);
    dragStartRef.current = [x, y];
    const id = nextId();
    if (tool === "arrow") {
      setDraftItem({
        kind: "arrow",
        id,
        x1: x,
        y1: y,
        x2: x,
        y2: y,
        color,
        stroke_width: 0.005,
      });
    } else if (tool === "rect") {
      setDraftItem({
        kind: "rect",
        id,
        x,
        y,
        w: 0,
        h: 0,
        color,
        stroke_width: 0.004,
      });
    } else if (tool === "pen") {
      setDraftItem({
        kind: "pen",
        id,
        points: [[x, y]],
        color,
        stroke_width: 0.004,
      });
    } else if (tool === "highlight") {
      setDraftItem({
        kind: "highlight",
        id,
        points: [[x, y]],
        color,
        stroke_width: 0.018,
      });
    } else if (tool === "redact_pixel" || tool === "redact_solid") {
      setDraftItem({
        kind: "redact",
        id,
        x,
        y,
        w: 0,
        h: 0,
        style: tool === "redact_pixel" ? "pixelate" : "solid",
      });
    }
  };

  const handlePointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!draftItem || !dragStartRef.current) return;
    const [x, y] = toNormPoint(e.clientX, e.clientY);
    const [sx, sy] = dragStartRef.current;

    if (draftItem.kind === "arrow") {
      setDraftItem({ ...draftItem, x2: x, y2: y });
    } else if (draftItem.kind === "rect" || draftItem.kind === "redact") {
      setDraftItem({ ...draftItem, w: x - sx, h: y - sy });
    } else if (draftItem.kind === "pen" || draftItem.kind === "highlight") {
      const prev = draftItem.points[draftItem.points.length - 1];
      if (!prev || Math.hypot(x - prev[0], y - prev[1]) >= 0.003) {
        setDraftItem({ ...draftItem, points: [...draftItem.points, [x, y]] });
      }
    }
  };

  const finishDrag = () => {
    if (!draftItem) return;
    let valid = true;
    let finalized = draftItem;
    if (draftItem.kind === "arrow") {
      valid = Math.hypot(draftItem.x2 - draftItem.x1, draftItem.y2 - draftItem.y1) > 0.01;
    } else if (draftItem.kind === "rect" || draftItem.kind === "redact") {
      const box = normBox(draftItem.x, draftItem.y, draftItem.w, draftItem.h);
      valid = box.w > 0.01 && box.h > 0.01;
      finalized = { ...draftItem, ...box };
    } else if (draftItem.kind === "pen" || draftItem.kind === "highlight") {
      valid = draftItem.points.length >= 2;
    }
    if (valid) {
      commitNewItems([...items, finalized]);
      setSelectedId(finalized.id);
    }
    setDraftItem(null);
    dragStartRef.current = null;
  };

  const commitTextDraft = () => {
    if (!textDraft) return;
    const clean = textDraft.value.trim();
    if (clean) {
      const item: AnnotationItem = {
        kind: "text",
        id: nextId(),
        x: textDraft.x,
        y: textDraft.y,
        text: clean,
        color,
        font_size: 0.022,
      };
      commitNewItems([...items, item]);
      setSelectedId(item.id);
    }
    setTextDraft(null);
  };

  const renderedItems = draftItem ? [...items, draftItem] : items;

  const tools: Array<{ id: AnnotatorTool; label: string }> = [
    { id: "select", label: s.annotatorToolSelect },
    { id: "arrow", label: s.annotatorToolArrow },
    { id: "rect", label: s.annotatorToolRect },
    { id: "pen", label: s.annotatorToolPen },
    { id: "highlight", label: s.annotatorToolHighlight },
    { id: "text", label: s.annotatorToolText },
    { id: "redact_pixel", label: s.annotatorToolRedactPixel },
    { id: "redact_solid", label: s.annotatorToolRedactSolid },
  ];

  return (
    <div
      className={quickMode ? "annotator-hud" : "annotator-overlay"}
      role="dialog"
      aria-modal={!quickMode}
      aria-label={s.annotatorTitle}
      onClick={(e) => {
        if (!quickMode && e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="annotator-dialog">
        <header className="annotator-head">
          <div className="annotator-head__meta">
            <span className="annotator-ts">{formatMmSs(screenshot.timestamp_ms)}</span>
            {(screenshot.app_name || screenshot.window_title) && (
              <span className="annotator-win">
                {[screenshot.app_name, screenshot.window_title]
                  .filter(Boolean)
                  .join(" — ")}
              </span>
            )}
          </div>
          <div className="annotator-head__actions">
            {onJumpToAudio && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => onJumpToAudio(screenshot.timestamp_ms)}
              >
                <span>{s.annotatorJumpAudio}</span>
              </button>
            )}
            {onCopyImage && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => {
                  void (async () => {
                    await ensureSavedBeforeAction();
                    onCopyImage(screenshot.id);
                  })();
                }}
              >
                <span>{s.annotatorCopyImage}</span>
              </button>
            )}
            {aiEnabled && onDescribeAi && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                disabled={describing}
                onClick={async () => {
                  setDescribing(true);
                  awaitingAiCaptionRef.current = true;
                  try {
                    await ensureSavedBeforeAction();
                    await onDescribeAi(screenshot.id);
                  } finally {
                    setDescribing(false);
                  }
                }}
              >
                <IconSparkles />
                <span>{describing ? s.annotatorDescribingAi : s.annotatorDescribeAi}</span>
              </button>
            )}
            {onSetStatus && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() =>
                  onSetStatus(
                    screenshot.id,
                    screenshot.status === "promoted" ? "filmstrip" : "promoted",
                  )
                }
              >
                <span>
                  {screenshot.status === "promoted"
                    ? s.visualsDismiss
                    : s.visualsPromote}
                </span>
              </button>
            )}
            <button
              type="button"
              className="btn-icon"
              aria-label={s.annotatorClose}
              onClick={onClose}
            >
              <IconClose />
            </button>
          </div>
        </header>

        <div className="annotator-toolbar">
          <div className="annotator-tools">
            {tools.map((t) => (
              <span key={t.id} style={{ display: "contents" }}>
                {t.id === "redact_pixel" && <span className="annotator-sep" aria-hidden="true" />}
                <button
                  type="button"
                  className={`btn btn--compact ${tool === t.id ? "btn--primary" : "btn--ghost"}`}
                  onClick={() => setTool(t.id)}
                >
                  <span>{t.label}</span>
                </button>
              </span>
            ))}
          </div>

          <div className="annotator-colors">
            {PALETTE.map((hex) => (
              <button
                key={hex}
                type="button"
                className={`annotator-swatch${color === hex ? " is-active" : ""}`}
                style={{ background: hex }}
                aria-label={hex}
                onClick={() => setColor(hex)}
              />
            ))}
          </div>

          <div className="annotator-history">
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              disabled={history.length === 0}
              onClick={handleUndo}
            >
              <span>{s.annotatorUndo}</span>
            </button>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              disabled={redoStack.length === 0}
              onClick={handleRedo}
            >
              <span>{s.annotatorRedo}</span>
            </button>
            {selectedId && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={handleDeleteSelected}
                aria-label={s.annotatorDelete}
              >
                <IconTrash />
              </button>
            )}
          </div>
        </div>

        <div className="annotator-body">
          <div
            ref={stageRef}
            className="annotator-stage"
            style={{
              aspectRatio: `${Math.max(1, screenshot.width)} / ${Math.max(1, screenshot.height)}`,
            }}
          >
            {imgUrl && (
              <img
                ref={imgRef}
                crossOrigin="anonymous"
                src={imgUrl}
                alt={screenshot.caption || screenshot.window_title || "Screenshot"}
                onLoad={drawRedactionsPreview}
              />
            )}
            <canvas ref={pixelCanvasRef} className="annotator-redact-canvas" />
            <svg
              className="annotator-svg"
              viewBox="0 0 1000 1000"
              preserveAspectRatio="none"
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={finishDrag}
              onPointerCancel={finishDrag}
            >
              <defs>
                {PALETTE.map((hex) => (
                  <marker
                    key={hex}
                    id={`${arrowMarkerId}-${hex.slice(1)}`}
                    markerWidth="6"
                    markerHeight="6"
                    refX="5"
                    refY="3"
                    orient="auto"
                  >
                    <path d="M0,0 L6,3 L0,6 Z" fill={hex} />
                  </marker>
                ))}
              </defs>

              {renderedItems.map((item) => {
                const isSel = item.id === selectedId;
                const onSelect = (e: React.PointerEvent) => {
                  if (tool === "select") {
                    e.stopPropagation();
                    setSelectedId(item.id);
                  }
                };
                if (item.kind === "arrow") {
                  const markerHex = PALETTE.includes(item.color as (typeof PALETTE)[number])
                    ? item.color.slice(1)
                    : PALETTE[0].slice(1);
                  return (
                    <line
                      key={item.id}
                      x1={item.x1 * 1000}
                      y1={item.y1 * 1000}
                      x2={item.x2 * 1000}
                      y2={item.y2 * 1000}
                      stroke={item.color}
                      strokeWidth={Math.max(3, item.stroke_width * 1000)}
                      strokeLinecap="round"
                      markerEnd={`url(#${arrowMarkerId}-${markerHex})`}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "rect") {
                  const box = normBox(item.x, item.y, item.w, item.h);
                  return (
                    <rect
                      key={item.id}
                      x={box.x * 1000}
                      y={box.y * 1000}
                      width={box.w * 1000}
                      height={box.h * 1000}
                      fill="none"
                      stroke={item.color}
                      strokeWidth={Math.max(2.5, item.stroke_width * 1000)}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "pen" || item.kind === "highlight") {
                  const isHi = item.kind === "highlight";
                  return (
                    <polyline
                      key={item.id}
                      fill="none"
                      stroke={item.color}
                      strokeOpacity={isHi ? 0.38 : 1}
                      strokeWidth={Math.max(isHi ? 14 : 3, item.stroke_width * 1000)}
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      points={polylineToSvgPoints(item.points)}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "redact") {
                  const box = normBox(item.x, item.y, item.w, item.h);
                  return (
                    <rect
                      key={item.id}
                      x={box.x * 1000}
                      y={box.y * 1000}
                      width={box.w * 1000}
                      height={box.h * 1000}
                      fill="transparent"
                      stroke={isSel ? "#ff6b00" : "rgba(255,255,255,0.35)"}
                      strokeDasharray="6 4"
                      strokeWidth={1.5}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "text") {
                  return (
                    <g
                      key={item.id}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    >
                      <rect
                        x={item.x * 1000 - 4}
                        y={item.y * 1000 - 18}
                        width={Math.max(40, item.text.length * 13 + 12)}
                        height={26}
                        rx={3}
                        fill="rgba(10,10,12,0.88)"
                        stroke={item.color}
                        strokeWidth={1.5}
                      />
                      <text
                        x={item.x * 1000 + 4}
                        y={item.y * 1000}
                        fill={item.color}
                        fontSize={Math.max(16, item.font_size * 1000)}
                        fontFamily="JetBrains Mono, SF Mono, monospace"
                      >
                        {item.text}
                      </text>
                    </g>
                  );
                }
                return null;
              })}
            </svg>

            {textDraft && (
              <div
                className="annotator-text-popover"
                style={{
                  left: `${Math.min(75, Math.max(2, textDraft.x * 100))}%`,
                  top: `${Math.min(85, Math.max(2, textDraft.y * 100))}%`,
                }}
              >
                <input
                  type="text"
                  autoFocus
                  value={textDraft.value}
                  placeholder={s.annotatorTextPrompt}
                  onChange={(e) =>
                    setTextDraft((prev) =>
                      prev ? { ...prev, value: e.target.value } : null,
                    )
                  }
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      commitTextDraft();
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      setTextDraft(null);
                    }
                  }}
                  onBlur={commitTextDraft}
                />
              </div>
            )}
          </div>
        </div>

        <footer className="annotator-foot">
          <input
            type="text"
            className="annotator-caption"
            value={caption}
            placeholder={s.annotatorCaptionPlaceholder}
            onChange={(e) => {
              isDirtyRef.current = true;
              setCaption(e.target.value);
            }}
          />
          {quickMode && (
            <span className="annotator-quick-hint">{s.annotatorQuickHint}</span>
          )}
          <div className="annotator-foot__btns">
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onClose}
            >
              <span>{s.annotatorClose}</span>
            </button>
            <button
              type="button"
              className="btn btn--primary btn--compact"
              disabled={saving}
              onClick={() => void saveAndOptionallyClose(true)}
            >
              <span>{quickMode ? s.annotatorSaveClose : s.annotatorSave}</span>
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}
