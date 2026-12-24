import { describe, expect, it } from 'vite-plus/test';
import { Phrases } from './phrases.js';

const rate = 16_000;

/** Plays seconds of sound at a loudness, as 128-sample frames, and collects phrase lengths. */
function room() {
	const heard: number[] = [];
	const phrases = new Phrases(rate, (frames) =>
		heard.push(frames.reduce((sum, frame) => sum + frame.length, 0) / rate)
	);
	let at = 0;
	const play = (seconds: number, loudness: number) => {
		for (let n = 0; n < (seconds * rate) / 128; n++)
			phrases.hear(
				Float32Array.from({ length: 128 }, () => Math.sin(at++ / 6) * loudness * Math.SQRT2)
			);
	};
	return { heard, play, phrases };
}

describe('short phrases', () => {
	it('come out one by one, with a little before them', () => {
		const { heard, play } = room();
		play(1, 0.001);
		play(0.6, 0.1);
		play(1, 0.001);
		play(0.8, 0.1);
		play(1, 0.001);
		expect(heard).toHaveLength(2);
		expect(heard[0]).toBeGreaterThan(0.6);
		expect(heard[0]).toBeLessThan(1.5);
	});

	it('are not a click, and not a conversation', () => {
		const { heard, play } = room();
		play(1, 0.001);
		play(0.08, 0.3);
		play(1, 0.001);
		play(10, 0.1);
		play(1, 0.001);
		expect(heard).toEqual([]);
	});

	it('are still heard over a fan that runs all the time', () => {
		const { heard, play } = room();
		play(12, 0.03);
		heard.length = 0;
		play(0.6, 0.25);
		play(1, 0.03);
		expect(heard).toHaveLength(1);
	});

	it('are forgotten while the page itself makes a sound', () => {
		const { heard, play, phrases } = room();
		play(1, 0.001);
		play(0.4, 0.1);
		phrases.forget();
		play(1, 0.001);
		expect(heard).toEqual([]);
	});
});
