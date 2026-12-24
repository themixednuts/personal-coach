import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import { awake, keepAwake } from './awake.svelte.js';

const settle = () => new Promise((resolve) => setTimeout(resolve));

function screen(request?: () => Promise<EventTarget>) {
	const document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
	vi.stubGlobal('document', document);
	vi.stubGlobal('navigator', request ? { wakeLock: { request } } : {});
	return {
		see(visible: boolean) {
			document.visibilityState = visible ? 'visible' : 'hidden';
			document.dispatchEvent(new Event('visibilitychange'));
		}
	};
}
const lock = () => {
	const target = new EventTarget();
	return Object.assign(target, {
		release: vi.fn(async () => void target.dispatchEvent(new Event('release')))
	});
};

describe('a screen that stays on', () => {
	afterEach(() => vi.unstubAllGlobals());

	it('is asked for once by all who need it, and let go after the last', async () => {
		const held = lock();
		const request = vi.fn(async () => held);
		screen(request);
		const [first, second] = [keepAwake(), keepAwake()];
		await settle();
		expect([request.mock.calls.length, awake.state]).toEqual([1, 'on']);
		first();
		expect(held.release).not.toHaveBeenCalled();
		second();
		expect([held.release.mock.calls.length, awake.state]).toEqual([1, 'off']);
	});

	it('is asked for again when the page is back', async () => {
		const locks = [lock(), lock()];
		const request = vi.fn(async () => locks[request.mock.calls.length - 1]);
		const { see } = screen(request);
		const done = keepAwake();
		await settle();
		see(false);
		await locks[0].release();
		expect(awake.state).toBe('on');
		see(true);
		await settle();
		expect([request.mock.calls.length, awake.state]).toEqual([2, 'on']);
		done();
	});

	it('says when it can’t be had, or was taken away', async () => {
		screen();
		let done = keepAwake();
		expect(awake.state).toBe('unsupported');
		done();
		screen(() => Promise.reject(new Error('NotAllowedError')));
		done = keepAwake();
		await settle();
		expect(awake.state).toBe('refused');
		done();
		const held = lock();
		screen(async () => held);
		done = keepAwake();
		await settle();
		await held.release();
		expect(awake.state).toBe('refused');
		done();
	});
});
