import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { readMediaFile, relay } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

export const GET: RequestHandler = (event) =>
	runEndpoint(event, Effect.map(readMediaFile(event.params.id, event.request.headers), relay));
