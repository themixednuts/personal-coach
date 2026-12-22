import type { Handle } from '@sveltejs/kit/hooks';
import { privateNoStore } from '#lib/server/http/cache-policy.js';
import { appearanceCookie, parseAppearance } from '#lib/server/theme.js';

export const handle: Handle = async ({ event, resolve }) => {
	const appearance = parseAppearance(event.cookies.get(appearanceCookie));
	if (appearance === 'system') return privateNoStore(await resolve(event));

	return privateNoStore(
		await resolve(event, {
			transformPageChunk: ({ html }) =>
				html
					.replace('<html lang="en">', `<html lang="en" data-appearance="${appearance}">`)
					.replace(
						'name="color-scheme" content="light dark"',
						`name="color-scheme" content="${appearance}"`
					)
		})
	);
};
