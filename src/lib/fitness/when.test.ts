import { expect, it } from 'vite-plus/test';
import { workoutTimes, workoutWhen } from './when.js';

const overMidnight = {
	startedAt: '2026-12-02T14:40:00.000Z',
	finishedAt: '2026-12-02T15:20:00.000Z',
	zone: 'Asia/Tokyo'
};

it('a workout over midnight is written once, on the day it started where it was done', () => {
	expect(workoutWhen(overMidnight)).toBe('Wed, Dec 2 · 23:40–00:20 · 40 min');
	expect(workoutTimes({ ...overMidnight, zone: 'America/Chicago' })).toBe('08:40–09:20');
});
