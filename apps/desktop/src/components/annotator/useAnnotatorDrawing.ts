import { useEffect, useRef, useState, type MutableRefObject, type PointerEvent, type RefObject } from "react";

import type { AnnotationItem } from "../../model";
import { clamp01, MIN_ZOOM, nextId, normBox, ZOOM_STEP, type AnnotatorTool } from "./geometry";

export interface UseAnnotatorDrawingOptions {
  stageRef: RefObject<HTMLDivElement>;
  activeTool: AnnotatorTool;
  color: string;
  spacePressed: boolean;
  setSpacePressed: (pressed: boolean) => void;
  items: AnnotationItem[];
  itemsRef: MutableRefObject<AnnotationItem[]>;
  commitNewItems: (next: AnnotationItem[]) => void;
  selectedId: string | null;
  setSelectedId: (id: string | null) => void;
  quickMode: boolean;
  zoomRef: MutableRefObject<number>;
  applyZoom: (rawZoom: number) => void;
  handleRequestClose: () => void;
  saveAndOptionallyClose: (closeAfter: boolean) => Promise<void>;
  handleUndo: () => void;
  handleRedo: () => void;
  handleDeleteSelected: () => void;
  navListLength: number;
  currentIndex: number;
  hasPrev: boolean;
  hasNext: boolean;
  navigateByOffset: (offset: -1 | 1) => void;
}

export function useAnnotatorDrawing({
  stageRef,
  activeTool,
  color,
  spacePressed,
  setSpacePressed,
  items,
  itemsRef,
  commitNewItems,
  setSelectedId,
  quickMode,
  zoomRef,
  applyZoom,
  handleRequestClose,
  saveAndOptionallyClose,
  handleUndo,
  handleRedo,
  handleDeleteSelected,
  navListLength,
  hasPrev,
  hasNext,
  navigateByOffset,
}: UseAnnotatorDrawingOptions) {
  const [draftItem, setDraftItem] = useState<AnnotationItem | null>(null);
  const [textDraft, setTextDraft] = useState<{ x: number; y: number; value: string } | null>(
    null,
  );
  const dragStartRef = useRef<[number, number] | null>(null);
  const draftItemRef = useRef<AnnotationItem | null>(null);

  const resetDrawing = () => {
    setDraftItem(null);
    draftItemRef.current = null;
    dragStartRef.current = null;
    setTextDraft(null);
  };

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
      const inTextInput =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        Boolean(target?.isContentEditable);
      const inInput =
        inTextInput ||
        Boolean(
          target?.closest?.(
            'button, select, a, [role="button"], [role="option"], [role="tab"]',
          ),
        );

      const inTextPopover = Boolean(target?.closest?.(".annotator-text-popover"));
      const isNonCaptionInteractive =
        target?.tagName === "TEXTAREA" ||
        (target?.tagName === "INPUT" && !target.classList.contains("annotator-caption")) ||
        Boolean(target?.isContentEditable) ||
        Boolean(
          target?.closest?.(
            'button, select, a, [role="button"], [role="option"], [role="tab"]',
          ),
        );

      if (e.key === "Escape") {
        if (inTextPopover) return;
        e.preventDefault();
        e.stopPropagation();
        handleRequestClose();
        return;
      }
      if (
        quickMode &&
        e.key === "Enter" &&
        !e.shiftKey &&
        !inTextPopover &&
        !isNonCaptionInteractive
      ) {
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
      if (!inInput && e.key === "ArrowLeft" && navListLength > 0 && hasPrev) {
        e.preventDefault();
        navigateByOffset(-1);
        return;
      }
      if (!inInput && e.key === "ArrowRight" && navListLength > 0 && hasNext) {
        e.preventDefault();
        navigateByOffset(1);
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
    navListLength,
    hasPrev,
    hasNext,
    navigateByOffset,
    applyZoom,
    zoomRef,
    setSpacePressed,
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

  const handlePointerDown = (e: PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0 || spacePressed) return;
    const [x, y] = toNormPoint(e.clientX, e.clientY);
    if (activeTool === "select") {
      setSelectedId(null);
      return;
    }
    if (activeTool === "text") {
      e.preventDefault();
      e.stopPropagation();
      setTextDraft({ x, y, value: "" });
      return;
    }

    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    dragStartRef.current = [x, y];
    const id = nextId();
    let initial: AnnotationItem | null = null;
    if (activeTool === "arrow") {
      initial = { kind: "arrow", id, x1: x, y1: y, x2: x, y2: y, color, stroke_width: 0.005 };
    } else if (activeTool === "rect") {
      initial = { kind: "rect", id, x, y, w: 0, h: 0, color, stroke_width: 0.004 };
    } else if (activeTool === "pen") {
      initial = { kind: "pen", id, points: [[x, y]], color, stroke_width: 0.004 };
    } else if (activeTool === "highlight") {
      initial = { kind: "highlight", id, points: [[x, y]], color, stroke_width: 0.018 };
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

  const handlePointerMove = (e: PointerEvent<SVGSVGElement>) => {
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

  return {
    draftItem,
    textDraft,
    setTextDraft,
    resetDrawing,
    handlePointerDown,
    handlePointerMove,
    finishDrag,
    commitTextDraft,
  };
}
