import type { TranscriptTurn } from "../../model";

const PLAYER_SPEED_KEY = "voxi.player_speed";
const PLAYER_POSITIONS_KEY = "voxi.player_positions";
export const LONG_CALL_RESUME_MIN_MS = 60_000;

export async function playElementsGuarded(
  els: readonly HTMLAudioElement[],
  token: number,
  isCurrent: (token: number) => boolean,
): Promise<boolean | null> {
  const results = await Promise.allSettled(
    els.map((el) => Promise.resolve(el.play?.())),
  );
  if (!isCurrent(token)) {
    for (const el of els) {
      el.pause?.();
    }
    return null;
  }
  return results.some((r) => r.status === "fulfilled");
}

export function readSavedSpeedIdx(): number {
  try {
    const raw = window.localStorage.getItem(PLAYER_SPEED_KEY);
    if (!raw) return 0;
    const speed = Number(raw);
    const idx = SPEEDS.indexOf(speed as (typeof SPEEDS)[number]);
    return idx >= 0 ? idx : 0;
  } catch {
    return 0;
  }
}

export function writeSavedSpeedIdx(idx: number): void {
  try {
    const speed = SPEEDS[idx];
    if (speed) {
      window.localStorage.setItem(PLAYER_SPEED_KEY, String(speed));
    }
  } catch {
    // Ignore storage failures.
  }
}

export function readPositionsMap(): Record<string, { ms: number; at: number }> {
  try {
    const raw = window.localStorage.getItem(PLAYER_POSITIONS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return typeof parsed === "object" && parsed !== null ? parsed : {};
  } catch {
    return {};
  }
}

export function readSavedPositionMs(conversationId: string, durationMs: number): number {
  if (durationMs < LONG_CALL_RESUME_MIN_MS) return 0;
  const entry = readPositionsMap()[conversationId];
  if (!entry || typeof entry.ms !== "number") return 0;
  if (entry.ms <= 2_000 || entry.ms >= durationMs - 3_000) return 0;
  return entry.ms;
}

export function writeSavedPositionMs(
  conversationId: string,
  ms: number,
  durationMs: number,
): void {
  if (!conversationId || durationMs < LONG_CALL_RESUME_MIN_MS) return;
  try {
    const map = readPositionsMap();
    if (ms <= 2_000 || ms >= durationMs - 3_000) {
      if (!(conversationId in map)) return;
      delete map[conversationId];
    } else {
      map[conversationId] = { ms: Math.round(ms), at: Date.now() };
      const entries = Object.entries(map).sort((a, b) => b[1].at - a[1].at);
      if (entries.length > 50) {
        for (const [oldId] of entries.slice(50)) {
          delete map[oldId];
        }
      }
    }
    window.localStorage.setItem(PLAYER_POSITIONS_KEY, JSON.stringify(map));
  } catch {
    // Ignore storage failures.
  }
}

export const SPEEDS = [1, 1.25, 1.5, 2] as const;
export const WAVE_BAR_COUNT = 64;

type WaveSpeaker = "you" | "other" | "neutral";

export interface WaveBar {
  height: number;
  speaker: WaveSpeaker;
}

export function hashBarUnit(seed: string, index: number): number {
  let hash = 2166136261 ^ index;
  for (let i = 0; i < seed.length; i += 1) {
    hash ^= seed.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  hash ^= index * 2654435761;
  return ((hash >>> 0) % 1000) / 1000;
}

export function turnSpeaker(turn: TranscriptTurn): "you" | "other" {
  const sp = turn.speaker.trim().toLowerCase();
  if (turn.track === "microphone" || sp === "you" || sp === "я") {
    return "you";
  }
  return "other";
}

export function buildWaveformBars(
  turns: readonly TranscriptTurn[],
  durationMs: number,
  seed: string,
  isDemo: boolean,
  count = WAVE_BAR_COUNT,
): WaveBar[] {
  if (turns.length === 0) {
    return Array.from({ length: count }, (_, i) => {
      const wave = 0.5 + 0.5 * Math.sin(i * 0.42 + seed.length * 0.3);
      const jitter = hashBarUnit(seed, i);
      return {
        height: Math.round(24 + wave * 34 + jitter * 24),
        speaker: "neutral" as const,
      };
    });
  }

  const maxTurnEnd = Math.max(
    1,
    ...turns.map((turn) => Math.max(turn.end_ms, turn.start_ms + 500)),
  );
  const useScaledTimeline = isDemo && maxTurnEnd < durationMs * 0.2;
  const timelineTotal = useScaledTimeline
    ? maxTurnEnd
    : Math.max(durationMs, maxTurnEnd, 1000);
  const binMs = timelineTotal / count;

  return Array.from({ length: count }, (_, i) => {
    const binStart = i * binMs;
    const binEnd = (i + 1) * binMs;
    let micMs = 0;
    let sysMs = 0;
    let textLen = 0;
    let firstStart = 0;

    for (const turn of turns) {
      if (turn.end_ms <= binStart || turn.start_ms >= binEnd) continue;
      const overlap = Math.max(
        0,
        Math.min(turn.end_ms, binEnd) - Math.max(turn.start_ms, binStart),
      );
      if (overlap <= 0) continue;
      if (turnSpeaker(turn) === "you") {
        micMs += overlap;
      } else {
        sysMs += overlap;
      }
      textLen += turn.text.length;
      if (firstStart === 0) firstStart = turn.start_ms;
    }

    const jitter = hashBarUnit(seed, i);
    if (micMs === 0 && sysMs === 0) {
      return {
        height: Math.round(16 + jitter * 8),
        speaker: "neutral",
      };
    }

    const density = Math.min(1, (micMs + sysMs) / Math.max(1, binMs));
    const densityBoost = Math.min(20, Math.round(textLen / 12));
    const cadence = 0.5 + 0.5 * Math.sin(i * 0.85 + firstStart * 0.001);
    return {
      height: Math.min(
        96,
        Math.round(36 + density * 24 + jitter * 18 + cadence * 12 + densityBoost),
      ),
      speaker: micMs >= sysMs ? "you" : "other",
    };
  });
}

export function createSilentWavBlobUrl(durationSec = 2): string | null {
  if (typeof URL === "undefined" || typeof URL.createObjectURL !== "function") {
    return null;
  }
  const sampleRate = 8000;
  const numSamples = sampleRate * durationSec;
  const byteLength = 44 + numSamples * 2;
  const buf = new ArrayBuffer(byteLength);
  const view = new DataView(buf);
  const writeStr = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i += 1) {
      view.setUint8(offset + i, s.charCodeAt(i));
    }
  };
  writeStr(0, "RIFF");
  view.setUint32(4, byteLength - 8, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, numSamples * 2, true);
  return URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
}

export function TrackEqualizer({
  live,
  muted,
}: {
  live: boolean;
  muted: boolean;
}) {
  return (
    <span
      className={`audio-eq${live ? " is-live" : ""}${muted ? " is-muted" : ""}`}
      aria-hidden="true"
    >
      <span />
      <span />
      <span />
    </span>
  );
}

