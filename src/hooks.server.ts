import type { RequestEvent } from '@sveltejs/kit';
import type { Handle } from '@sveltejs/kit/hooks';
import { Effect, Schema } from 'effect';
import { exec, get } from '#lib/server/effect/http.js';
import { runQuietly } from '#lib/server/effect/sveltekit.js';
import { privateNoStore } from '#lib/server/http/cache-policy.js';
import { appearanceCookie, parseAppearance } from '#lib/server/theme.js';
import { inZone } from '#lib/server/zone.js';
import { readZoneCookie, zoneCookie } from '#lib/zone.js';

const lastKnown = get('/v1/time-zone', Schema.Struct({ zone: Schema.NonEmptyString })).pipe(
	Effect.map(({ zone }) => zone)
);
/** This web server's own, when nobody can say. */
const own = Intl.DateTimeFormat().resolvedOptions().timeZone;

/**
 * The time zone to answer in: the one the device keeps in its cookie (ui/zone.svelte.ts). One
 * without JavaScript has none, and gets the zone where the owner was last. A device that moved is
 * where the owner is now, which the coach is told.
 */
async function zoneOf(event: RequestEvent): Promise<string> {
	const device = readZoneCookie(event.cookies.get(zoneCookie));
	if (!device) return (await runQuietly(event, lastKnown)) ?? own;
	const { zone, mark } = device;
	if (!mark) return zone;
	const move = Effect.as(exec('PUT', '/v1/time-zone', { zone }), true);
	// Until the coach knows, the mark stays and the next request says it again. Written by the
	// server, the cookie also outlives the week that Safari gives one from a script.
	if (mark === 'new' || (await runQuietly(event, move)))
		event.cookies.set(zoneCookie, zone, {
			path: '/',
			sameSite: 'lax',
			secure: event.url.protocol === 'https:',
			httpOnly: false,
			maxAge: 31_536_000
		});
	return zone;
}

export const handle: Handle = async ({ event, resolve }) => {
	const appearance = parseAppearance(event.cookies.get(appearanceCookie));
	const chosen = appearance !== 'system';
	const zone = await zoneOf(event);
	return inZone(zone, async () =>
		privateNoStore(
			await resolve(event, {
				transformPageChunk: ({ html }) => {
					// The browser starts in the zone of the first paint (dates.ts).
					const page = html.replace(
						'<html lang="en">',
						`<html lang="en" data-zone="${zone}"${chosen ? ` data-appearance="${appearance}"` : ''}>`
					);
					return chosen
						? page.replace(
								'name="color-scheme" content="light dark"',
								`name="color-scheme" content="${appearance}"`
							)
						: page;
				}
			})
		)
	);
};
