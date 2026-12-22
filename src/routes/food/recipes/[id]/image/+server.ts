import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { cachedImage, relay } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

/** Recipe photos are cached by the API; the browser never talks to it directly. */
export const GET: RequestHandler = (event) => {
	const { params, request } = event;
	if (!/^[a-z0-9_-]{1,120}$/i.test(params.id)) error(404, 'Image not found.');
	return runEndpoint(
		event,
		Effect.map(
			cachedImage(`/v1/recipes/${encodeURIComponent(params.id)}/image`, request.headers),
			relay
		)
	);
};
