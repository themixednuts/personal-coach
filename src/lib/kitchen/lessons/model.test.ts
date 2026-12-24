import { describe, expect, it } from 'vite-plus/test';
import {
	pieceBrown,
	potFoods,
	readClaw,
	readDice,
	readEven,
	readOil,
	readPot,
	readPrep,
	readSear,
	readWater,
	sear,
	type SearHeat
} from './model.js';

const slider = Array.from({ length: 101 }, (_, i) => i / 100);
/** What a slider passes through from one end to the other. */
const along = (read: (at: number) => { id: string }) => [
	...new Set(slider.map((at) => read(at).id))
];

describe('lesson words follow the picture', () => {
	it('says to turn the meat only once it lets go of the pan, and before it burns', () => {
		for (const heat of ['low', 'medium', 'high'] satisfies SearHeat[])
			for (const time of slider) {
				const { tone } = readSear(heat, time);
				if (tone === 'right') expect(sear(heat, time).grips).toBe(false);
				if (sear(heat, time).grips) expect(tone).toBe('early');
			}
		expect(along((t) => readSear('medium', t))).toEqual(['pale', 'patchy', 'golden', 'burnt']);
	});

	it('never browns meat on low heat', () => {
		expect(along((t) => readSear('low', t))).toEqual(['pale', 'steams']);
	});

	it('passes every stage in order, whichever slider it is', () => {
		expect(along(readOil)).toEqual(['still', 'loose', 'shimmer', 'smoke']);
		expect(along(readPrep)).toEqual(['root', 'trim', 'halve', 'open', 'peel', 'flat']);
		expect(along(readClaw)).toEqual(['flat', 'half', 'claw']);
		expect(along(readDice)).toEqual(['start', 'lengthwise', 'crosswise', 'done']);
		expect(along(readEven)).toEqual(['raw', 'apart', 'even']);
		expect(along((b) => readWater(b, false))).toEqual(['steam', 'simmer', 'boil']);
	});

	it('cooks harder under a lid at the same burner, and spits at the top', () => {
		expect(readWater(0.45, false).id).toBe('simmer');
		expect(readWater(0.45, true).id).toBe('boil');
		expect(readWater(1, true).id).toBe('spits');
	});

	it('has one right amount of bubbling for each food', () => {
		const right = potFoods.map((food) =>
			[0.2, 0.5, 0.9].filter((heat) => readPot(food, heat).tone === 'right')
		);
		expect(right).toEqual([[0.5], [0.9], [0.2]]);
	});

	it('shows even dice golden while mixed sizes are burnt and undercooked', () => {
		expect(pieceBrown(1, 12)).toBeCloseTo(0.52);
		expect(pieceBrown(1, 5)).toBe(1);
		expect(pieceBrown(1, 28)).toBeLessThan(0.12);
	});
});
