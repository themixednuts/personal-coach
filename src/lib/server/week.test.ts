/** Week's days gone by: everything is on the day it started, in the coach's time zone. */
import { afterEach, beforeEach, expect, test, vi } from 'vite-plus/test';
import week from '../../../crates/coach-server/tests/fixtures/contracts/schedule-week.json';
import diary from '../../../crates/coach-server/tests/fixtures/contracts/nutrition-diary.json';
import weights from '../../../crates/coach-server/tests/fixtures/contracts/body-weight-none.json';
import { plusDays } from '#lib/dates.js';
import { load } from '../../routes/week/+page.server.js';

vi.mock('$app/env/private', () => ({
	COACH_API_URL: 'http://coach.test',
	COACH_INTERNAL_TOKEN: ''
}));

beforeEach(() => vi.spyOn(console, 'error').mockImplementation(() => {}));
afterEach(() => {
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

test('a run over midnight is on the evening it began', async () => {
	const [first, second] = week.days.map((day) => day.date);
	const run = {
		id: 'run',
		activity: 'Running',
		startedAt: new Date(`${first}T23:40`).toISOString(),
		endedAt: new Date(`${second}T00:10`).toISOString(),
		activeKcal: null,
		avgBpm: null,
		distanceM: null,
		sourceName: null,
		sessionId: null
	};
	const coach = async (input: RequestInfo | URL, init?: RequestInit) => {
		const path = new URL(new Request(input, init).url).pathname;
		const date = path.split('/').at(-1);
		if (path.includes('week')) return Response.json({ ...week, today: plusDays(second, 1) });
		if (path.includes('diary')) return Response.json({ ...diary, date });
		if (path.includes('weight')) return Response.json(weights);
		if (path.includes('health')) return Response.json({ workouts: [run] });
		return Response.json({
			date: first,
			setsLogged: 0,
			exercises: 0,
			activeSessionId: null,
			finishedSessions: []
		});
	};
	vi.stubGlobal('fetch', coach);
	const data = await load({
		depends: () => {},
		url: new URL('http://web.test/week'),
		request: new Request('http://web.test/week'),
		fetch: coach
	} as never);
	const logged = (data as { logged: Record<string, { health: { id: string }[] } | null> }).logged;
	expect(logged[first]?.health.map((w) => w.id)).toEqual(['run']);
	expect(logged[second]?.health).toEqual([]);
});
