import { useEffect, type RefObject } from "react";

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
 * Consolidates outside-click and Escape-key dismissal (plus optional custom
 * keyboard handling) for portaled dropdowns, pickers, and context menus.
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
      window.addEventListener("keydown", handleKey);
    }
    return () => {
      targetNode.removeEventListener(eventType, handlePointer);
      if (handleEscape || onKeyDown) {
        window.removeEventListener("keydown", handleKey);
      }
    };
  }, [open, refs, onClose, eventType, eventTarget, focusOnEscapeRef, handleEscape, onKeyDown]);
}
