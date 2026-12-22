/**
 * Keyframe cues on a 3D clip, from the exercise catalog. Timestamps and words come from the
 * catalog only; the UI never invents or reorders them.
 */
export type ClipCue = { atMs: number; label: string; cue: string };

/** Cues in clip order, dropping malformed entries. */
export const validCues = (cues: readonly ClipCue[] | undefined) =>
	(cues ?? [])
		.filter((c) => Number.isFinite(c.atMs) && c.atMs >= 0 && c.label && c.cue)
		.toSorted((a, b) => a.atMs - b.atMs);

/** `0:02.6` style stamp (minutes, seconds, tenths). */
export const stamp = (ms: number) => {
	const tenths = Math.floor(ms / 100);
	const s = Math.floor(tenths / 10);
	return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}.${tenths % 10}`;
};

/** A media-fragment link that opens the clip at the cue (works without JavaScript). */
export const fragmentHref = (src: string, ms: number) => `${src}#t=${ms / 1000}`;

/** The cue whose time has been reached at `ms`, or the first one before playback starts. */
export const cueAt = (cues: readonly ClipCue[], ms: number) => {
	let index = 0;
	for (let i = 0; i < cues.length; i++) if (cues[i].atMs <= ms) index = i;
	return index;
};
