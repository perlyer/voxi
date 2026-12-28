import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { getStrings } from "../i18n";
import {
  formatMmSs,
  screenshotImageUrl,
  type AnnotationItem,
  type AnnotationsV1,
  type ScreenshotEntry,
  type ScreenshotStatus,
} from "../model";
import {
  IconChevronLeft,
  IconChevronRight,
  IconClose,
  IconCopy,
  IconPen,
  IconPlay,
  IconRedo,
  IconSparkles,
  IconTrash,
  IconUndo,
} from "./icons";
import { useDialogFocusTrap } from "./settingsShared";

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
const MIN_ZOOM = 1;
const MAX_ZOOM = 5;
const ZOOM_STEP = 1.25;

export interface ScreenshotAnnotatorProps {
  conversationId: string;
  screenshot: ScreenshotEntry;
  screenshots?: readonly ScreenshotEntry[];
  audioBaseUrl: string | null;
  uiLanguage?: string;
  quickMode?: boolean;
  aiEnabled?: boolean;
  onSave: (annotations: AnnotationsV1, caption: string | null) => Promise<boolean | void> | void;
  onClose: () => void;
  onSelectScreenshot?: (screenshotId: string) => void;
  onJumpToAudio?: (ms: number) => void;
  onCopyImage?: (screenshotId: string) => void;
  onSetStatus?: (screenshotId: string, status: ScreenshotStatus) => void;
  onDelete?: (screenshotId: string) => void;
  onDescribeAi?: (screenshotId: string) => Promise<void>;
}

