import { useCallback, useEffect, useRef, useState, type MouseEvent, type PointerEvent, type RefObject } from "react";

import { MAX_ZOOM, MIN_ZOOM, type AnnotatorTool } from "./geometry";

export interface UseZoomPanOptions {
  bodyRef: RefObject<HTMLDivElement>;
  stageRef: RefObject<HTMLDivElement>;
  imgW: number;
  imgH: number;
  activeTool: AnnotatorTool;
  spacePressed: boolean;
}

export function useZoomPan({
  bodyRef,
  stageRef,
  imgW,
  imgH,
  activeTool,
  spacePressed,
}: UseZoomPanOptions) {
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [isPanning, setIsPanning] = useState(false);
  const [bodySize, setBodySize] = useState<{ width: number; height: number }>({
    width: 0,
    height: 0,
  });

  const panDragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    originX: number;
    originY: number;
  } | null>(null);
  const zoomRef = useRef(zoom);
  zoomRef.current = zoom;
  const panRef = useRef(pan);
  panRef.current = pan;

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
  }, [bodyRef]);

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
    [bodyRef, stageRef, bodySize.height, bodySize.width, stageH, stageW],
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
    [bodyRef, clampPan],
  );

  const resetZoomPan = useCallback(() => {
    setZoom(MIN_ZOOM);
    setPan({ x: 0, y: 0 });
    setIsPanning(false);
    panDragRef.current = null;
  }, []);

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
  }, [bodyRef, applyZoom]);

  const handleBodyPointerDown = (e: PointerEvent<HTMLDivElement>) => {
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

  const handleBodyPointerMove = (e: PointerEvent<HTMLDivElement>) => {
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

  const handleBodyPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (!panDragRef.current || panDragRef.current.pointerId !== e.pointerId) return;
    panDragRef.current = null;
    setIsPanning(false);
  };

  const handleBodyDoubleClick = (e: MouseEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, .annotator-markup-bar")) return;
    if (activeTool !== "select") return;
    if (zoomRef.current > 1.05) {
      applyZoom(MIN_ZOOM);
    } else {
      applyZoom(2.5, { clientX: e.clientX, clientY: e.clientY });
    }
  };

  return {
    zoom,
    pan,
    zoomRef,
    isPanning,
    stageW,
    stageH,
    applyZoom,
    resetZoomPan,
    handleBodyPointerDown,
    handleBodyPointerMove,
    handleBodyPointerUp,
    handleBodyDoubleClick,
  };
}
