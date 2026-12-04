/**
 * Speaker labels for transcript segments. Meetily attributes speech by audio
 * source: microphone = "Me", system audio = "Others". Segments recorded before
 * the feature (or with it off) carry no label.
 */
export type Speaker = 'Me' | 'Others';

/** Normalise a stored label or an event `source` ("Audio" and anything else = unlabelled). */
export function toSpeaker(value: string | null | undefined): Speaker | undefined {
  return value === 'Me' || value === 'Others' ? value : undefined;
}

/** True for the first segment of a run from the same source (the badge is shown once per run). */
export function startsSpeakerRun(
  segments: ReadonlyArray<{ speaker?: string }>,
  index: number,
): boolean {
  const speaker = toSpeaker(segments[index]?.speaker);
  if (!speaker) return false;
  return index === 0 || toSpeaker(segments[index - 1]?.speaker) !== speaker;
}

/** Tailwind classes for the badge and the left rule of a speaker's text. */
export const SPEAKER_STYLES: Record<Speaker, { badge: string; rule: string }> = {
  Me: { badge: 'bg-blue-100 text-blue-800', rule: 'border-blue-300' },
  Others: { badge: 'bg-orange-100 text-orange-800', rule: 'border-orange-300' },
};

/** `[MM:SS]` clock text used by copy/export and the summary prompt. */
export function formatClock(seconds: number | undefined, fallback: string): string {
  if (seconds === undefined) return fallback;
  const total = Math.floor(seconds);
  const mm = Math.floor(total / 60).toString().padStart(2, '0');
  const ss = (total % 60).toString().padStart(2, '0');
  return `[${mm}:${ss}]`;
}

/** One export line: `[01:05] Me: text`, or `[01:05] text` when unlabelled. */
export function formatTranscriptLine(
  clock: string,
  speaker: string | null | undefined,
  text: string,
): string {
  const label = toSpeaker(speaker);
  return label ? `${clock} ${label}: ${text}` : `${clock} ${text}`;
}
