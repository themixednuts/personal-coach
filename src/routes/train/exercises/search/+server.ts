import { json } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { listExercises } from '#lib/server/plan.js';
import type { RequestHandler } from './$types.js';

/** Library search for the Add exercise and Swap sheets inside an active workout. */
export const GET: RequestHandler = (event) => {
	const query = new URLSearchParams();
	for (const key of ['q', 'muscle', 'equipment']) {
		const value = event.url.searchParams.get(key);
		if (value) query.set(key, value);
	}
	query.set('limit', '30');
	return runEndpoint(
		event,
		Effect.map(listExercises(query), (list) =>
			json(list.items, { headers: { 'cache-control': 'private, max-age=60' } })
		)
	);
};
