import { expect, it } from 'vite-plus/test';
import { workoutTimes, workoutWhen } from './when.js';

const overMidnight = {
	startedAt: '2026-12-02T23:40:00.000+09:00',
	finishedAt: '2026-12-03T00:20:00.000+09:00',
	pausedSec: 0
};

it('a workout over midnight is written once, on the day it started where it was done', () => {
	expect(workoutWhen(overMidnight)).toBe('Wed, Dec 2 · 23:40–00:20 · 40 min');
	expect(workoutTimes(overMidnight)).toBe('23:40–00:20');
	expect(workoutWhen({ ...overMidnight, pausedSec: 720 })).toBe(
		'Wed, Dec 2 · 23:40–00:20 · 28 min · 12 min paused'
	);
	// Logged on a later day: only the day is known.
	const later = { ...overMidnight, loggedAt: '2026-12-05T10:00:00.000Z' };
	expect([workoutTimes(later), workoutWhen(later)]).toEqual([null, 'Wed, Dec 2']);
});
