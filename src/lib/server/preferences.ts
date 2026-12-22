import type { Cookies, RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import { apiTabOrder, defaultTabOrder, parseTabOrder, type TabId } from '#lib/workspaces.js';
import { Preferences, type VoicePreferences } from './contracts/food.js';
import { whenAvailable } from './effect/errors.js';
import { exec, get } from './effect/http.js';
import { runLoad } from './effect/sveltekit.js';

/** v2 tab ids (today, train, food, money, career), cached so the first paint has the order. */
export const tabsCookie = 'coach-tabs';

function remember(cookies: Cookies, order: TabId[], secure: boolean) {
	cookies.set(tabsCookie, order.join(','), {
		path: '/',
		sameSite: 'lax',
		secure,
		httpOnly: false,
		maxAge: 31_536_000
	});
}

export const readPreferences = get('/v1/preferences', Preferences);

/** The saved tab order, or null when the server's list isn't a valid order. */
const savedOrder = Effect.map(readPreferences, (prefs) => {
	const order = parseTabOrder(prefs.tabOrder);
	return order ? { order, version: prefs.version } : null;
});

/**
 * The tab order for this request. The cookie lets the server render the right tabs with no
 * flash; the API is the source of truth and fills the cookie when it is missing. An unreachable
 * API falls back to the default order (the tabs still render).
 */
export async function tabOrder(
	event: Pick<RequestEvent, 'fetch' | 'request' | 'cookies' | 'url'>
): Promise<TabId[]> {
	const cached = parseTabOrder(event.cookies.get(tabsCookie));
	if (cached) return cached;
	const saved = await runLoad(event, whenAvailable(savedOrder));
	const order = saved?.order ?? defaultTabOrder;
	if (saved) remember(event.cookies, order, event.url.protocol === 'https:');
	return order;
}

/** Saves the order against a fresh version, retrying once on a version race (409). */
export const saveTabOrder = (order: TabId[]) => {
	const attempt = Effect.gen(function* () {
		const prefs = yield* readPreferences;
		yield* exec('PUT', '/v1/preferences', { tabOrder: apiTabOrder(order), version: prefs.version });
	});
	return attempt.pipe(Effect.catchTag('CoachConflictError', () => attempt));
};

/** Remembers a saved order in this browser's cookie. */
export const rememberTabOrder = (cookies: Cookies, url: URL, order: TabId[]) =>
	remember(cookies, order, url.protocol === 'https:');

export type Staples = { pantryStaples: string[]; version: number };

/** Pantry staples (water, salt, …): lines matching them are left out of recipe coverage. */
export const readStaples = Effect.map(readPreferences, (prefs): Staples => ({
	pantryStaples: [...prefs.pantryStaples],
	version: prefs.version
}));

/** Saves the staples against the version the person saw; a stale version gets 409. */
export const saveStaples = (pantryStaples: string[], version: number) =>
	exec('PUT', '/v1/preferences', { pantryStaples, version });

export type VoiceChange = { -readonly [K in keyof VoicePreferences]?: VoicePreferences[K] };

/**
 * Saves part of the voice block (on/off, model, language) against the version the owner saw;
 * a stale version gets 409. Never changes Hex's own settings and never downloads anything.
 */
export const saveVoice = (voice: VoiceChange, version: number) =>
	exec('PUT', '/v1/preferences', { voice, version });
