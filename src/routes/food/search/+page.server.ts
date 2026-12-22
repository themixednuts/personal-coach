import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { searchDishes } from '#lib/server/recipes.js';
import type { PageServerLoad } from './$types.js';

const pageSize = 20;

/** Search is the secondary path: it needs a query, and shows one bounded page at a time. */
export const load: PageServerLoad = async (event) => {
	const q = (event.url.searchParams.get('q') ?? '').trim().slice(0, 80);
	if (!q) return { q, results: null, total: 0, page: 1, pages: 0, pageSize };
	// Unavailable reads as `undefined` results: the page says search is unavailable.
	const all = await runLoad(event, whenAvailable(searchDishes(q)));
	if (!all) return { q, results: undefined, total: 0, page: 1, pages: 0, pageSize };
	const pages = Math.max(1, Math.ceil(all.length / pageSize));
	const page = Math.min(
		pages,
		Math.max(1, Math.floor(Number(event.url.searchParams.get('page')) || 1))
	);
	return {
		q,
		results: all.slice((page - 1) * pageSize, page * pageSize),
		total: all.length,
		page,
		pages,
		pageSize
	};
};
