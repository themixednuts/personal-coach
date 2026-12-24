import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { get } from '#lib/server/effect/http.js';
import { Schema } from 'effect';
import type { RequestHandler } from './$types.js';

/** Whether the app and its coach service both answer: asked before a screen refreshes itself. */
export const GET: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.as(
			get('/v1/preferences', Schema.Unknown),
			new Response(null, { status: 204, headers: { 'cache-control': 'private, no-store' } })
		)
	);
