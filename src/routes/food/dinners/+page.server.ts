import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable, type CoachError } from '#lib/server/effect/errors.js';
import type { CoachApi } from '#lib/server/effect/http.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	allowDish,
	chooseDinner,
	listForDinners,
	readDinners,
	refuseDish,
	swapDinner,
	unchooseDinner
} from '#lib/server/dinners.js';
import { loadSource } from '#lib/server/ingredients.js';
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
	const [week, source] = await runLoad(
		event,
		Effect.all([readDinners(minutes), whenAvailable(readRecipeSource)], {
			concurrency: 'unbounded'
		}),
		{ unavailable: 'Dinners are unavailable. Reload to try again.' }
	);
	return { today: today(), minutes, limits, week, source, requestId: crypto.randomUUID() };
};

const act = (event: RequestEvent, program: Effect.Effect<string, CoachError, CoachApi>) => {
	const minutes = minutesOf(event.url);
	return runAction(
		event,
		Effect.map(program, (message) => ({ message })),
		{
			redirectTo: () => `/food/dinners${minutes ? `?minutes=${minutes}` : ''}`,
			failure: (problem) => ({
				message: problem.status < 500 ? problem.message : "Couldn't save. Try again."
			})
		}
	);
};
const fields = async (event: RequestEvent) => {
	const form = await event.request.formData();
	const text = (name: string) => String(form.get(name) ?? '');
	return { form, day: text('day'), recipeId: text('recipeId'), dishId: text('dishId') };
};

export const actions: Actions = {
	swap: async (event) => {
		const { day, recipeId } = await fields(event);
		return act(event, Effect.as(swapDinner(day, recipeId), 'Swapped.'));
	},

	/** Undo of a swap: that recipe that day. */
	choose: async (event) => {
		const { form, day, recipeId } = await fields(event);
		const kind = form.get('kind') === 'leftovers' ? 'leftovers' : 'cook';
		return act(event, Effect.as(chooseDinner(day, { kind, recipeId }), 'Back as it was.'));
	},

	out: async (event) => {
		const { day } = await fields(event);
		return act(event, Effect.as(chooseDinner(day, { kind: 'out' }), 'Nothing to cook that day.'));
	},

	suggest: async (event) => {
		const { day } = await fields(event);
		return act(event, Effect.as(unchooseDinner(day), 'Here is a suggestion again.'));
	},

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
		return act(
			event,
			Effect.map(listForDinners(foods, minutesOf(event.url)), ({ added }) =>
				added
					? `${added} ${added === 1 ? 'thing is' : 'things are'} on your shopping list.`
					: 'All of it was on your list already.'
			)
		);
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
