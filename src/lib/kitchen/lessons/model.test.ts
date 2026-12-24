import { describe, expect, it } from 'vite-plus/test';
import {
	cubeSizes,
	degrees,
	dial,
	jobs,
	meats,
	pieceBrown,
	potFoods,
	readClaw,
	readCut,
	readDegrees,
	readDice,
	readEven,
	readFlat,
	readJob,
	readOil,
	readOnion,
	readPot,
	readPrep,
	readSear,
	readSpot,
	readWater,
	safe,
	sear,
	spot,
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

	it('cooks harder under a lid at the same burner, and says so at the top', () => {
		expect(readWater(0.45, false).id).toBe('simmer');
		expect(readWater(0.45, true).id).toBe('boil');
		expect(readWater(1, true).id).toBe('hard');
	});

	it('knows how much bubbling each food can take', () => {
		const right = potFoods.map((food) =>
			[0.2, 0.5, 0.9].filter((heat) => readPot(food, heat).tone === 'right')
		);
		expect(right).toEqual([[0.5], [0.5, 0.9], [0.2, 0.5]]);
	});

	it('softens on low, browns on medium and burns on high', () => {
		expect(along((t) => readOnion('low', t))).toEqual(['raw', 'softening', 'soft']);
		expect(along((t) => readOnion('medium', t))).toEqual(['raw', 'softening', 'clear', 'golden']);
		expect(along((t) => readOnion('high', t))).toEqual(['raw', 'edges', 'burnt']);
	});

	it('has one stretch of the dial that is right for each job', () => {
		for (const job of jobs) {
			const [from, to] = dial[job];
			for (const at of slider)
				expect(readJob(job, at).tone === 'right').toBe(at >= from && at <= to);
			for (const at of slider) expect(readJob(job, at).title).not.toBe('');
		}
	});

	it('cuts slices, then sticks, then cubes', () => {
		expect(along(readFlat)).toEqual(['rolls', 'trim', 'roll', 'steady']);
		for (const size of cubeSizes)
			expect(along((at) => readCut(size, at))).toEqual([
				'block',
				'slices',
				'stack',
				`sticks-${size}`,
				`cubes-${size}`
			]);
	});

	it('never calls meat safe below its minimum, whatever it looks like', () => {
		for (const meat of meats)
			for (const f of slider.map(degrees))
				expect(readDegrees(meat, f).tone === 'right').toBe(f >= safe[meat].f);
		expect([safe.poultry, safe.ground, safe.whole]).toEqual([
			{ f: 165, c: 74 },
			{ f: 160, c: 71 },
			{ f: 145, c: 63 }
		]);
	});

	it('reads the thermometer only in the thickest part', () => {
		for (const meat of meats)
			for (const at of slider)
				expect(readSpot(meat, at).tone === 'right').toBe(
					at >= spot[meat][0] && at <= spot[meat][1]
				);
	});

	it('shows even dice golden while mixed sizes are burnt and undercooked', () => {
		expect(pieceBrown(1, 12)).toBeCloseTo(0.52);
		expect(pieceBrown(1, 5)).toBe(1);
		expect(pieceBrown(1, 28)).toBeLessThan(0.12);
	});
});
