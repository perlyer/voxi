import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

/**
 * Returns true if the trigger element is scrolled out of view or clipped by a
 * scrollable ancestor container, so floating popovers can auto-dismiss.
 */
export function isTriggerOutOfView(el: HTMLElement): boolean {
  const rect = el.getBoundingClientRect();
  if (rect.width === 0 && rect.height === 0) return true;
  if (
    rect.bottom <= 0 ||
    rect.top >= window.innerHeight ||
    rect.right <= 0 ||
    rect.left >= window.innerWidth
  ) {
    return true;
  }
  let parent = el.parentElement;
  while (parent && parent !== document.body) {
    const cs = window.getComputedStyle(parent);
    const clipsY =
      cs.overflowY === "auto" ||
      cs.overflowY === "scroll" ||
      cs.overflowY === "hidden" ||
      cs.overflowY === "clip";
    const clipsX =
      cs.overflowX === "auto" ||
      cs.overflowX === "scroll" ||
      cs.overflowX === "hidden" ||
      cs.overflowX === "clip";
    if (clipsY || clipsX) {
      const pr = parent.getBoundingClientRect();
      if (clipsY && (rect.top < pr.top - 2 || rect.bottom > pr.bottom + 2)) return true;
      if (clipsX && (rect.left < pr.left - 2 || rect.right > pr.right + 2)) return true;
    }
    parent = parent.parentElement;
  }
  return false;
}

export interface AnchoredPopoverCoords {
  left: number;
  width: number;
  maxWidth: number;
  top?: number;
  bottom?: number;
  maxHeight: number;
}

export interface UseAnchoredPopoverOptions {
  open: boolean;
  triggerRef: RefObject<HTMLElement | null>;
  popoverRef: RefObject<HTMLElement | null>;
  onDetach: () => void;
  align?: "left" | "right";
  minWidth?: number;
  maxHeight?: number;
  flipThreshold?: number;
  openUpward?: boolean;
  pad?: number;
  gap?: number;
  measurePopoverSize?: boolean;
  repositionKey?: number | string;
}

/**
 * Computes viewport-clamped floating popover coordinates anchored to a trigger
 * element with upward flip and automatic external-scroll detach (ignoring
 * scrolls occurring inside the popover itself).
 */
