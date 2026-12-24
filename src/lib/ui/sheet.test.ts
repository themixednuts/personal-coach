import { goto } from '$app/navigation';
import { page } from '$app/state';
import { beforeEach, expect, test, vi } from 'vite-plus/test';
import {
	chooseInSheet,
	closeSheet,
	isOpen,
	openSheet,
	sheetAbout,
	showSent
} from './sheet.svelte.js';

/** A browser with a history: `goto` adds or replaces a step, `history.back()` goes one back. */
const browser = vi.hoisted(() => {
	const heard = new Set<{ run: () => void; once: boolean }>();
	const page = { state: {} as App.PageState, status: 200 };
	const it = {
		page,
		steps: [{ url: '/food', state: {} as App.PageState }],
		at: 0,
		listen: (_: string, run: () => void, how?: { once?: boolean }) =>
			void heard.add({ run, once: !!how?.once }),
		back() {
			it.at--;
			for (const one of heard) {
				if (one.once) heard.delete(one);
				one.run();
			}
			// The router hears of it first, and is done a moment later.
			page.state = it.steps[it.at].state;
		}
	};
	vi.stubGlobal('addEventListener', it.listen);
	vi.stubGlobal('history', { back: () => queueMicrotask(it.back) });
	vi.stubGlobal('location', {
		get href() {
			return `http://coach.test${it.steps[it.at].url}`;
		},
		get pathname() {
			return new URL(location.href).pathname;
		},
		get search() {
			return new URL(location.href).search;
		}
	});
	return it;
});
vi.mock('$app/env', () => ({ browser: true }));
vi.mock('$app/forms', () => ({ applyAction: vi.fn() }));
vi.mock('$app/state', () => ({ page: browser.page, navigating: { complete: null } }));
vi.mock('$app/navigation', () => ({
	invalidate: vi.fn(),
	refreshAll: vi.fn(),
	goto: vi.fn(async (url: string, { replace = false, state = {} } = {}) => {
		if (!replace) browser.at++;
		browser.steps.splice(browser.at, Infinity, { url, state });
		browser.page.state = state;
	})
}));

const settled = () => new Promise((done) => setTimeout(done, 5));

beforeEach(() => {
	browser.steps = [{ url: '/food', state: {} }];
	browser.at = 0;
	page.state = {};
	vi.mocked(goto).mockClear();
});

test('a sheet is one step that a reload keeps, and closing it takes the step back', async () => {
	await openSheet('category', 'groceries');
	expect(isOpen('category')).toBe(true);
	expect(sheetAbout('category')).toBe('groceries');
	expect(goto).toHaveBeenCalledWith('/food', expect.objectContaining({ persistState: true }));
	expect(browser.steps).toHaveLength(2);
	await closeSheet();
	expect(isOpen('category')).toBe(false);
	expect(browser.at).toBe(0);
});

test('a reload the server answers with the sheet open: Back closes it all the same', async () => {
	await openSheet('receipt');
	showSent('receipt');
	await openSheet('receipt');
	expect(browser.steps).toHaveLength(2);
	browser.back();
	expect(isOpen('receipt')).toBe(false);
});

test('quick taps, and one sheet opened from another, never pile up steps', async () => {
	await Promise.all([openSheet('actions'), openSheet('actions'), openSheet('actions')]);
	expect(browser.steps).toHaveLength(2);
	await openSheet('picker');
	expect(browser.steps).toHaveLength(2);
	expect([isOpen('actions'), isOpen('picker')]).toEqual([false, true]);
	await Promise.all([closeSheet(), closeSheet()]);
	expect(browser.at).toBe(0);
});

test('a step under the sheet keeps its own state, like the step of a cook', async () => {
	page.state = browser.steps[0].state = { cookStep: 3 };
	await openSheet('ingredients');
	expect(page.state.cookStep).toBe(3);
	await closeSheet();
	expect(page.state).toEqual({ cookStep: 3 });
});

test('a filter chosen in a sheet stays chosen once the sheet is closed', async () => {
	await openSheet('filters');
	await chooseInSheet('/food?quick=30');
	expect(isOpen('filters')).toBe(true);
	await closeSheet();
	await settled();
	expect(browser.steps[browser.at].url).toBe('/food?quick=30');
	expect(browser.at).toBe(0);
	expect(isOpen('filters')).toBe(false);
});
