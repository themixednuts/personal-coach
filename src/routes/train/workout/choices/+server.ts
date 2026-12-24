import { json } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { sessionChoices } from '#lib/server/plan.js';
import type { RequestHandler } from './$types.js';

/** What the Add and Swap sheets of a workout offer while typing. */
export const GET: RequestHandler = (event) => {
	const { searchParams } = event.url;
	return runEndpoint(
		event,
		Effect.map(
			sessionChoices(searchParams.get('session') ?? '', {
				q: searchParams.get('q')?.trim(),
				instead: searchParams.get('instead') ?? undefined,
				otherGear: searchParams.has('otherGear')
			}),
			(found) => json(found, { headers: { 'cache-control': 'no-store' } })
		)
	);
};
