import type { KeyboardEvent as ReactKeyboardEvent } from "react";

/**
 * Handles ArrowLeft/ArrowRight (and optional ArrowUp/ArrowDown for vertical tablists),
 * Home, and End keyboard navigation across enabled `[role="tab"]` elements.
 */
export function handleTabListKeyDown(
  event: ReactKeyboardEvent<HTMLElement>,
  options: { vertical?: boolean } = {},
): void {
  const { vertical = false } = options;
  const prevKey = vertical ? "ArrowUp" : "ArrowLeft";
  const nextKey = vertical ? "ArrowDown" : "ArrowRight";
  const altPrevKey = "ArrowLeft";
  const altNextKey = "ArrowRight";

  let delta = 0;
  let jump: "start" | "end" | null = null;
  if (event.key === nextKey || (vertical && event.key === altNextKey)) {
    delta = 1;
  } else if (event.key === prevKey || (vertical && event.key === altPrevKey)) {
    delta = -1;
  } else if (event.key === "Home") {
    jump = "start";
  } else if (event.key === "End") {
    jump = "end";
  } else {
    return;
  }

  const tabs = Array.from(
    event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]:not([disabled])'),
  );
  if (tabs.length === 0) return;

  const active = document.activeElement as HTMLButtonElement | null;
  const currentIdx = active ? tabs.indexOf(active) : -1;
  if (currentIdx === -1) return;

  let nextIdx: number;
  if (jump === "start") {
    nextIdx = 0;
  } else if (jump === "end") {
    nextIdx = tabs.length - 1;
  } else {
    nextIdx = (currentIdx + delta + tabs.length) % tabs.length;
  }

  event.preventDefault();
  const nextTab = tabs[nextIdx];
  nextTab?.focus();
  nextTab?.click();
}
