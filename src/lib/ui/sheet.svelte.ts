import { browser } from '$app/env';
import { applyAction } from '$app/forms';
import { goto } from '$app/navigation';
import { navigating, page } from '$app/state';
import { tookStep } from './connection.svelte.js';

declare global {
	namespace App {
		interface PageState {
			/** The sheet open at this step of the browser's history. */
			sheet?: {
				id: string;
				/** What it is about, where one sheet serves many things: a category, an exercise. */
				about?: string;
				/** This opening of it: what is typed is kept under it. */
				opened: string;
				/** The page chosen in it, which takes the place of the one underneath. */
				chose?: string;
			};
		}
	}
}

/**
 * The open sheet is a step of the browser's history: Back closes it and stays on the page, Forward
 * and a reload show it again. One is open at a time; opening another takes the first one's place.
 * `Sheet` does all of it for its own id and for every link to `#id`, so a screen only needs these
 * to open or close one from script.
 */

/** Open without a step of its own: the server sent the page with it open, before any script ran. */
const sent = $state<{ id: string | null }>({ id: null });
export const showSent = (id: string) => (sent.id = id);
export const leaveSent = () => (sent.id = null);

export const isOpen = (id: string) => sent.id === id || page.state.sheet?.id === id;
/** What the open sheet is about. */
export const sheetAbout = (id: string) =>
	page.state.sheet?.id === id ? page.state.sheet.about : undefined;
/** The name of this opening, to keep what is typed under. */
export const openingOf = (id: string) =>
	page.state.sheet?.id === id ? page.state.sheet.opened : `sent:${id}`;

/** One change at a time: a second tap must see what the first one did. */
let last: Promise<unknown> = Promise.resolve();
function inTurn(change: () => Promise<unknown>): Promise<void> {
	const done = last.then(change).then(() => {});
	last = done.catch(() => {});
	return done;
}

const setState = (state: App.PageState, replace: boolean) => {
	tookStep();
	return goto(location.pathname + location.search, {
		shallow: true,
		persistState: true,
		replace,
		state
	});
};

/** Arrived at `/page#sheet`: the page's own address comes first, so Back closes it and stays here. */
export const dropHash = () => inTurn(() => setState(page.state, true));

export const openSheet = (id: string, about?: string) =>
	inTurn(async () => {
		const open = page.state.sheet;
		if (open?.id === id && (about === undefined || open.about === about)) {
			// Sent open again by a reload, but it has its step: Back closes it.
			sent.id = null;
			return;
		}
		if (about === undefined && sent.id === id) return;
		sent.id = null;
		const sheet = { id, about, opened: Date.now().toString(36) };
		await setState({ ...page.state, sheet }, !!open);
	});

/** Done once the page is back at its own step: a refresh started before that is dropped. */
export const closeSheet = () =>
	inTurn(async () => {
		sent.id = null;
		if (!page.state.sheet) return;
		await new Promise<void>((resolve) => {
			// After the router has heard of it too.
			addEventListener('popstate', () => setTimeout(resolve), { once: true });
			// A copied or restored tab may have no step before this one.
			setTimeout(resolve, 1000);
			history.back();
		});
		// After a reload the router loads the page again for that step.
		await navigating.complete?.catch(() => {});
		if (page.state.sheet) await setState({ ...page.state, sheet: undefined }, true);
	});

/** Another page under the sheet, which stays open for the next choice. Closing it keeps that page. */
export const chooseInSheet = (href: string) =>
	goto(href, {
		replace: true,
		reset: false,
		persistState: true,
		state: page.state.sheet
			? { ...page.state, sheet: { ...page.state.sheet, chose: href } }
			: page.state
	});

/** A refused save that was then cancelled: its message goes with what was typed. */
export const dropRefusal = () =>
	applyAction({ type: 'failure', status: page.status, location: location.href, data: undefined });

if (browser)
	addEventListener('popstate', () => {
		// Still the step being left. Under it is the page from before the choice.
		const chose = page.state.sheet?.chose;
		if (!chose) return;
		const to = new URL(chose, location.href);
		if (to.pathname === location.pathname && to.search !== location.search)
			setTimeout(() => void goto(chose, { replace: true, reset: false }));
	});
