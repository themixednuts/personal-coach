import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import {
	forgetRemovedPlace,
	newPlace,
	pick,
	placeKinds,
	readRemovedPlace,
	runPlanAction,
	startPlace
} from '#lib/server/plan-edit.js';
import { readPlan, savePlan } from '#lib/server/plan.js';
import { markSetup } from '#lib/server/setup.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = ({ cookies, url }) => {
	const removed = readRemovedPlace(cookies);
	const id = url.searchParams.get('removed');
	return {
		removed: removed && removed.location.id === id ? { name: removed.location.name } : null
	};
};

export const actions: Actions = {
	/** Puts the last removed place back where it was, default flag included. */
	undo: (event) => {
		const { cookies } = event;
		const removed = readRemovedPlace(cookies);
		if (!removed)
			return fail(410, { message: 'Too late to undo. Add the place again.', errors: {} });
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			if (!plan.locations.some((l) => l.id === removed.location.id)) {
				const restored = removed.location;
				const others = restored.isDefault
					? plan.locations.map((l) => ({ ...l, isDefault: false }))
					: plan.locations;
				const locations = [...others];
				locations.splice(Math.min(removed.index, locations.length), 0, restored);
				yield* savePlan({ ...plan, locations });
			}
			forgetRemovedPlace(cookies);
		});
		return runPlanAction(event, program, () => '/train/plan/places', true);
	},

	/** Adds a place, then opens it to say what is there. */
	add: async (event) => {
		const form = await event.request.formData();
		const kind = pick(form.get('preset'), placeKinds, 'bodyweight');
		const program = Effect.gen(function* () {
			const [plan, starter] = yield* Effect.all([readPlan, startPlace(kind)], {
				concurrency: 'unbounded'
			});
			const place = newPlace(plan, starter);
			yield* savePlan({ ...plan, locations: [...plan.locations, place] });
			// "Anywhere" is the answer that there is no gear.
			if (kind === 'bodyweight') yield* markSetup({ [`gear@${place.id}`]: 'answered' });
			return `/train/plan/places/${encodeURIComponent(place.id)}`;
		});
		return runPlanAction(event, program, (to) => to, true);
	}
};
