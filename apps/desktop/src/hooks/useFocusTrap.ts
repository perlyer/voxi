import { useEffect, type RefObject } from "react";

export const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export interface UseFocusTrapOptions {
  /** Skip trapping Tab when focus is inside an open portaled menu matching this selector. */
  ignoreSelector?: string;
  /** Restore focus to the element active prior to enabling the trap on cleanup. */
  restoreFocus?: boolean;
  /** Focus the first focusable element inside the container when enabled. */
  autoFocusFirst?: boolean;
}

function isFocusableVisible(el: HTMLElement): boolean {
  let node: HTMLElement | null = el;
  while (node) {
    if (node.hidden || node.hasAttribute("inert")) return false;
    const cs = window.getComputedStyle(node);
    if (cs.display === "none" || cs.visibility === "hidden") return false;
    node = node.parentElement;
  }
  return true;
}

/** Traps keyboard Tab focus inside a modal/dialog container while enabled. */
export function useFocusTrap(
  containerRef: RefObject<HTMLElement | null>,
  enabled: boolean,
  options: UseFocusTrapOptions = {},
): void {
  const {
    ignoreSelector,
    restoreFocus = true,
    autoFocusFirst = true,
  } = options;

  useEffect(() => {
    if (!enabled) return;
    const prevFocused =
      restoreFocus && document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const container = containerRef.current;
    if (autoFocusFirst && container && !container.contains(document.activeElement)) {
      const first = container.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
      first?.focus();
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Tab") return;
      if (ignoreSelector) {
        const activeEl = document.activeElement;
        if (activeEl instanceof Element && activeEl.closest(ignoreSelector) !== null) {
          return;
        }
      }
      const root = containerRef.current;
      if (!root) return;
      const focusables = Array.from(
        root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
      ).filter(isFocusableVisible);
      if (focusables.length === 0) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (!root.contains(document.activeElement)) {
        event.preventDefault();
        first.focus();
      } else if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      prevFocused?.focus?.();
    };
  }, [containerRef, enabled, ignoreSelector, restoreFocus, autoFocusFirst]);
}
