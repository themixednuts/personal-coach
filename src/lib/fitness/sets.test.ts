import { describe, expect, it } from 'vite-plus/test';
import { lastTime, longAgo, setLabels, setText, workingSets, type SetNumbers } from './sets.js';

const set = (over: Partial<SetNumbers>): SetNumbers => ({
	kind: 'work',
	side: null,
	reps: 8,
	durationSec: null,
	loadLb: null,
	loadKg: null,
	loadMode: null,
	...over
});
const [W, B, L, R] = [
	set({ kind: 'warmup' }),
	set({}),
	set({ side: 'left' }),
	set({ side: 'right' })
];

describe('sets', () => {
	it('numbers working sets, pairs the sides and leaves warm-ups out', () => {
		expect(setLabels([W, B, L, R, R, L, B])).toEqual(['W', '1', '2L', '2R', '3R', '3L', '4']);
		expect(setLabels([L, L, R, R])).toEqual(['1L', '2L', '1R', '2R']);
		expect(workingSets([W, B, L, R, R, L, B])).toBe(4);
		expect(workingSets([L, L, R])).toBe(2);
	});

	it('matches last time by kind and side', () => {
		const warm = set({ kind: 'warmup', reps: 12 });
		const first = set({ reps: 9 });
		const second = set({ reps: 7 });
		expect(lastTime([B, B, B], [warm, first, second])).toEqual([first, second, undefined]);
		expect(lastTime([W, B], [first])).toEqual([undefined, first]);
		// Both sides at once last time, one at a time now.
		expect(lastTime([L, R, L, R], [first, second])).toEqual([first, first, second, second]);
	});

	it('writes loads as typed', () => {
		expect(setText(set({ loadLb: 49.6, loadKg: 22.5 }), 'kg')).toBe('8 × 22.5 kg');
		expect(setText(set({ loadLb: 95 }), 'lb')).toBe('8 × 95 lb');
		expect(setText(set({ loadLb: 10, loadMode: 'added' }), 'lb')).toBe('8 × +10 lb');
		expect(setText(set({ loadLb: 20, loadMode: 'assisted' }), 'lb')).toBe('8 × −20 lb');
		expect(setText(set({ reps: null, durationSec: 30 }), 'lb')).toBe('30 s');
		expect(setText(set({ reps: 1 }), 'lb')).toBe('1 rep');
	});

	it('says how long ago only after a real gap', () => {
		const now = Date.parse('2026-12-23T12:00:00Z');
		expect(longAgo('2026-12-10T12:00:00Z', now)).toBeNull();
		expect(longAgo('2026-10-20T12:00:00Z', now)).toBe('Last done 9 weeks ago');
		expect(longAgo('2025-10-20T12:00:00Z', now)).toBe('Last done over a year ago');
		expect(longAgo(undefined, now)).toBeNull();
	});
});
