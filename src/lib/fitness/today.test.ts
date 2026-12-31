import { expect, test } from 'vite-plus/test';
import { workoutsNow } from './today.js';

const session = (startedAt: string, sets: number, ofEveningBefore: boolean) => ({
	startedAt,
	finishedAt: startedAt,
	ofEveningBefore,
	sets
});

test('a workout after midnight counts until the owner sleeps, and leaves the new day open', () => {
	const late = session('2026-12-22T00:40:00.000-06:00', 9, true);
	const summary = { setsLogged: 11, finishedSessions: [late] };
	expect(workoutsNow(summary, true)).toEqual({ finished: [late], sets: 9 });
	// Two sets were logged on their own that day.
	expect(workoutsNow(summary, false)).toEqual({ finished: [], sets: 2 });
	const noon = session('2026-12-22T15:00:00.000-06:00', 12, false);
	const both = { setsLogged: 21, finishedSessions: [late, noon] };
	expect(workoutsNow(both, false)).toEqual({ finished: [noon], sets: 12 });
});
