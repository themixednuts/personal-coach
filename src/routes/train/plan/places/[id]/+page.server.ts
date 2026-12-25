import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { readGear } from '#lib/server/gear-form.js';
import { rememberRemovedPlace, runPlanAction, saveSection } from '#lib/server/plan-edit.js';
import { readPlan, savePlan } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Opened from the Fitness Place sheet: Back and a plain Save return there. */
const returnTo = (url: URL) =>
	url.searchParams.get('from') === 'fitness' ? '/train' : '/train/plan/places';

export const load: PageServerLoad = async ({ parent, params, url }) => {
	const { plan } = await parent();
	const index = plan.locations.findIndex((l) => l.id === params.id);
	if (index < 0) error(404, 'That place is gone.');
	return { place: plan.locations[index], index, back: returnTo(url) };
};

export const actions: Actions = {
	save: (event) =>
		saveSection(
			event,
			(current, form) => {
				const place = current.locations.find((l) => l.id === event.params.id);
				const gear = place && readGear(form, place);
				if (gear === null) return 'Enter weights as numbers, like 28 or 22.5.';
				const makeDefault = form.get('default') === 'on';
				return {
					...current,
					locations: current.locations.map((location) =>
						location.id === event.params.id
							? {
									...location,
									name: String(form.get('name') ?? '').trim() || location.name,
									isDefault: makeDefault || location.isDefault,
									...gear
								}
							: { ...location, isDefault: makeDefault ? false : location.isDefault }
					)
				};
			},
			returnTo(event.url)
		),

	remove: (event) => {
		const { cookies, params, url } = event;
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			const index = plan.locations.findIndex((l) => l.id === params.id);
			// Already gone: nothing to undo.
			if (index < 0) return '/train/plan/places';
			const remaining = plan.locations.filter((l) => l.id !== params.id);
			if (remaining.length && !remaining.some((l) => l.isDefault))
				remaining[0] = { ...remaining[0], isDefault: true };
			yield* savePlan({ ...plan, locations: remaining });
			rememberRemovedPlace(cookies, url, { index, location: plan.locations[index] });
			return `/train/plan/places?removed=${encodeURIComponent(params.id)}`;
		});
		return runPlanAction(event, program, (to) => to, true);
	}
};
