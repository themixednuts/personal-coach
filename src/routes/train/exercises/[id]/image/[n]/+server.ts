import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { cachedImage, relay } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

/** Exercise photos are cached by the API; the browser never talks to it directly. */
export const GET: RequestHandler = (event) => {
	const { params, request } = event;
	if (!/^[a-z0-9_-]{1,120}$/i.test(params.id) || !/^\d{1,2}$/.test(params.n))
		error(404, 'Image not found.');
	return runEndpoint(
		event,
		Effect.map(
			cachedImage(
				`/v1/fitness/exercises/${encodeURIComponent(params.id)}/image/${params.n}`,
				request.headers
			),
			relay
		)
	);
};
