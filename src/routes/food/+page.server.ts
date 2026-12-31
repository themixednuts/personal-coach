import { error } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { decodeRequest, requestIdOf, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { clockTime, plusDays } from '#lib/dates.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { lookupBarcode } from '#lib/server/foods.js';
import { correctCook, readCook } from '#lib/server/cooking.js';
import { howMuch, HowMuchForm } from '#lib/server/kitchen-forms.js';
import { mealSource } from '#lib/server/pantry.js';
import { askSleep, isLate } from '#lib/server/sleep.js';
import { readSupplements, takeable } from '#lib/server/supplements.js';
import { RemovedFood } from '#lib/server/contracts/food.js';
import {
	answerDay,
	changeFood,
	readAgain,
	readDiary,
	readIntake,
	removeFood,
	restoreFood,
	shareMeal,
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
	// What a cook without known nutrition couldn't log: its name and how much was eaten.
	const [name = '', portion = ''] = ['name', 'portion'].map((key) =>
		(url.searchParams.get(key) ?? '').trim().slice(0, 120)
	);
	const [diary, intake, lookup, taking, again] = await runLoad(
		event,
		Effect.all(
			[
				readDiary(day),
				whenAvailable(readIntake),
				code && code.length <= 200 ? lookupBarcode(code) : Effect.succeed(null),
				// One is logged when it is taken, so another day has none to log.
				day === today() ? whenAvailable(readSupplements) : Effect.succeed(null),
				whenAvailable(readAgain)
			],
			{
				concurrency: 'unbounded'
			}
		),
		{ notFound: 'Date not found.', unavailable: 'Food diary unavailable. Reload to try again.' }
	);
	const byHand = name ? { name, portion } : null;
	const loggedLate = diary.entries.some(({ at }) => at !== null && isLate(clockTime(at)));
	const ask = await runLoad(
		event,
		askSleep('/food', loggedLate || (day === today() && isLate(clockTime(Date.now()))))
	);
	// "Was that everything?": about the day on screen, or yesterday while today is.
	const asked = day === today() ? plusDays(day, -1) : day;
	// Not while the owner is still up from it: they may eat again.
	const goesOn = asked !== day && diary.whileUp?.day === asked;
	const whole = (!goesOn && intake?.days.find((d) => d.day === asked && d.entries > 0)) || null;
	return {
		day,
		today: today(),
		diary,
		targets: intake?.targets ?? null,
		// Answered already, it is only shown on its own day.
		whole: whole && (whole.whole === null || asked === day) ? whole : null,
		lookup,
		byHand,
		again: again ?? [],
		/** Typed in the search, without JavaScript. */
		q: (url.searchParams.get('q') ?? '').slice(0, 120),
		taking: taking && takeable(taking),
		ask,
		requestId: crypto.randomUUID()
	};
};

const WholeForm = Schema.Struct({ about: textField, whole: textField });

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

/** A correction has the entry as it was on screen. */
const ChangeForm = Schema.Struct({
	...LogFoodForm.fields,
	was: Schema.fromJsonString(RemovedFood.fields.entry)
});

const RemoveForm = Schema.Struct({
	requestId: textField,
	/** The answer to being asked: only the diary's entry goes. */
	only: Schema.optionalKey(Schema.String)
});

/** The kitchen's side of an entry: a cook's id, or the request that took leftovers. */
const fromKitchen = (requestId: string) => {
	const [, kind, id] = /^(cook|leftover):(.+)$/.exec(requestId) ?? [];
	return id ? { kind: kind as 'cook' | 'leftover', id } : null;
};

/** What could go back in the kitchen with an entry; null when there is nothing to ask. */
const couldPutBack = (requestId: string) => {
	const from = fromKitchen(requestId);
	if (!from) return Effect.succeed(null);
	const can =
		from.kind === 'cook'
			? Effect.map(
					readCook(from.id),
					(cook) =>
						!cook.undoneAt &&
						!cook.leftoversUsed &&
						cook.taken.some((line) => !line.returned && !line.kept)
				)
			: Effect.map(mealSource(from.id), (source) => source.kept === null);
	return can.pipe(
		Effect.catchTag('CoachHttpError', (e) => (e.status === 404 ? Effect.succeed(false) : e)),
		Effect.map((ask) => (ask ? { requestId, kind: from.kind } : null))
	);
};

const ShareForm = Schema.Struct({ requestId: textField, ...HowMuchForm.fields });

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
	/** The answer to "was that everything?", or no answer after all. */
	whole: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { about, whole } = yield* decodeRequest(WholeForm)(event.request);
				yield* answerDay(about, whole === '' ? null : whole === 'yes');
				return { answered: true as const };
			}),
			{
				redirectTo: () => `/food?day=${dayParam(event.url)}`,
				failure: () => ({ problem: "Couldn't save that. Try again." })
			}
		),
	/** How much of a dish they ate, for an entry that waits for it or says it wrong. */
	share: (event) => {
		const day = dayParam(event.url);
		return runAction(
			event,
			Effect.gen(function* () {
				const { requestId, ...form } = yield* decodeRequest(ShareForm)(event.request);
				const eaten = yield* howMuch(form);
				const from = fromKitchen(requestId);
				if (from?.kind === 'cook') yield* correctCook(from.id, eaten);
				// Leftovers: how many the pot fed is its cook's to say, so only this meal's share changes.
				else yield* shareMeal(day, requestId, eaten.feeds ? 1 / eaten.feeds : (eaten.share ?? 0));
				return { shared: true as const };
			}),
			{
				redirectTo: () => `/food?day=${day}#diary`,
				failure: (problem) => ({
					problem: problem.status < 500 ? problem.message : "Couldn't save that. Try again."
				})
			}
		);
	},
	/** Corrects an entry logged by hand. It keeps its time and its place. */
	change: (event) => {
		const day = dayParam(event.url);
		let input: DiaryEntryInput | null = null;
		return runAction(
			event,
			Effect.gen(function* () {
				const { was, ...typed } = yield* decodeRequest(ChangeForm)(event.request);
				input = typed;
				const whole = (raw: string) => {
					const value = amount(raw);
					return value === undefined
						? ''
						: Number.isFinite(value)
							? String(Math.round(value))
							: raw;
				};
				yield* changeFood(day, was, {
					...typed,
					calories: whole(typed.calories),
					proteinG: whole(typed.proteinG),
					carbsG: whole(typed.carbsG),
					fatG: whole(typed.fatG)
				});
				return { changed: true as const };
			}),
			{
				redirectTo: () => `/food?day=${day}#diary`,
				failure: (problem) => ({
					changing: input,
					notChanged:
						problem.status === 409
							? 'This was changed somewhere else in the meantime. Save again to use yours.'
							: problem.status < 500
								? problem.message
								: "Couldn't save the change. Try again."
				})
			}
		);
	},
	/** One serving of leftovers. */
	eat: async (event) => {
		const day = dayParam(event.url);
		const form = await event.request.formData();
		return runAction(
			event,
			Effect.map(
				invokeAction(
					'eat_leftovers',
					{ id: String(form.get('id') ?? ''), servings: 1, day, ...requestIdOf(form) },
					{ context: owner }
				),
				(result) => ({ foodLogged: !!result.foodLogged })
			),
			{
				redirectTo: ({ foodLogged }) =>
					foodLogged
						? `/food?day=${day}#diary`
						: `/food?day=${day}&name=${encodeURIComponent(String(form.get('name') ?? ''))}&portion=1+serving#log-food`,
				failure: (problem) => ({
					problem: problem.status < 500 ? problem.message : "Couldn't log it. Try again."
				})
			}
		);
	},
	/** Removes an entry; also the Undo of logging one. The page offers to put it back. */
	remove: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { requestId, only } = yield* decodeRequest(RemoveForm)(event.request);
				const ask = only ? null : yield* couldPutBack(requestId);
				if (ask) return { ask };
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
	/** Takes a cooked meal out of the diary and puts what it used back in the kitchen. */
	putBack: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { requestId } = yield* decodeRequest(RemoveForm)(event.request);
				const from = fromKitchen(requestId);
				const options = { context: owner, confirmed: true };
				if (from?.kind === 'cook')
					return yield* invokeAction('undo_recipe_cook', { cookId: from.id }, options);
				const { seq } = yield* mealSource(from?.id ?? requestId);
				return yield* invokeAction('undo_pantry_change', { event: seq }, options);
			}).pipe(Effect.map((result) => ({ putBack: result.message ?? 'Put back.' }))),
			{
				redirectTo: () => `/food?day=${dayParam(event.url)}#diary`,
				failure: (problem) => ({
					problem: problem.status === 409 ? problem.message : "Couldn't put it back. Try again."
				})
			}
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
						...(typed.portion.trim() ? { portion: typed.portion.trim() } : {}),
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
