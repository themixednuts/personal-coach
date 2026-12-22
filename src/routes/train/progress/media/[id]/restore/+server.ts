import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { noContent, restoreMedia } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

export const POST: RequestHandler = (event) =>
	runEndpoint(event, noContent(restoreMedia(event.params.id)));
