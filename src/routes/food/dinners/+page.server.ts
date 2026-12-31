import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import type { ActionName } from '#lib/actions/catalog.js';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable, type CoachError } from '#lib/server/effect/errors.js';
import type { CoachApi } from '#lib/server/effect/http.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { allowDish, readDinners, refuseDish } from '#lib/server/dinners.js';
import { getFoodList, loadSource, readFoodList } from '#lib/server/ingredients.js';
import { goalInput, readGoal, saveGoal } from '#lib/server/goals.js';
import { sayServings } from '#lib/server/kitchen-forms.js';
import { today } from '#lib/server/nutrition.js';
import { readRecipeSource } from '#lib/server/recipes.js';
import type { Actions, PageServerLoad, RequestEvent } from './$types.js';

const limits = [30, 45];
const minutesOf = (url: URL) => {
	const asked = Number(url.searchParams.get('minutes'));
	return limits.find((limit) => limit === asked) ?? null;
};

/** Dinners for the next seven days: a suggestion nobody has to follow, and its groceries. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const minutes = minutesOf(event.url);
	const [week, source, foods] = await runLoad(
		event,
		Effect.all(
			[readDinners(minutes), whenAvailable(readRecipeSource), whenAvailable(readFoodList)],
			{ concurrency: 'unbounded' }
		),
		{ unavailable: 'Dinners are unavailable. Reload to try again.' }
	);
	return { today: today(), minutes, limits, week, source, foods, requestId: crypto.randomUUID() };
};

const back = (event: RequestEvent) => {
	const minutes = minutesOf(event.url);
	return `/food/dinners${minutes ? `?minutes=${minutes}` : ''}`;
};
const act = (event: RequestEvent, program: Effect.Effect<string, CoachError, CoachApi>) =>
	runAction(
		event,
		Effect.map(program, (message) => ({ message })),
		{
			redirectTo: () => back(event),
			failure: (problem) => ({
				message: problem.status < 500 ? problem.message : "Couldn't save. Try again."
			})
		}
	);
/** The press is the owner's own confirmation. */
const run = (event: RequestEvent, name: ActionName, input: Record<string, unknown>) =>
	act(
		event,
		Effect.map(
			invokeAction(name, input, { context: owner, confirmed: true }),
			({ message }) => message ?? ''
		)
	);
const fields = async (event: RequestEvent) => {
	const form = await event.request.formData();
	const text = (name: string) => String(form.get(name) ?? '');
	return { form, day: text('day'), recipeId: text('recipeId'), dishId: text('dishId') };
};

export const actions: Actions = {
	swap: async (event) => {
		const { day, recipeId } = await fields(event);
		return run(event, 'swap_dinner', { day, recipeId });
	},

	/** Undo of a swap: that recipe that day. */
	choose: async (event) => {
		const { form, day, recipeId } = await fields(event);
		const kind = form.get('kind') === 'leftovers' ? 'leftovers' : 'cook';
		return run(event, 'choose_dinner', { day, kind, recipeId });
	},

	out: async (event) => {
		const { day } = await fields(event);
		return run(event, 'skip_dinner', { day, skip: true });
	},

	suggest: async (event) => {
		const { day } = await fields(event);
		return run(event, 'skip_dinner', { day, skip: false });
	},

	/** Dinner is for this many from now on. */
	eaters: async (event) => {
		const { form } = await fields(event);
		const eaters = String(form.get('eaters') ?? '');
		return act(
			event,
			Effect.gen(function* () {
				const profile = yield* readGoal;
				yield* saveGoal({ ...goalInput(profile), eaters });
				return eaters === '1' ? 'Dinner is for you.' : `Dinner is for ${eaters}.`;
			})
		);
	},

	serves: (event) => sayServings(event, () => back(event)),

	refuse: async (event) => {
		const { dishId } = await fields(event);
		return act(event, Effect.as(refuseDish(dishId), "It won't be suggested again."));
	},

	allow: async (event) => {
		const { dishId } = await fields(event);
		return act(event, Effect.as(allowDish(dishId), 'It can be suggested again.'));
	},

	list: async (event) => {
		const { form } = await fields(event);
		const foods = form.getAll('food').map(String);
		if (!foods.length) return fail(422, { message: 'Choose what to put on the list.' });
		const maxMinutes = minutesOf(event.url);
		return run(event, 'shop_for_dinners', { foods, ...(maxMinutes ? { maxMinutes } : {}) });
	},

	/** The press is the confirmation: it downloads the USDA's foods to the coach server. */
	foods: async (event) => {
		const { form } = await fields(event);
		const requestId = String(form.get('requestId') ?? '') || crypto.randomUUID();
		return act(event, Effect.as(getFoodList(requestId), 'Getting the food list.'));
	},

	/** The press is the confirmation: it downloads TheMealDB's recipes to the coach server. */
	recipes: async (event) => {
		const { form } = await fields(event);
		const requestId = String(form.get('requestId') ?? '') || crypto.randomUUID();
		return act(
			event,
			Effect.as(loadSource('themealdb', requestId), 'Getting recipes. It takes a few minutes.')
		);
	}
};
