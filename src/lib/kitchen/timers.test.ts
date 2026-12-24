import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { clock, CookTimers, duration, stated, type TimerChange } from './timers.svelte.js';

describe('cook timers in words', () => {
	it('says a time the way a recipe does', () => {
		expect([30, 60, 90, 240, 3600, 4800].map(duration)).toEqual([
			'30 sec',
			'1 min',
			'1 min 30 sec',
			'4 min',
			'1 h',
			'1 h 20 min'
		]);
	});

	it('keeps both ends of a range', () => {
		const range = (seconds: number, maxSeconds: number) =>
			stated({ label: null, seconds, maxSeconds });
		expect(range(480, 600)).toBe('8–10 min');
		expect(range(30, 60)).toBe('30 sec to 1 min');
		expect(range(3000, 3600)).toBe('50 min to 1 h');
		expect(range(5400, 7200)).toBe('1 h 30 min to 2 h');
		expect(range(4200, 4800)).toBe('1 h 10 min to 1 h 20 min');
	});

	it('counts down in hours only when it has to', () => {
		expect([0, 9, 1499, 4800].map(clock)).toEqual(['0:00', '0:09', '24:59', '1:20:00']);
	});
});

describe('timers of a cook', () => {
	const start = Date.parse('2026-12-24T18:00:00Z');
	beforeEach(() => void vi.useFakeTimers({ now: start }));
	afterEach(() => void vi.useRealTimers());
	const cook = () => {
		const saved: TimerChange[] = [];
		const timers = new CookTimers([], (change) => saved.push(change));
		return { timers, saved };
	};
	const saved = (endsAt: string) => [
		{ id: 'rice', label: 'Rice', seconds: 600, endsAt, leftSeconds: null }
	];

	it('ring from when they are up until they are stopped', () => {
		const { timers } = cook();
		timers.start('Rice', 600);
		timers.start('Sauce', 900);
		expect(timers.ringsAt).toBe(start + 600_000);
		const stopClock = timers.tick()!;
		vi.advanceTimersByTime(599_000);
		expect(timers.ringing).toBe(false);
		vi.advanceTimersByTime(61_000);
		expect([timers.ringing, timers.up.map((t) => [t.name, t.over])]).toEqual([
			true,
			[['Rice', 60]]
		]);
		timers.stop(timers.up[0].id);
		expect([timers.ringing, timers.ringsAt]).toEqual([false, start + 900_000]);
		stopClock();
	});

	it('get another minute from now, and come back when stopped by mistake', () => {
		const { timers, saved: changes } = cook();
		timers.start('Rice', 60);
		const { id } = timers.all[0];
		vi.advanceTimersByTime(90_000);
		timers.extend(id, 60);
		expect(timers.all.map((t) => [t.id, t.ends])).toEqual([[id, start + 150_000]]);
		const back = timers.stop(id);
		expect(timers.all).toEqual([]);
		back();
		expect(timers.all.map((t) => [t.id, t.ends])).toEqual([[id, start + 150_000]]);
		expect(changes.map((c) => ('start' in c ? 'start' : 'stop'))).toEqual([
			'start',
			'start',
			'stop',
			'start'
		]);
	});

	it('are the same in another tab, which saves nothing itself', () => {
		const here = cook();
		const there = cook();
		here.timers.start('Rice', 600);
		there.timers.heard(here.saved[0]);
		there.timers.heard(here.saved[0]);
		expect(there.timers.all).toHaveLength(1);
		here.timers.stop(here.timers.all[0].id);
		there.timers.heard(here.saved[1]);
		expect([there.timers.all, there.saved]).toEqual([[], []]);
	});

	it('still ring after a reload, but not hours later', () => {
		expect(new CookTimers(saved('2026-12-24T17:55:00Z')).ringing).toBe(true);
		const old = new CookTimers(saved('2026-12-24T14:00:00Z'));
		expect([old.ringing, old.up.length]).toEqual([false, 1]);
	});
});
