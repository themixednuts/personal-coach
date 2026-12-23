import { error } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { decodeRequest, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { lookupBarcode } from '#lib/server/foods.js';
import { RemovedFood } from '#lib/server/contracts/food.js';
import {
	readDiary,
	removeFood,
	restoreFood,
	today,
	type DiaryEntryInput
} from '#lib/server/nutrition.js';
import type { Actions, PageServerLoad } from './$types.js';

function dayParam(url: URL) {
	const day = url.searchParams.get('day') ?? today();
	if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) error(404, 'Date not found.');
	return day;
}

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const day = dayParam(url);
	// A scanned or typed barcode prefills Log food (works the same without JavaScript).
	const code = (url.searchParams.get('barcode') ?? '').replace(/\s+/g, '');
	const [diary, lookup] = await runLoad(
		event,
		Effect.all(
			[readDiary(day), code && code.length <= 200 ? lookupBarcode(code) : Effect.succeed(null)],
			{
				concurrency: 'unbounded'
			}
		),
		{ notFound: 'Date not found.', unavailable: 'Food diary unavailable. Reload to try again.' }
	);
	return { day, today: today(), diary, lookup, requestId: crypto.randomUUID() };
};

/** Log food posts text as typed; the server parses the numbers and answers 422 with a message. */
const LogFoodForm = Schema.Struct({
	requestId: textField,
	name: textField,
	portion: textField,
	source: textField,
	calories: textField,
	proteinG: textField,
	carbsG: textField,
	fatG: textField
});

const RemoveForm = Schema.Struct({ requestId: textField });
const RestoreForm = Schema.Struct({
	requestId: textField,
	entry: Schema.fromJsonString(RemovedFood)
});

/** A typed amount: blank is unknown (left out, never 0); anything else must be a number. */
const amount = (raw: string) => {
	const text = raw.trim().replace(',', '.');
	return text === '' ? undefined : Number(text);
};

export const actions: Actions = {
	/** Removes an entry; also the Undo of logging one. The page offers to put it back. */
	remove: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { requestId } = yield* decodeRequest(RemoveForm)(event.request);
				const removed = yield* removeFood(dayParam(event.url), requestId);
				return {
					removed: removed && {
						requestId,
						name: removed.entry.name,
						entry: JSON.stringify(removed)
					}
				};
			}),
			{ failure: () => ({ problem: "Couldn't remove the food. Try again." }) }
		),
	/** Undo of `remove`. */
	restore: (event) => {
		const day = dayParam(event.url);
		return runAction(
			event,
			Effect.gen(function* () {
				const { requestId, entry } = yield* decodeRequest(RestoreForm)(event.request);
				yield* restoreFood(day, requestId, entry);
				return { restored: true as const };
			}),
			{
				redirectTo: () => `/food?day=${day}#diary`,
				failure: (problem) => ({
					problem:
						problem.status === 409 ? problem.message : "Couldn't put the food back. Try again."
				})
			}
		);
	},
	log: (event) => {
		const day = dayParam(event.url);
		let input: DiaryEntryInput | null = null;
		return runAction(
			event,
			Effect.gen(function* () {
				input = yield* decodeRequest(LogFoodForm)(event.request);
				const typed = input;
				const numbers = Object.fromEntries(
					(['calories', 'proteinG', 'carbsG', 'fatG'] as const)
						.map((key) => [key, amount(typed[key])] as const)
						.filter(([, value]) => value !== undefined)
				);
				yield* invokeAction(
					'log_food',
					{
						day,
						name: typed.name.trim(),
						portion: typed.portion.trim(),
						source: typed.source,
						...numbers,
						...(/^[0-9a-f-]{36}$/i.test(typed.requestId) ? { requestId: typed.requestId } : {})
					},
					{ context: owner }
				);
				return { logged: true as const };
			}),
			{
				redirectTo: () => `/food?day=${day}#diary`,
				redirectEnhanced: true,
				failure: (problem) => {
					if (problem.status === 404) error(404, 'Date not found.');
					return {
						input,
						message:
							problem.status === 409 || problem.status === 422
								? Object.keys(problem.fields).length
									? 'Check the food, portion, and source. Amounts are numbers (leave unknown ones blank).'
									: problem.message
								: "Couldn't log food. Try again."
					};
				}
			}
		);
	}
};
