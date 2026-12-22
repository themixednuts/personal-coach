import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { relay, uploadMedia } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

export const POST: RequestHandler = (event) => {
	const { request } = event;
	if (!request.body)
		return new Response('Choose a file.', {
			status: 422,
			headers: { 'content-type': 'text/plain; charset=utf-8' }
		});
	return runEndpoint(event, Effect.map(uploadMedia(request.body, request.headers), relay));
};
