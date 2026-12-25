/** Whose day it is: the zone cookie, and each request answered in its own zone. */
import { afterEach, beforeEach, expect, test, vi } from 'vite-plus/test';
import { Effect, Schema } from 'effect';
import { handle } from '../hooks.server.js';
import { isoDay } from './dates.js';
import { get } from './server/effect/http.js';
import { runLoad } from './server/effect/sveltekit.js';
import { today } from './server/nutrition.js';
import { placeOf, readZoneCookie, writeZoneCookie } from './zone.js';

vi.mock('$app/env/private', () => ({
	COACH_API_URL: 'http://coach.test',
	COACH_INTERNAL_TOKEN: ''
}));

type Call = { method: string; path: string; zone: string | null; body: string };
let calls: Call[] = [];
let answers = true;

beforeEach(() => {
	calls = [];
	answers = true;
	vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-03-02T05:30:00Z') });
	vi.stubGlobal('fetch', async (input: RequestInfo | URL, init?: RequestInit) => {
		const request = new Request(input, init);
		const { pathname } = new URL(request.url);
		calls.push({
			method: request.method,
			path: pathname,
			zone: request.headers.get('x-coach-zone'),
			body: await request.text()
		});
		// Answers come back at different times, as they do.
		await new Promise((done) => setTimeout(done, Math.random() * 15));
		if (!answers) return new Response('', { status: 400 });
		return Response.json({ zone: 'Asia/Tokyo' });
	});
});
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

const answer = Schema.Struct({ zone: Schema.String });

/** Asks for a page as a device with this cookie, and what the page would write. */
async function ask(cookie: string | undefined) {
	const kept: Record<string, string> = {};
	const request = new Request('http://web.test/');
	const seen: string[] = [];
	const response = await handle({
		event: {
			request,
			url: new URL(request.url),
			cookies: {
				get: (name: string) => (name === 'coach-zone' ? cookie : undefined),
				set: (name: string, value: string) => (kept[name] = value)
			}
		},
		resolve: async (
			event: { request: Request },
			options: { transformPageChunk: (chunk: { html: string }) => string }
		) => {
			seen.push(today());
			await runLoad(
				event,
				Effect.gen(function* () {
					yield* get('/v1/one', answer);
					seen.push(today());
					yield* Effect.all([get('/v1/two', answer), get('/v1/three', answer)], {
						concurrency: 'unbounded'
					});
					yield* Effect.sleep(5);
					seen.push(today());
				})
			);
			seen.push(isoDay(Date.now()));
			return new Response(options.transformPageChunk({ html: '<html lang="en">' }));
		}
	} as never);
	return { days: [...new Set(seen)], html: await response.text(), kept: kept['coach-zone'] };
}

test('the cookie keeps a zone and whether the server knows it', () => {
	for (const mark of ['new', 'moved', null] as const)
		expect(readZoneCookie(writeZoneCookie({ zone: 'Europe/Lisbon', mark }))).toEqual({
			zone: 'Europe/Lisbon',
			mark
		});
	expect(readZoneCookie('Etc/GMT+3')?.zone).toBe('Etc/GMT+3');
	for (const bad of [undefined, '', 'Mars/Base', '"><script>', 'moved:'])
		expect(readZoneCookie(bad)).toBeNull();
	expect(placeOf('America/Argentina/Buenos_Aires')).toBe('Buenos Aires');
});

test('two devices ask at the same time, and each has its own day throughout', async () => {
	const asked = Array.from({ length: 24 }, (_, i) =>
		i % 2 ? ask('America/Chicago') : ask('Europe/Lisbon')
	);
	for (const [i, page] of (await Promise.all(asked)).entries()) {
		expect(page.days).toEqual([i % 2 ? '2027-03-01' : '2027-03-02']);
		expect(page.html).toContain(`data-zone="${i % 2 ? 'America/Chicago' : 'Europe/Lisbon'}"`);
		expect(page.kept).toBeUndefined();
	}
	expect(new Set(calls.map((call) => call.zone))).toEqual(
		new Set(['America/Chicago', 'Europe/Lisbon'])
	);
	expect(calls.filter((call) => call.path === '/v1/time-zone')).toEqual([]);
});

test('a device that moved says so once; a new one only keeps its zone', async () => {
	const moved = await ask('moved:Europe/Lisbon');
	expect(moved.kept).toBe('Europe/Lisbon');
	expect(calls.filter((call) => call.path === '/v1/time-zone')).toEqual([
		expect.objectContaining({ method: 'PUT', body: '{"zone":"Europe/Lisbon"}' })
	]);
	calls = [];
	expect((await ask('new:America/Chicago')).kept).toBe('America/Chicago');
	expect(calls.filter((call) => call.path === '/v1/time-zone')).toEqual([]);
});

test('until the coach has heard of a move, the device keeps saying it', async () => {
	answers = false;
	const event = ask('moved:Europe/Lisbon').catch(() => null);
	await event;
	expect(calls[0]).toMatchObject({ method: 'PUT', path: '/v1/time-zone' });
	answers = true;
	expect((await ask('moved:Europe/Lisbon')).kept).toBe('Europe/Lisbon');
});

test('a device without JavaScript has the day where the owner was last', async () => {
	const page = await ask(undefined);
	expect(page.html).toContain('data-zone="Asia/Tokyo"');
	expect(page.days).toEqual(['2027-03-02']);
	expect(page.kept).toBeUndefined();
	expect(calls.at(-1)?.zone).toBe('Asia/Tokyo');
});
