/** Week's days gone by: everything is on the day it started, in the coach's time zone. */
import { afterEach, beforeEach, expect, test, vi } from 'vite-plus/test';
import week from '../../../crates/coach-server/tests/fixtures/contracts/schedule-week.json';
import goals from '../../../crates/coach-server/tests/fixtures/contracts/goals.json';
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
		startedAt: `${first}T23:40:00.000-06:00`,
		endedAt: `${second}T00:10:00.000-06:00`,
		activeKcal: null,
		avgBpm: null,
		maxBpm: null,
		distanceM: null,
		sourceName: null,
		sessionId: null
	};
	const coach = async (input: RequestInfo | URL, init?: RequestInit) => {
		const path = new URL(new Request(input, init).url).pathname;
		const date = path.split('/').at(-1);
		if (path.includes('week')) return Response.json({ ...week, today: plusDays(second, 1) });
		if (path.includes('diary')) return Response.json({ ...diary, date });
		if (path.includes('goals')) return Response.json(goals);
		if (path.includes('weight')) return Response.json(weights);
		if (path.includes('health')) return Response.json({ workouts: [run], sessions: [] });
		return Response.json({
			date: first,
			setsLogged: 0,
			exercises: 0,
			active: null,
			openSession: null,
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

test("a workout done further east shows on its own day, also when that day hasn't begun here", async () => {
	const [first, second, third] = week.days.map((day) => day.date);
	const done = {
		id: 'tokyo',
		title: 'Upper',
		startedAt: `${second}T07:30:00.000+09:00`,
		finishedAt: `${second}T08:10:00.000+09:00`,
		pausedSec: 0,
		ofEveningBefore: false,
		sets: 12
	};
	const coach = async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = new URL(new Request(input, init).url);
		if (url.pathname.includes('week')) return Response.json({ ...week, today: first });
		const date = url.searchParams.get('date');
		return Response.json({
			date,
			setsLogged: 0,
			exercises: 0,
			active: null,
			openSession: null,
			finishedSessions: date === second ? [done] : []
		});
	};
	vi.stubGlobal('fetch', coach);
	const data = await load({
		depends: () => {},
		url: new URL('http://web.test/week'),
		request: new Request('http://web.test/week'),
		fetch: coach
	} as never);
	const { trained } = data as { trained: Record<string, { id: string }[]> };
	expect(trained[first]).toEqual([]);
	expect(trained[second]?.map((w) => w.id)).toEqual(['tokyo']);
	expect(trained[third]).toBeUndefined();
});

test('a workout that is still open is on the day it was done, with its sets so far', async () => {
	const [first, second] = week.days.map((day) => day.date);
	const open = {
		id: 'open',
		title: 'Lower body',
		startedAt: `${first}T15:32:00.000-06:00`,
		loggedAt: null,
		ofEveningBefore: false,
		sets: 7
	};
	const coach = async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = new URL(new Request(input, init).url);
		const path = url.pathname;
		if (path.includes('week')) return Response.json({ ...week, today: second });
		if (path.includes('diary')) return Response.json(diary);
		if (path.includes('goals')) return Response.json(goals);
		if (path.includes('weight')) return Response.json(weights);
		if (path.includes('health')) return Response.json({ workouts: [], sessions: [] });
		const date = url.searchParams.get('date');
		return Response.json({
			date,
			setsLogged: 7,
			exercises: 3,
			active: null,
			openSession: date === first ? open : null,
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
	const { logged, trained } = data as {
		logged: Record<string, { workouts: object[] } | null>;
		trained: Record<string, object[]>;
	};
	expect(logged[first]?.workouts).toEqual([open]);
	expect(trained[second]).toEqual([]);
});
