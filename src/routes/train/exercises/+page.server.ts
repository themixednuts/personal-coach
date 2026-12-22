import { redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { areas, equipmentLabel } from '#lib/fitness/labels.js';
import { listExercises, readPlan } from '#lib/server/plan.js';
import type { PageServerLoad } from './$types.js';

/** One bounded request per page; the API pages with `limit`/`offset`. */
const pageSize = 40;

/** The library URL for a search, filters and page. Page 1 is implied. */
function libraryHref(view: {
	q: string;
	muscle: string | null;
	equipment: string | null;
	page: number;
}) {
	const query = new URLSearchParams();
	if (view.q) query.set('q', view.q);
	if (view.muscle) query.set('muscle', view.muscle);
	if (view.equipment) query.set('equipment', view.equipment);
	if (view.page > 1) query.set('page', String(view.page));
	const text = query.toString();
	return text ? `/train/exercises?${text}` : '/train/exercises';
}

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const q = (url.searchParams.get('q') ?? '').trim().slice(0, 80);
	const muscle = url.searchParams.get('muscle');
	const equipment = url.searchParams.get('equipment');
	const pageParam = url.searchParams.get('page');
	const view = {
		q,
		muscle: muscle && areas.includes(muscle) ? muscle : null,
		// Own keys only: `in` would accept inherited names like `constructor`.
		equipment: equipment && Object.hasOwn(equipmentLabel, equipment) ? equipment : null,
		page: pageParam && /^[1-9]\d{0,4}$/.test(pageParam) ? Number(pageParam) : 1
	};

	// Unknown filters, a bad page or old params (`shown`, `offset`) land on the clean URL.
	const canonical = libraryHref(view);
	if (`${url.pathname}${url.search}` !== canonical) redirect(302, canonical);

	const query = new URLSearchParams({
		limit: String(pageSize),
		offset: String((view.page - 1) * pageSize)
	});
	if (view.q) query.set('q', view.q);
	if (view.muscle) query.set('muscle', view.muscle);
	if (view.equipment) query.set('equipment', view.equipment);

	// The plan only marks preferences; the library itself is required.
	const [list, plan] = await runLoad(
		event,
		Effect.all([listExercises(query), whenAvailable(readPlan)], { concurrency: 'unbounded' }),
		{ unavailable: 'Exercise library unavailable. Reload to try again.' }
	);

	// Past the end (a stale or edited link): go to the last page that has results.
	const pages = Math.max(1, Math.ceil(list.total / pageSize));
	if (view.page > pages) redirect(302, libraryHref({ ...view, page: pages }));

	return {
		items: list.items,
		total: list.total,
		...view,
		pages,
		pageSize,
		prefs: plan?.exercisePrefs ?? {}
	};
};
