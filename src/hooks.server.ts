import type { Handle } from '@sveltejs/kit/hooks';
import { privateNoStore } from '#lib/server/http/cache-policy.js';
import { appearanceCookie, parseAppearance } from '#lib/server/theme.js';

/** Read by dates.ts in the browser, so days and times say the same there as in the first paint. */
const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;

export const handle: Handle = async ({ event, resolve }) => {
	const appearance = parseAppearance(event.cookies.get(appearanceCookie));
	const chosen = appearance !== 'system';
	return privateNoStore(
		await resolve(event, {
			transformPageChunk: ({ html }) => {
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
	);
};