export function useAnchoredPopoverPosition({
  open,
  triggerRef,
  popoverRef,
  onDetach,
  align = "left",
  minWidth = 220,
  maxHeight = 320,
  flipThreshold = 200,
  openUpward = false,
  pad = 8,
  gap = 6,
  measurePopoverSize = false,
  repositionKey,
}: UseAnchoredPopoverOptions): AnchoredPopoverCoords | null {
  const [coords, setCoords] = useState<AnchoredPopoverCoords | null>(null);
  const onDetachRef = useRef(onDetach);
  onDetachRef.current = onDetach;

  useLayoutEffect(() => {
    if (!open) {
      setCoords(null);
      return;
    }

    const updatePosition = (closeIfDetached = false) => {
      const el = triggerRef.current;
      if (!el) return;
      if (closeIfDetached && isTriggerOutOfView(el)) {
        onDetachRef.current();
        return;
      }
      const rect = el.getBoundingClientRect();
      const popRect = measurePopoverSize
        ? popoverRef.current?.getBoundingClientRect()
        : undefined;
      const viewportMax = Math.max(160, window.innerWidth - pad * 2);
      const baseWidth =
        measurePopoverSize && popRect && popRect.width > 0
          ? popRect.width
          : Math.max(rect.width, minWidth);
      const width = Math.min(viewportMax, baseWidth);
      const rawLeft = align === "right" ? rect.right - width : rect.left;
      const left = Math.max(
        pad,
        Math.min(rawLeft, window.innerWidth - width - pad),
      );
      const maxWidth = Math.max(
        width,
        Math.min(viewportMax, window.innerWidth - left - pad),
      );

      const spaceBelow = Math.max(0, window.innerHeight - rect.bottom - pad);
      const spaceAbove = Math.max(0, rect.top - pad);
      const effectiveFlipThreshold =
        measurePopoverSize && popRect && popRect.height > 0
          ? Math.max(flipThreshold, popRect.height)
          : flipThreshold;
      const preferUp =
        (openUpward && (spaceAbove >= 220 || spaceAbove >= spaceBelow)) ||
        (!openUpward && spaceBelow < effectiveFlipThreshold && spaceAbove > spaceBelow);

      const availSpace = preferUp ? spaceAbove : spaceBelow;
      const computedMaxHeight = Math.min(maxHeight, Math.max(0, availSpace));

      const next: AnchoredPopoverCoords = preferUp
        ? {
            left,
            width,
            maxWidth,
            bottom: window.innerHeight - rect.top + gap,
            maxHeight: computedMaxHeight,
          }
        : {
            left,
            width,
            maxWidth,
            top: rect.bottom + gap,
            maxHeight: computedMaxHeight,
          };

      setCoords((prev) =>
        prev &&
        prev.left === next.left &&
        prev.width === next.width &&
        prev.maxWidth === next.maxWidth &&
        prev.top === next.top &&
        prev.bottom === next.bottom &&
        prev.maxHeight === next.maxHeight
          ? prev
          : next,
      );
    };

    const handleScroll = (event: Event) => {
      if (
        popoverRef.current &&
        event.target instanceof Node &&
        popoverRef.current.contains(event.target)
      ) {
        return;
      }
      updatePosition(true);
    };
    const handleResize = () => updatePosition(true);

    updatePosition(false);
    window.addEventListener("resize", handleResize);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [
    open,
    triggerRef,
    popoverRef,
    align,
    minWidth,
    maxHeight,
    flipThreshold,
    openUpward,
    pad,
    gap,
    measurePopoverSize,
    repositionKey,
  ]);

  return coords;
}

/**
 * Closes a cursor-positioned popover on window resize or external container
 * scroll while ignoring scroll events originating inside the popover itself.
 */
export function useExternalScrollClose(
  open: boolean,
  popoverRef: RefObject<HTMLElement | null>,
  onClose: () => void,
): void {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (!open) return;
    const handleResize = () => onCloseRef.current();
    const handleScroll = (event: Event) => {
      if (
        popoverRef.current &&
        event.target instanceof Node &&
        popoverRef.current.contains(event.target)
      ) {
        return;
      }
      onCloseRef.current();
    };
    window.addEventListener("resize", handleResize);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [open, popoverRef]);
}

export interface UsePopoverDismissOptions {
  open: boolean;
  refs: ReadonlyArray<RefObject<HTMLElement | null>>;
  onClose: () => void;
  eventType?: "pointerdown" | "mousedown";
  eventTarget?: "window" | "document";
  focusOnEscapeRef?: RefObject<HTMLElement | null>;
  handleEscape?: boolean;
  onKeyDown?: (event: KeyboardEvent) => void;
}

/**
 * Consolidates outside-click and capture-phase Escape-key dismissal (plus
 * optional custom keyboard handling) for portaled dropdowns, pickers, and
 * context menus so Escape consumes only the top popover.
 */
export function usePopoverDismiss({
  open,
  refs,
  onClose,
  eventType = "pointerdown",
  eventTarget = "window",
  focusOnEscapeRef,
  handleEscape = true,
  onKeyDown,
}: UsePopoverDismissOptions): void {
  useEffect(() => {
    if (!open) return;
    const targetNode = eventTarget === "document" ? document : window;
    const handlePointer = (event: Event) => {
      const target = event.target as Node | null;
      if (refs.some((ref) => ref.current?.contains(target))) {
        return;
      }
      onClose();
    };
    const handleKey = (event: KeyboardEvent) => {
      if (handleEscape && event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
        focusOnEscapeRef?.current?.focus();
        return;
      }
      onKeyDown?.(event);
    };
    targetNode.addEventListener(eventType, handlePointer);
    if (handleEscape || onKeyDown) {
      window.addEventListener("keydown", handleKey, true);
    }
    return () => {
      targetNode.removeEventListener(eventType, handlePointer);
      if (handleEscape || onKeyDown) {
        window.removeEventListener("keydown", handleKey, true);
      }
    };
  }, [open, refs, onClose, eventType, eventTarget, focusOnEscapeRef, handleEscape, onKeyDown]);
}
