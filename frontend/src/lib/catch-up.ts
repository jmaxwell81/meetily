// Pure helpers for the "Catch me up" feature (no React, no Tauri).
export const CATCH_UP_MIN_SECONDS = 5;
export const CATCH_UP_MAX_SECONDS = 3600;
export const CATCH_UP_STORAGE_KEY = 'meetily.catchUp.customSeconds';

export const CATCH_UP_PRESETS = [
  { label: 'Last 30 seconds', seconds: 30 },
  { label: 'Last 1 minute', seconds: 60 },
  { label: 'Last 2 minutes', seconds: 120 },
  { label: 'Last 5 minutes', seconds: 300 },
  { label: 'Last 10 minutes', seconds: 600 },
] as const;

export interface CatchUpSegment {
  start: number;
  end: number;
  text: string;
  speaker?: string; // "Me" / "Others" when the meeting was recorded with speaker separation
}

/** A whole number of seconds inside 5-3600, or null. */
export function clampWindowSeconds(value: unknown): number | null {
  const n = typeof value === 'string' ? Number(value.trim()) : Number(value);
  if (value === '' || value === null || !Number.isFinite(n)) return null;
  const whole = Math.round(n);
  return whole >= CATCH_UP_MIN_SECONDS && whole <= CATCH_UP_MAX_SECONDS ? whole : null;
}

/** "90", "1:30" or "1:02:03" to seconds; null when it is not a time. */
export function parseTimeInput(input: string): number | null {
  const parts = input.trim().split(':');
  if (parts.length > 3 || parts.some(p => !/^\d+(\.\d+)?$/.test(p))) return null;
  return parts.reduce((total, p) => total * 60 + Number(p), 0);
}

export function formatClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const mm = String(Math.floor(s / 60) % 60).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function describeWindow(seconds: number): string {
  if (seconds < 60) return `${seconds} seconds`;
  return seconds % 60 === 0 ? `${seconds / 60} min` : formatClock(seconds);
}

/** Live transcript rows that carry recording-relative times, as the Rust command expects. */
export function toCatchUpSegments(
  transcripts: Array<{ text: string; audio_start_time?: number; audio_end_time?: number; speaker?: string }>,
): CatchUpSegment[] {
  const out: CatchUpSegment[] = [];
  for (const t of transcripts) {
    if (typeof t.audio_start_time !== 'number' || !t.text?.trim()) continue;
    out.push({ start: t.audio_start_time, end: t.audio_end_time ?? t.audio_start_time, text: t.text, speaker: t.speaker });
  }
  return out;
}

export function readSavedWindow(storage: Pick<Storage, 'getItem'> | undefined): number | null {
  try {
    return clampWindowSeconds(storage?.getItem(CATCH_UP_STORAGE_KEY) ?? '');
  } catch {
    return null;
  }
}

export function saveWindow(storage: Pick<Storage, 'setItem'> | undefined, seconds: number): void {
  try {
    storage?.setItem(CATCH_UP_STORAGE_KEY, String(seconds));
  } catch {
    /* private mode / blocked storage: the value just is not remembered */
  }
}
