import { json } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { micState } from '#lib/server/voice.js';
import type { RequestHandler } from './$types.js';

/** The mic's state and its honest reason, re-checked when the mic is shown and pressed. */
export const GET: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.map(micState, (state) =>
			json(state, { headers: { 'cache-control': 'private, no-store' } })
		)
	);
