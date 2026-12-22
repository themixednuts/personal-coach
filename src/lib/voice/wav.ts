/**
 * 16-bit PCM WAV, mono (tech-design-voice §1.1): Hex accepts only PCM WAV, so the browser
 * encodes it directly. Pure, so it is unit-tested.
 */
export const VOICE_RATE = 16_000;
/** A clip is at most 30 s (auto-stop), and anything under 0.3 s is discarded ("Didn't catch that"). */
export const MAX_SECONDS = 30;
export const MIN_SECONDS = 0.3;
/** Uploads are at most 1 MiB (30 s × 32 kB/s ≈ 960 kB). */
export const MAX_BYTES = 1024 * 1024;

export function encodeWav(samples: Float32Array, sampleRate = VOICE_RATE): ArrayBuffer {
	const bytes = samples.length * 2;
	const buffer = new ArrayBuffer(44 + bytes);
	const view = new DataView(buffer);
	const ascii = (offset: number, text: string) => {
		for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
	};
	ascii(0, 'RIFF');
	view.setUint32(4, 36 + bytes, true);
	ascii(8, 'WAVE');
	ascii(12, 'fmt ');
	view.setUint32(16, 16, true); // fmt chunk size
	view.setUint16(20, 1, true); // PCM
	view.setUint16(22, 1, true); // mono
	view.setUint32(24, sampleRate, true);
	view.setUint32(28, sampleRate * 2, true); // byte rate
	view.setUint16(32, 2, true); // block align
	view.setUint16(34, 16, true); // bits per sample
	ascii(36, 'data');
	view.setUint32(40, bytes, true);
	for (let i = 0; i < samples.length; i++) {
		const s = Math.max(-1, Math.min(1, samples[i]));
		view.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
	}
	return buffer;
}

/** Whether a clip of this many samples is long enough to send. */
export const longEnough = (samples: number, sampleRate = VOICE_RATE) =>
	samples / sampleRate >= MIN_SECONDS;
