import { invalidate, refreshAll } from '$app/navigation';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import { connection, refreshQuietly, tookStep } from './connection.svelte.js';

vi.mock('$app/navigation', () => ({ invalidate: vi.fn(), refreshAll: vi.fn() }));

const answers = (fetch: () => Promise<Response>) => vi.stubGlobal('fetch', vi.fn(fetch));

describe('a screen that refreshes itself', () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		vi.clearAllMocks();
	});

	it('leaves the page alone when nothing answers, and says the connection is lost', async () => {
		answers(() => Promise.reject(new TypeError('Failed to fetch')));
		expect(await refreshQuietly('coach:agenda')).toBe(false);
		answers(async () => new Response(null, { status: 503 }));
		expect(await refreshQuietly('all')).toBe(false);
		expect(connection.lost).toBe(true);
		expect(invalidate).not.toHaveBeenCalled();
		expect(refreshAll).not.toHaveBeenCalled();
	});

	it('refreshes what was asked once there is an answer, and leaves an open sheet open', async () => {
		answers(async () => new Response(null, { status: 204 }));
		expect(await refreshQuietly('coach:career', 'coach:agenda')).toBe(true);
		expect(vi.mocked(invalidate).mock.calls).toEqual([
			['coach:career', true],
			['coach:agenda', true]
		]);
		expect(connection.lost).toBe(false);
	});

	it('asks again when a sheet is opened or closed meanwhile: the router drops the first answer', async () => {
		answers(async () => new Response(null, { status: 204 }));
		vi.mocked(invalidate).mockImplementationOnce(async () => void tookStep());
		expect(await refreshQuietly('coach:career')).toBe(true);
		expect(invalidate).toHaveBeenCalledTimes(2);
	});
});
