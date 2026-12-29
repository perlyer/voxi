import { buildDemoState, type DemoPreset } from "../demo";
import type { DesktopViewState } from "../model";

let demoViewOverride: DesktopViewState | null = null;
let demoRevisionSeq = 1;

export function currentDemoState(preset: DemoPreset): DesktopViewState {
  if (demoViewOverride === null) {
    demoViewOverride = buildDemoState(preset, 0);
  }
  return demoViewOverride;
}

export function getDemoBaseState(preset: DemoPreset): DesktopViewState {
  return demoViewOverride ?? buildDemoState(preset, 0);
}

export function updateDemoState(
  preset: DemoPreset,
  updater: (base: DesktopViewState) => Omit<DesktopViewState, "revision">,
): DesktopViewState {
  const base = getDemoBaseState(preset);
  demoRevisionSeq = Math.max(demoRevisionSeq, base.revision) + 1;
  demoViewOverride = { ...updater(base), revision: demoRevisionSeq };
  return demoViewOverride;
}
