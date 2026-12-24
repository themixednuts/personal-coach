import { describe, expect, it } from 'vite-plus/test';
import { body, hinged, squatted, stick, touching, wallAt } from './body.js';
import { lift, lower, readBelly, readBreath, readLower, readReach } from './model.js';

const slider = Array.from({ length: 101 }, (_, i) => i / 100);
const along = (read: (at: number) => { id: string }) => [
	...new Set(slider.map((at) => read(at).id))
];
const at = [158, 218] as const;
const seat = (pose: Parameters<typeof body>[0]) => stick(body(pose)).touch.seat[0];

describe('the movement lessons', () => {
	it('passes every stage in order', () => {
		expect(along((t) => readReach('hips', t))).toEqual(['stand', 'back', 'wall']);
		expect(along((t) => readReach('knees', t))).toEqual(['stand', 'squat']);
		for (const flex of ['stiff', 'loose'] as const)
			expect(along((t) => readLower(flex, t))).toEqual([
				'tall',
				'down',
				`${flex}-depth`,
				`${flex}-round`
			]);
		expect(along((t) => readBelly('brace', t))).toEqual(['soft', 'sides', 'braced']);
		expect(along((t) => readBreath('breathe', t))).toEqual(['ready', 'in', 'out', 'top']);
	});

	it('reaches the wall by hinging and never by squatting', () => {
		expect(seat(hinged(at, 58)) - wallAt(at)).toBeLessThan(3);
		for (const t of slider) expect(seat(squatted(at, t)) - wallAt(at)).toBeGreaterThan(6);
	});

	it('keeps the stick on a flat back at any depth, and loses it once the back rounds', () => {
		for (const t of slider) expect(touching(body(hinged(at, 80 * t)))).toBe(true);
		expect(touching(body(lower('stiff', 1)))).toBe(false);
		// Only a rounded back is called too low.
		for (const t of slider)
			expect(readLower('stiff', t).tone === 'over').toBe(!touching(body(lower('stiff', t))));
	});

	it('lets a flexible body go lower before the back rounds', () => {
		const depth = (flex: 'stiff' | 'loose') =>
			slider.filter((t) => readLower(flex, t).tone !== 'over').length;
		expect(depth('loose')).toBeGreaterThan(depth('stiff'));
	});

	it('breathes in going down and out coming up', () => {
		for (const t of slider) {
			const { flow } = lift('breathe', t);
			if (readBreath('breathe', t).id === 'in') expect(flow).toBe(-1);
			if (readBreath('breathe', t).id === 'out') expect(flow).toBe(1);
			expect(readBreath('hold', t).tone).toBe('over');
		}
	});
});
