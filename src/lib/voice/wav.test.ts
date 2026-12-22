import { assert, describe, it } from '@effect/vitest';
import { encodeWav, longEnough, MAX_BYTES, MAX_SECONDS, VOICE_RATE } from './wav.js';

describe('WAV encoder (16 kHz mono PCM16)', () => {
	it('writes a correct 44-byte RIFF header and clamped samples', () => {
		const buffer = encodeWav(new Float32Array([0, 1, -1, 2]));
		const view = new DataView(buffer);
		const ascii = (offset: number) => String.fromCharCode(...new Uint8Array(buffer, offset, 4));
		assert.strictEqual(buffer.byteLength, 44 + 8);
		assert.strictEqual(ascii(0), 'RIFF');
		assert.strictEqual(ascii(8), 'WAVE');
		assert.strictEqual(view.getUint16(20, true), 1); // PCM
		assert.strictEqual(view.getUint16(22, true), 1); // mono
		assert.strictEqual(view.getUint32(24, true), VOICE_RATE);
		assert.strictEqual(view.getUint16(34, true), 16);
		assert.strictEqual(view.getUint32(40, true), 8);
		assert.deepStrictEqual(
			[
				view.getInt16(44, true),
				view.getInt16(46, true),
				view.getInt16(48, true),
				view.getInt16(50, true)
			],
			[0, 32767, -32768, 32767]
		);
	});

	it('a full 30 s clip fits the 1 MiB upload limit; under 0.3 s is discarded', () => {
		assert.isAtMost(44 + MAX_SECONDS * VOICE_RATE * 2, MAX_BYTES);
		assert.isFalse(longEnough(VOICE_RATE * 0.2));
		assert.isTrue(longEnough(VOICE_RATE * 0.3));
	});
});