function nextId(): string {
  return `a_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v));
}

function polylineToSvgPoints(
  points: readonly [number, number][],
  imgW: number,
  imgH: number,
): string {
  return points
    .map(([x, y]) => `${(x * imgW).toFixed(1)},${(y * imgH).toFixed(1)}`)
    .join(" ");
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
  screenshots,
  audioBaseUrl,
  uiLanguage,
  quickMode = false,
  aiEnabled = false,
  onSave,
  onClose,
  onSelectScreenshot,
  onJumpToAudio,
  onCopyImage,
  onSetStatus,
  onDelete,
  onDescribeAi,
}: ScreenshotAnnotatorProps) {
  const s = getStrings(uiLanguage).transcript;
  const arrowMarkerId = useId();
  const [markupOpen, setMarkupOpen] = useState<boolean>(quickMode);
  const [tool, setTool] = useState<AnnotatorTool>(() => (quickMode ? "arrow" : "select"));
  const activeTool: AnnotatorTool = markupOpen ? tool : "select";
  const [color, setColor] = useState<string>(PALETTE[0]);
  const [editorState, setEditorState] = useState<{
    items: AnnotationItem[];
    past: AnnotationItem[][];
    future: AnnotationItem[][];
  }>(() => ({
    items: screenshot.annotations?.items ?? [],
    past: [],
    future: [],
  }));
  const items = editorState.items;
  const history = editorState.past;
  const redoStack = editorState.future;
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draftItem, setDraftItem] = useState<AnnotationItem | null>(null);
  const [caption, setCaption] = useState<string>(screenshot.caption ?? "");
  const [textDraft, setTextDraft] = useState<{ x: number; y: number; value: string } | null>(
    null,
  );
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [describing, setDescribing] = useState(false);
  const [armedDelete, setArmedDelete] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [spacePressed, setSpacePressed] = useState(false);
  const [isPanning, setIsPanning] = useState(false);
  const [bodySize, setBodySize] = useState<{ width: number; height: number }>({
    width: 0,
    height: 0,
  });

  const dialogRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);

  useDialogFocusTrap(dialogRef, !quickMode);
  const imgRef = useRef<HTMLImageElement>(null);
  const pixelCanvasRef = useRef<HTMLCanvasElement>(null);
  const activeThumbRef = useRef<HTMLButtonElement>(null);
  const dragStartRef = useRef<[number, number] | null>(null);
  const draftItemRef = useRef<AnnotationItem | null>(null);
  const sourceCanvasCacheRef = useRef<{ url: string; canvas: HTMLCanvasElement } | null>(
    null,
  );
  const panDragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    originX: number;
    originY: number;
  } | null>(null);
  const switchingRef = useRef(false);
  const itemsRef = useRef(items);
  itemsRef.current = items;
  const zoomRef = useRef(zoom);
  zoomRef.current = zoom;
  const panRef = useRef(pan);
  panRef.current = pan;
  const isDirtyRef = useRef(false);
  const lastServerCaptionRef = useRef<string>(screenshot.caption ?? "");
  const awaitingAiCaptionRef = useRef(false);

  const navList =
    !quickMode && screenshots && screenshots.length > 1 && onSelectScreenshot
      ? screenshots
      : null;
  const currentIndex = navList
    ? navList.findIndex((entry) => entry.id === screenshot.id)
    : -1;

  useEffect(() => {
    setArmedDelete(false);
  }, [screenshot.id]);

  useEffect(() => {
    if (!armedDelete) return;
    const timer = window.setTimeout(() => setArmedDelete(false), 3200);
    return () => window.clearTimeout(timer);
  }, [armedDelete]);
  const hasPrev = Boolean(navList && currentIndex > 0);
  const hasNext = Boolean(navList && currentIndex >= 0 && currentIndex < navList.length - 1);

  const imgUrl = screenshotImageUrl(
    audioBaseUrl,
    conversationId,
    screenshot.relative_path,
  );

  // Full editor reset ONLY when switching to a different screenshot ID.
  // Background voxi://state pushes for the same screenshot ID must not wipe unsaved markup.
  useEffect(() => {
    setEditorState({
      items: screenshot.annotations?.items ?? [],
      past: [],
      future: [],
    });
    setCaption(screenshot.caption ?? "");
    setSelectedId(null);
    setDraftItem(null);
    draftItemRef.current = null;
    setTextDraft(null);
    setSaveError(false);
    setConfirmDiscard(false);
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setIsPanning(false);
    panDragRef.current = null;
    isDirtyRef.current = false;
    lastServerCaptionRef.current = screenshot.caption ?? "";
    awaitingAiCaptionRef.current = false;
    activeThumbRef.current?.scrollIntoView?.({
      behavior: "smooth",
      inline: "center",
      block: "nearest",
    });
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
    setSaveError(false);
    setEditorState((prev) => ({
      items: next,
      past: [...prev.past.slice(-30), prev.items],
      future: [],
    }));
  }, []);

  const handleUndo = useCallback(() => {
    setEditorState((prev) => {
      if (prev.past.length === 0) return prev;
      const last = prev.past[prev.past.length - 1];
      isDirtyRef.current = true;
      return {
        items: last,
        past: prev.past.slice(0, -1),
        future: [...prev.future, prev.items],
      };
    });
    setSelectedId(null);
  }, []);

  const handleRedo = useCallback(() => {
    setEditorState((prev) => {
      if (prev.future.length === 0) return prev;
      const next = prev.future[prev.future.length - 1];
      isDirtyRef.current = true;
      return {
        items: next,
        past: [...prev.past, prev.items],
        future: prev.future.slice(0, -1),
      };
    });
    setSelectedId(null);
  }, []);

  const handleRequestClose = useCallback(() => {
    if (!quickMode && isDirtyRef.current && !confirmDiscard) {
      setConfirmDiscard(true);
      return;
    }
    setConfirmDiscard(false);
    onClose();
  }, [confirmDiscard, onClose, quickMode]);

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

    let tctx: CanvasRenderingContext2D | null = null;
    const cacheKey = imgUrl ?? img.currentSrc;
    let cached = sourceCanvasCacheRef.current;
    if (!cached || cached.url !== cacheKey || cached.canvas.width !== w || cached.canvas.height !== h) {
      const tmpCanvas = document.createElement("canvas");
      tmpCanvas.width = w;
      tmpCanvas.height = h;
      tctx = tmpCanvas.getContext("2d");
      if (!tctx) return;
      try {
        tctx.drawImage(img, 0, 0, w, h);
        cached = { url: cacheKey, canvas: tmpCanvas };
        sourceCanvasCacheRef.current = cached;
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
  }, [items, draftItem]);

  useEffect(() => {
    drawRedactionsPreview();
  }, [drawRedactionsPreview]);

  const saveAndOptionallyClose = useCallback(
    async (closeAfter: boolean) => {
      setSaving(true);
      setSaveError(false);
      try {
        const res = await onSave(
          { schema_version: 1, items: itemsRef.current },
          caption.trim() || null,
        );
        if (res === false) {
          setSaveError(true);
          return;
        }
        isDirtyRef.current = false;
        setConfirmDiscard(false);
        if (closeAfter) {
          onClose();
        }
      } catch {
        setSaveError(true);
      } finally {
        setSaving(false);
      }
    },
    [caption, onClose, onSave],
  );

  const ensureSavedBeforeAction = useCallback(async (): Promise<boolean> => {
    if (!isDirtyRef.current) return true;
    setSaving(true);
    setSaveError(false);
    try {
      const res = await onSave(
        { schema_version: 1, items: itemsRef.current },
        caption.trim() || null,
      );
      if (res === false) {
        setSaveError(true);
        return false;
      }
      isDirtyRef.current = false;
      return true;
    } catch {
      setSaveError(true);
      return false;
    } finally {
      setSaving(false);
    }
  }, [caption, onSave]);

  const navigateToScreenshot = useCallback(
    async (targetId: string) => {
      if (!onSelectScreenshot || targetId === screenshot.id || switchingRef.current) {
        return;
      }
      switchingRef.current = true;
      try {
        const saved = await ensureSavedBeforeAction();
        if (!saved) return;
        onSelectScreenshot(targetId);
      } finally {
        switchingRef.current = false;
      }
    },
    [ensureSavedBeforeAction, onSelectScreenshot, screenshot.id],
  );

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const updateSize = () => {
      setBodySize((prev) => {
        const width = body.clientWidth;
        const height = body.clientHeight;
        if (prev.width === width && prev.height === height) return prev;
        return { width, height };
      });
    };
    updateSize();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(updateSize);
    ro.observe(body);
    return () => ro.disconnect();
  }, []);

  const imgW = Math.max(1, screenshot.width);
  const imgH = Math.max(1, screenshot.height);
  const availW = Math.max(0, bodySize.width - 28);
  const availH = Math.max(0, bodySize.height - 28);
  let stageW = 0;
  let stageH = 0;
  if (availW > 0 && availH > 0) {
    const aspect = imgW / imgH;
    if (availW / availH > aspect) {
      stageH = availH;
      stageW = availH * aspect;
    } else {
      stageW = availW;
      stageH = availW / aspect;
    }
  }

  const clampPan = useCallback(
    (nextPan: { x: number; y: number }, targetZoom: number) => {
      if (targetZoom <= 1.001) return { x: 0, y: 0 };
      const body = bodyRef.current;
      const stage = stageRef.current;
      const bw = body?.clientWidth ?? bodySize.width;
      const bh = body?.clientHeight ?? bodySize.height;
      const sw = (stage?.offsetWidth || stageW || bw) * targetZoom;
      const sh = (stage?.offsetHeight || stageH || bh) * targetZoom;
      const maxX = Math.max(0, (sw - bw) / 2 + 24);
      const maxY = Math.max(0, (sh - bh) / 2 + 24);
      return {
        x: Math.max(-maxX, Math.min(maxX, nextPan.x)),
        y: Math.max(-maxY, Math.min(maxY, nextPan.y)),
      };
    },
    [bodySize.height, bodySize.width, stageH, stageW],
  );

  const applyZoom = useCallback(
    (rawZoom: number, focal?: { clientX: number; clientY: number }) => {
      const nextZoom =
        rawZoom <= 1.02 ? MIN_ZOOM : Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, rawZoom));
      const curZoom = zoomRef.current;
      const curPan = panRef.current;
      if (nextZoom === MIN_ZOOM) {
        setZoom(MIN_ZOOM);
        setPan({ x: 0, y: 0 });
        return;
      }
      if (focal && bodyRef.current) {
        const rect = bodyRef.current.getBoundingClientRect();
        const dx = focal.clientX - (rect.left + rect.width / 2);
        const dy = focal.clientY - (rect.top + rect.height / 2);
        const wx = (dx - curPan.x) / curZoom;
        const wy = (dy - curPan.y) / curZoom;
        setPan(
          clampPan(
            { x: dx - wx * nextZoom, y: dy - wy * nextZoom },
            nextZoom,
          ),
        );
      } else {
        const ratio = nextZoom / curZoom;
        setPan(
          clampPan(
            { x: curPan.x * ratio, y: curPan.y * ratio },
            nextZoom,
          ),
        );
      }
      setZoom(nextZoom);
    },
    [clampPan],
  );

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const curZoom = zoomRef.current;
      const intensity = e.ctrlKey ? 0.01 : 0.0025;
      const factor = Math.exp(-e.deltaY * intensity);
      const clampedFactor =
        Math.abs(e.deltaY) >= 40 && !e.ctrlKey
          ? e.deltaY < 0
            ? 1.15
            : 1 / 1.15
          : Math.min(1.25, Math.max(0.8, factor));
      applyZoom(curZoom * clampedFactor, {
        clientX: e.clientX,
        clientY: e.clientY,
      });
    };
    body.addEventListener("wheel", onWheel, { passive: false });
    return () => body.removeEventListener("wheel", onWheel);
  }, [applyZoom]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (textDraft !== null) {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          setTextDraft(null);
        }
        return;
      }
      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";

      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        handleRequestClose();
        return;
      }
      if (quickMode && e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        void saveAndOptionallyClose(true);
        return;
      }
      if (!inInput && (e.metaKey || e.ctrlKey) && (e.code === "KeyZ" || e.key.toLowerCase() === "z")) {
        e.preventDefault();
        if (e.shiftKey) {
          handleRedo();
        } else {
          handleUndo();
        }
        return;
      }
      if (!inInput && e.key === "ArrowLeft" && navList && hasPrev) {
        e.preventDefault();
        void navigateToScreenshot(navList[currentIndex - 1].id);
        return;
      }
      if (!inInput && e.key === "ArrowRight" && navList && hasNext) {
        e.preventDefault();
        void navigateToScreenshot(navList[currentIndex + 1].id);
        return;
      }
      if (!inInput && (e.key === "+" || e.key === "=")) {
        e.preventDefault();
        applyZoom(zoomRef.current * ZOOM_STEP);
        return;
      }
      if (!inInput && (e.key === "-" || e.key === "_")) {
        e.preventDefault();
        applyZoom(zoomRef.current / ZOOM_STEP);
        return;
      }
      if (!inInput && e.key === "0") {
        e.preventDefault();
        applyZoom(MIN_ZOOM);
        return;
      }
      if (!inInput && e.code === "Space") {
        e.preventDefault();
        setSpacePressed(true);
        return;
      }
      if (!inInput && (e.key === "Backspace" || e.key === "Delete")) {
        e.preventDefault();
        handleDeleteSelected();
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space") {
        setSpacePressed(false);
      }
    };
    const onBlur = () => {
      setSpacePressed(false);
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [
    textDraft,
    quickMode,
    handleRequestClose,
    saveAndOptionallyClose,
    handleUndo,
    handleRedo,
    handleDeleteSelected,
    navList,
    hasPrev,
    hasNext,
    currentIndex,
    navigateToScreenshot,
    applyZoom,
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

  const handleBodyPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, .annotator-markup-bar")) return;
    const shouldPan =
      e.button === 1 ||
      (e.button === 0 && zoomRef.current > MIN_ZOOM && (spacePressed || activeTool === "select"));
    if (!shouldPan) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    panDragRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      originX: panRef.current.x,
      originY: panRef.current.y,
    };
    setIsPanning(true);
  };

  const handleBodyPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = panDragRef.current;
    if (!drag || drag.pointerId !== e.pointerId) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    setPan(
      clampPan(
        { x: drag.originX + dx, y: drag.originY + dy },
        zoomRef.current,
      ),
    );
  };

  const handleBodyPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!panDragRef.current || panDragRef.current.pointerId !== e.pointerId) return;
    panDragRef.current = null;
    setIsPanning(false);
  };

  const handleBodyDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, .annotator-markup-bar")) return;
    if (activeTool !== "select") return;
    if (zoomRef.current > 1.05) {
      applyZoom(MIN_ZOOM);
    } else {
      applyZoom(2.5, { clientX: e.clientX, clientY: e.clientY });
    }
  };

  const handlePointerDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0 || spacePressed) return;
    const [x, y] = toNormPoint(e.clientX, e.clientY);
    if (activeTool === "select") {
      setSelectedId(null);
      return;
    }
    if (activeTool === "text") {
      setTextDraft({ x, y, value: "" });
      return;
    }

    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    dragStartRef.current = [x, y];
    const id = nextId();
    let initial: AnnotationItem | null = null;
    if (activeTool === "arrow") {
      initial = {
        kind: "arrow",
        id,
        x1: x,
        y1: y,
        x2: x,
        y2: y,
        color,
        stroke_width: 0.005,
      };
    } else if (activeTool === "rect") {
      initial = {
        kind: "rect",
        id,
        x,
        y,
        w: 0,
        h: 0,
        color,
        stroke_width: 0.004,
      };
    } else if (activeTool === "pen") {
      initial = {
        kind: "pen",
        id,
        points: [[x, y]],
        color,
        stroke_width: 0.004,
      };
    } else if (activeTool === "highlight") {
      initial = {
        kind: "highlight",
        id,
        points: [[x, y]],
        color,
        stroke_width: 0.018,
      };
    } else if (activeTool === "redact_pixel" || activeTool === "redact_solid") {
      initial = {
        kind: "redact",
        id,
        x,
        y,
        w: 0,
        h: 0,
        style: activeTool === "redact_pixel" ? "pixelate" : "solid",
      };
    }
    draftItemRef.current = initial;
    setDraftItem(initial);
  };

  const handlePointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const cur = draftItemRef.current;
    if (!cur || !dragStartRef.current) return;
    const [x, y] = toNormPoint(e.clientX, e.clientY);
    const [sx, sy] = dragStartRef.current;

    let updated: AnnotationItem = cur;
    if (cur.kind === "arrow") {
      updated = { ...cur, x2: x, y2: y };
    } else if (cur.kind === "rect" || cur.kind === "redact") {
      updated = { ...cur, w: x - sx, h: y - sy };
    } else if (cur.kind === "pen" || cur.kind === "highlight") {
      const prev = cur.points[cur.points.length - 1];
      if (!prev || Math.hypot(x - prev[0], y - prev[1]) >= 0.003) {
        updated = { ...cur, points: [...cur.points, [x, y]] };
      } else {
        return;
      }
    }
    draftItemRef.current = updated;
    setDraftItem(updated);
  };

  const finishDrag = () => {
    const cur = draftItemRef.current;
    if (!cur) return;
    let valid = true;
    let finalized = cur;
    if (cur.kind === "arrow") {
      valid = Math.hypot(cur.x2 - cur.x1, cur.y2 - cur.y1) > 0.01;
    } else if (cur.kind === "rect" || cur.kind === "redact") {
      const box = normBox(cur.x, cur.y, cur.w, cur.h);
      valid = box.w > 0.01 && box.h > 0.01;
      finalized = { ...cur, ...box };
    } else if (cur.kind === "pen" || cur.kind === "highlight") {
      valid = cur.points.length >= 2;
    }
    if (valid) {
      commitNewItems([...itemsRef.current, finalized]);
      setSelectedId(finalized.id);
    }
    draftItemRef.current = null;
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

  const dialogNode = (
    <div
      className={quickMode ? "annotator-hud" : "annotator-overlay"}
      role="dialog"
      aria-modal={!quickMode}
      aria-label={s.annotatorTitle}
      onClick={(e) => {
        if (!quickMode && e.target === e.currentTarget) {
          handleRequestClose();
        }
      }}
    >
      <div className="annotator-dialog" ref={dialogRef}>
        <header className="annotator-head">
          <div className="annotator-head__meta">
            {navList && currentIndex >= 0 && (
              <span className="annotator-counter">
                {currentIndex + 1} / {navList.length}
              </span>
            )}
            <span className="annotator-ts">{formatMmSs(screenshot.timestamp_ms)}</span>
            {(screenshot.app_name || screenshot.window_title) && (
              <span
                className="annotator-win"
                title={[screenshot.app_name, screenshot.window_title]
                  .filter(Boolean)
                  .join(" — ")}
              >
                {[screenshot.app_name, screenshot.window_title]
                  .filter(Boolean)
                  .join(" — ")}
              </span>
            )}
          </div>
          <div className="annotator-head__actions">
            {!quickMode && (
              <button
                type="button"
                className={`btn btn--compact ${
                  markupOpen ? "btn--primary" : "btn--ghost"
                }`}
                aria-pressed={markupOpen}
                onClick={() => {
                  setMarkupOpen((open) => {
                    const next = !open;
                    if (next && tool === "select") {
                      setTool("arrow");
                    }
                    if (!next) {
                      setSelectedId(null);
                      setTextDraft(null);
                    }
                    return next;
                  });
                }}
              >
                <IconPen />
                <span>{s.annotatorMarkupToggle}</span>
              </button>
            )}
            {onJumpToAudio && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost annotator-icon-btn"
                aria-label={s.annotatorJumpAudio}
                title={s.annotatorJumpAudio}
                onClick={() => onJumpToAudio(screenshot.timestamp_ms)}
              >
                <IconPlay />
              </button>
            )}
            {onCopyImage && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost annotator-icon-btn"
                aria-label={s.annotatorCopyImage}
                title={s.annotatorCopyImage}
                onClick={() => {
                  void (async () => {
                    const saved = await ensureSavedBeforeAction();
                    if (saved) onCopyImage(screenshot.id);
                  })();
                }}
              >
                <IconCopy />
              </button>
            )}
            {aiEnabled && onDescribeAi && !quickMode && (
              <button
                type="button"
                className="btn btn--ghost annotator-icon-btn"
                aria-label={describing ? s.annotatorDescribingAi : s.annotatorDescribeAi}
                title={describing ? s.annotatorDescribingAi : s.annotatorDescribeAi}
                disabled={describing}
                onClick={async () => {
                  setDescribing(true);
                  awaitingAiCaptionRef.current = true;
                  try {
                    const saved = await ensureSavedBeforeAction();
                    if (!saved) {
                      awaitingAiCaptionRef.current = false;
                      return;
                    }
                    await onDescribeAi(screenshot.id);
                  } catch {
                    awaitingAiCaptionRef.current = false;
                  } finally {
                    setDescribing(false);
                  }
                }}
              >
                <IconSparkles />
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
            {onDelete && !quickMode && (
              <button
                type="button"
                className={`btn ${
                  armedDelete
                    ? "btn--compact btn--danger-inline"
                    : "btn--ghost btn--danger-subtle annotator-icon-btn"
                }`}
                title={s.visualsDelete}
                aria-label={armedDelete ? s.visualsDeleteConfirm : s.visualsDelete}
                onClick={() => {
                  if (!armedDelete) {
                    setArmedDelete(true);
                    return;
                  }
                  setArmedDelete(false);
                  const deletedId = screenshot.id;
                  if (navList && onSelectScreenshot && navList.length > 1) {
                    const nextIdx =
                      currentIndex + 1 < navList.length
                        ? currentIndex + 1
                        : currentIndex - 1;
                    if (nextIdx >= 0 && navList[nextIdx]) {
                      onSelectScreenshot(navList[nextIdx].id);
                    } else {
                      onClose();
                    }
                  } else {
                    onClose();
                  }
                  onDelete(deletedId);
                }}
              >
                <IconTrash />
                {armedDelete && <span>{s.visualsDeleteConfirm}</span>}
              </button>
            )}
            <button
              type="button"
              className="modal-close-btn annotator-close-btn"
              aria-label={s.annotatorClose}
              title={s.annotatorClose}
              onClick={handleRequestClose}
            >
              <IconClose />
            </button>
          </div>
        </header>

        {confirmDiscard && (
          <div className="annotator-confirm-bar" role="alert">
            <span>{s.annotatorDiscardPrompt}</span>
            <div className="annotator-confirm-bar__btns">
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => setConfirmDiscard(false)}
              >
                <span>{s.annotatorDiscardCancel}</span>
              </button>
              <button
                type="button"
                className="btn btn--danger-inline btn--compact"
                onClick={() => {
                  isDirtyRef.current = false;
                  setConfirmDiscard(false);
                  onClose();
                }}
              >
                <span>{s.annotatorDiscardConfirm}</span>
              </button>
              <button
                type="button"
                className="btn btn--primary btn--compact"
                disabled={saving}
                onClick={() => void saveAndOptionallyClose(true)}
              >
                <span>{s.annotatorSave}</span>
              </button>
            </div>
          </div>
        )}

        {saveError && (
          <div className="annotator-error-bar" role="alert">
            <span>{s.annotatorSaveError}</span>
          </div>
        )}

        {markupOpen && (
          <div
            className="annotator-markup-bar"
            role="toolbar"
            aria-label={s.annotatorMarkupToggle}
            onPointerDown={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            <div className="annotator-tools">
              {tools.map((t) => (
                <span key={t.id} style={{ display: "contents" }}>
                  {t.id === "redact_pixel" && <span className="annotator-sep" aria-hidden="true" />}
                  <button
                    type="button"
                    className={`annotator-tool-btn${tool === t.id ? " is-active" : ""}`}
                    onClick={() => setTool(t.id)}
                  >
                    <span>{t.label}</span>
                  </button>
                </span>
              ))}
            </div>
            <span className="annotator-sep" aria-hidden="true" />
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
            <span className="annotator-sep" aria-hidden="true" />
            <div className="annotator-history">
              <button
                type="button"
                className="annotator-tool-icon-btn"
                aria-label={s.annotatorUndo}
                title={s.annotatorUndo}
                disabled={history.length === 0}
                onClick={handleUndo}
              >
                <IconUndo />
              </button>
              <button
                type="button"
                className="annotator-tool-icon-btn"
                aria-label={s.annotatorRedo}
                title={s.annotatorRedo}
                disabled={redoStack.length === 0}
                onClick={handleRedo}
              >
                <IconRedo />
              </button>
              {selectedId && (
                <button
                  type="button"
                  className="annotator-tool-icon-btn"
                  onClick={handleDeleteSelected}
                  aria-label={s.annotatorDelete}
                  title={s.annotatorDelete}
                >
                  <IconTrash />
                </button>
              )}
            </div>
          </div>
        )}

        <div
          ref={bodyRef}
          className={`annotator-body${zoom > MIN_ZOOM && (activeTool === "select" || spacePressed) ? " is-pannable" : ""}${isPanning ? " is-panning" : ""}`}
          onPointerDown={handleBodyPointerDown}
          onPointerMove={handleBodyPointerMove}
          onPointerUp={handleBodyPointerUp}
          onPointerCancel={handleBodyPointerUp}
          onDoubleClick={handleBodyDoubleClick}
        >
          <div
            ref={stageRef}
            className="annotator-stage"
            style={{
              ...(stageW > 0 && stageH > 0
                ? { width: `${stageW}px`, height: `${stageH}px` }
                : { aspectRatio: `${imgW} / ${imgH}` }),
              transform: `translate3d(${pan.x}px, ${pan.y}px, 0) scale(${zoom})`,
            }}
          >
            {imgUrl && (
              <img
                ref={imgRef}
                crossOrigin="anonymous"
                src={imgUrl}
                alt={screenshot.caption || screenshot.window_title || "Screenshot"}
                draggable={false}
                onLoad={drawRedactionsPreview}
              />
            )}
            <canvas ref={pixelCanvasRef} className="annotator-redact-canvas" />
            <svg
              className={`annotator-svg${activeTool === "select" ? " is-select" : ""}${spacePressed ? " is-pan-override" : ""}`}
              viewBox={`0 0 ${imgW} ${imgH}`}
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
                  if (activeTool === "select" && markupOpen) {
                    e.stopPropagation();
                    setSelectedId(item.id);
                  }
                };
                const baseDim = Math.max(imgW, imgH);
                if (item.kind === "arrow") {
                  const markerHex = PALETTE.includes(item.color as (typeof PALETTE)[number])
                    ? item.color.slice(1)
                    : PALETTE[0].slice(1);
                  return (
                    <line
                      key={item.id}
                      x1={item.x1 * imgW}
                      y1={item.y1 * imgH}
                      x2={item.x2 * imgW}
                      y2={item.y2 * imgH}
                      stroke={item.color}
                      strokeWidth={Math.max(3, item.stroke_width * baseDim)}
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
                      x={box.x * imgW}
                      y={box.y * imgH}
                      width={box.w * imgW}
                      height={box.h * imgH}
                      fill="none"
                      stroke={item.color}
                      strokeWidth={Math.max(2.5, item.stroke_width * baseDim)}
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
                      strokeWidth={Math.max(isHi ? 14 : 3, item.stroke_width * baseDim)}
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      points={polylineToSvgPoints(item.points, imgW, imgH)}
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
                      x={box.x * imgW}
                      y={box.y * imgH}
                      width={box.w * imgW}
                      height={box.h * imgH}
                      fill="transparent"
                      stroke={isSel ? "#ff6b00" : "rgba(255,255,255,0.35)"}
                      strokeDasharray="6 4"
                      strokeWidth={Math.max(1.5, baseDim * 0.0015)}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "text") {
                  const fontSize = Math.max(16, item.font_size * baseDim);
                  return (
                    <g
                      key={item.id}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    >
                      <rect
                        x={item.x * imgW - 4}
                        y={item.y * imgH - fontSize * 1.1}
                        width={Math.max(fontSize * 2.5, item.text.length * fontSize * 0.65 + 12)}
                        height={fontSize * 1.5}
                        rx={3}
                        fill="rgba(10,10,12,0.88)"
                        stroke={item.color}
                        strokeWidth={Math.max(1.5, baseDim * 0.0015)}
                      />
                      <text
                        x={item.x * imgW + 4}
                        y={item.y * imgH}
                        fill={item.color}
                        fontSize={fontSize}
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
                  transform: zoom > 1 ? `scale(${1 / zoom})` : undefined,
                  transformOrigin: "top left",
                }}
              >
                <input
                  type="text"
                  autoFocus
                  aria-label={s.annotatorTextInputLabel}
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

          {navList && (
            <>
              <button
                type="button"
                className="annotator-nav annotator-nav--prev"
                aria-label={s.annotatorPrev}
                title={s.annotatorPrev}
                disabled={!hasPrev}
                onClick={() => {
                  if (hasPrev) {
                    void navigateToScreenshot(navList[currentIndex - 1].id);
                  }
                }}
              >
                <IconChevronLeft />
              </button>
              <button
                type="button"
                className="annotator-nav annotator-nav--next"
                aria-label={s.annotatorNext}
                title={s.annotatorNext}
                disabled={!hasNext}
                onClick={() => {
                  if (hasNext) {
                    void navigateToScreenshot(navList[currentIndex + 1].id);
                  }
                }}
              >
                <IconChevronRight />
              </button>
            </>
          )}

          <div className="annotator-zoom" role="group" aria-label={s.annotatorZoomSlider}>
            <button
              type="button"
              className="annotator-zoom__btn"
              aria-label={s.annotatorZoomOut}
              title={s.annotatorZoomOut}
              disabled={zoom <= MIN_ZOOM}
              onClick={() => applyZoom(zoomRef.current / ZOOM_STEP)}
            >
              −
            </button>
            <input
              type="range"
              className="annotator-zoom__slider"
              min={100}
              max={500}
              step={10}
              value={Math.round(zoom * 100)}
              aria-label={s.annotatorZoomSlider}
              onChange={(e) => applyZoom(Number(e.target.value) / 100)}
            />
            <button
              type="button"
              className="annotator-zoom__pct"
              aria-label={s.annotatorZoomReset}
              title={s.annotatorZoomReset}
              disabled={zoom <= MIN_ZOOM}
              onClick={() => applyZoom(MIN_ZOOM)}
            >
              {Math.round(zoom * 100)}%
            </button>
            <button
              type="button"
              className="annotator-zoom__btn"
              aria-label={s.annotatorZoomIn}
              title={s.annotatorZoomIn}
              disabled={zoom >= MAX_ZOOM}
              onClick={() => applyZoom(zoomRef.current * ZOOM_STEP)}
            >
              +
            </button>
          </div>
        </div>

        {navList && (
          <div
            className="annotator-strip"
            role="listbox"
            aria-label={s.annotatorFilmstripLabel}
          >
            {navList.map((entry) => {
              const isActive = entry.id === screenshot.id;
              const thumbUrl = screenshotImageUrl(
                audioBaseUrl,
                conversationId,
                entry.relative_path,
              );
              return (
                <button
                  key={entry.id}
                  ref={isActive ? activeThumbRef : undefined}
                  type="button"
                  role="option"
                  aria-selected={isActive}
                  className={`annotator-strip__item${isActive ? " is-active" : ""}`}
                  title={
                    entry.caption ||
                    [entry.app_name, entry.window_title].filter(Boolean).join(" — ") ||
                    formatMmSs(entry.timestamp_ms)
                  }
                  onClick={() => void navigateToScreenshot(entry.id)}
                >
                  {thumbUrl && (
                    <img
                      src={thumbUrl}
                      alt={entry.caption || entry.window_title || formatMmSs(entry.timestamp_ms)}
                      draggable={false}
                    />
                  )}
                  <span className="annotator-strip__ts">
                    {formatMmSs(entry.timestamp_ms)}
                  </span>
                </button>
              );
            })}
          </div>
        )}

        <footer className="annotator-foot">
          <input
            type="text"
            className="annotator-caption"
            aria-label={s.annotatorCaptionLabel}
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

  if (!quickMode && typeof document !== "undefined") {
    return createPortal(dialogNode, document.body);
  }
  return dialogNode;
}
