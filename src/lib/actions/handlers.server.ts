/**
 * One handler per action in the catalog, over the same CoachApi modules the forms use, and the
 * one way in: `invokeAction`. It decodes the input with the action's schema, fills a missing
 * `requestId`, and applies the tier for every caller (capture sheet, WebMCP, voice, agents).
 * Outputs are bounded and truncated: text an agent reads may come from imported pages.
 */
import { measuredText } from '#lib/kitchen/amounts.js';
import { Cause, Effect, Option } from 'effect';
import { checkBlock, readAgenda, uncheckBlock } from '#lib/server/agenda.js';
import { deleteWeight, logWeight, restoreWeight } from '#lib/server/body.js';
import {
	createLead,
	deleteLead,
	completeStep,
	logLead,
	reopenStep,
	restoreLead,
	updateLead
} from '#lib/server/career.js';
import { completeCook, keepLeftovers, readCookRecipe, undoCook } from '#lib/server/cooking.js';
import { CoachValidationError, type CoachError } from '#lib/server/effect/errors.js';
import { validationError } from '#lib/server/effect/form.js';
import type { CoachApi } from '#lib/server/effect/http.js';
import { cashText } from '#lib/cash.js';
import { dayLabel } from '#lib/dates.js';
import { moneyError } from '#lib/server/money/errors.js';
import { addCash, completeCash, discardChange, restoreChange } from '#lib/server/money/api.js';
import { logFood, readDiary, shareMeal, today } from '#lib/server/nutrition.js';
import { shareText } from '#lib/recipes.js';
import {
	addPantryItem,
	addPantryLines,
	checkPantryItem,
	consumePantryItem,
	eatLeftovers,
	listPantry,
	removePantryItem,
	restorePantryItem,
	setPantryPrice,
	undoPantryChange,
	updatePantryItem,
	type PantryChanges,
	type PantryItem,
	type PantryLocation
} from '#lib/server/pantry.js';
import {
	addMissing,
	addShopping,
	placeOfLine,
	readShopping,
	removeShopping,
	restoreShopping,
	tickShopping,
	untickShopping
} from '#lib/server/shopping.js';
import { readSupplements, takenText, takeSupplement, untake } from '#lib/server/supplements.js';
import { linkIngredient, loadUsdaSource, rejectIngredientFood } from '#lib/server/ingredients.js';
import {
	activeSession,
	changeRest,
	correctGear,
	correctSet,
	endRest,
	goOn,
	pauseSession,
	recordRound,
	recordSet,
	removeSession,
	removeSet,
	reopenSession,
	restoreSession,
	restoreSet,
	startRest,
	undoRound,
	type Session,
	type SetFields
} from '#lib/server/plan.js';
import { restLabel } from '#lib/fitness/labels.js';
import { amountText } from '#lib/kitchen/amounts.js';
import { costLines, shopText } from '#lib/kitchen/groceries.js';
import { readEatNow } from '#lib/server/eat-now.js';
import {
	chooseDinner,
	listForDinners,
	readDinners,
	swapDinner,
	unchooseDinner
} from '#lib/server/dinners.js';
import { readRecipe, setServings, suggest } from '#lib/server/recipes.js';
import {
	describeSetup,
	setAvoidedFoods,
	setGear,
	setLimit,
	setProfile,
	setTarget,
	type FoodsInput,
	type GearInput,
	type LimitInput,
	type ProfileInput,
	type TargetInput
} from '#lib/server/setup-actions.js';
import { actions, careerStages, decodeInput, type ActionName } from './catalog.js';

/** A string an agent will read, cut to `max` characters. */
const clip = (text: string, max = 200) => (text.length > max ? `${text.slice(0, max - 1)}…` : text);
const num = (value: number | undefined) => (value === undefined ? '' : String(value));

/** Optional follow-up the page offers after a write (never offered to agents). */
export type Undo = {
	tool: ActionName | InternalName;
	input: Record<string, unknown>;
	label: string;
};
export type ActionResult = {
	ok: true;
	message?: string;
	id?: string;
	/** Where the change shows. */
	href?: string;
	undo?: Undo;
	[key: string]: unknown;
};

/** What the calling screen adds: the open recipe or lead. */
export type Context = { recipeId?: string; leadId?: string };
/** The app's own forms (the owner). */
export const owner: Context = {};
type Handler = (
	input: never,
	context: Context
) => Effect.Effect<ActionResult, CoachError, CoachApi>;

const id = () => crypto.randomUUID();

const pantryHref = '/food/pantry';
const shoppingHref = '/food/shopping';
const dinnersHref = '/food/dinners';
const supplementsHref = '/food#supplements';

/** Whether a recipe is cooked that evening or eaten as leftovers, to put it back as it was. */
const kindOf = (day: string, recipeId: string) =>
	Effect.map(readDinners(null), ({ days }) =>
		days.some((d) => d.day === day && d.kind === 'leftovers' && d.dish?.recipeId === recipeId)
			? 'leftovers'
			: 'cook'
	);

/** Undo for the change an item's answer came from. */
const undoLast = (item: PantryItem): { undo?: Undo } =>
	item.lastEvent === null
		? {}
		: { undo: { tool: 'undo_pantry_change', input: { event: item.lastEvent }, label: 'Undo' } };

const noRecipe = () =>
	invalid('Open a recipe or pass recipeId.', { recipeId: 'Open a recipe or pass recipeId.' });

/** A set as an action gives it. */
type SetInput = {
	reps?: number;
	durationSec?: number;
	loadLb?: number;
	loadKg?: number;
	loadMode?: 'added' | 'assisted';
	kind?: 'work' | 'warmup';
	side?: 'left' | 'right';
	rpe?: number;
};
const setFields = (input: SetInput): SetFields => ({
	...(input.durationSec !== undefined
		? { durationSec: String(input.durationSec) }
		: { reps: num(input.reps) }),
	...(input.loadKg !== undefined
		? { loadKg: String(input.loadKg) }
		: { loadLb: num(input.loadLb) }),
	...(input.loadMode ? { loadMode: input.loadMode } : {}),
	...(input.kind ? { kind: input.kind } : {}),
	...(input.side ? { side: input.side } : {}),
	rpe: num(input.rpe)
});

/** The workout this is about: the one named, else the one in progress. */
const workoutId = (input: { workoutSessionId?: string }) =>
	input.workoutSessionId
		? Effect.succeed(input.workoutSessionId)
		: Effect.flatMap(activeSession, (active) =>
				active ? Effect.succeed(active.id) : invalid('No workout is in progress.', {})
			);
const workoutHref = (id: string) => `/train/workout?session=${encodeURIComponent(id)}`;
/** Changes the pause or the rest of the workout, and says so. */
const inWorkout =
	(
		change: (id: string) => Effect.Effect<Session, CoachError, CoachApi>,
		message: string,
		undo?: ActionName
	) =>
	(input: { workoutSessionId?: string }) =>
		Effect.gen(function* () {
			const workoutSessionId = yield* workoutId(input);
			yield* change(workoutSessionId);
			return {
				ok: true as const,
				id: workoutSessionId,
				message,
				href: workoutHref(workoutSessionId),
				...(undo ? { undo: { tool: undo, input: { workoutSessionId }, label: 'Undo' } } : {})
			};
		});

/** What a change to the setup answers, with the way back. */
const setupChange = <Tool extends string, Before extends object, E, R>(
	tool: Tool,
	change: Effect.Effect<{ message: string; before: Before }, E, R>,
	href: string
) =>
	Effect.map(change, ({ message, before }) => ({
		ok: true as const,
		message: clip(message),
		href,
		undo: { tool, input: { ...before }, label: 'Undo' }
	}));

const handlers = {
	get_today_agenda: () =>
		Effect.map(readAgenda, (agenda) => ({
			ok: true as const,
			today: today(),
			clock: agenda.clock,
			stillUpFrom: agenda.evening?.day ?? null,
			nextActionId: agenda.nextActionId,
			// What is open from the evening says its day: "Wed 18:00".
			blocks: [...(agenda.evening?.blocks ?? []), ...agenda.blocks].slice(0, 20).map((b) => ({
				id: b.id,
				area: b.area,
				title: clip(b.title),
				start: b.start,
				state: b.state,
				done: b.done ?? false,
				reason: b.reason ? clip(b.reason) : null
			})),
			failedSources: [...agenda.failedSources]
		})),

	suggest_recipes: (input: {
		meal?: 'breakfast' | 'lunch' | 'dinner' | 'snack' | 'any';
		cookNow?: boolean;
		maxMinutes?: number;
		q?: string;
		limit?: number;
	}) =>
		Effect.map(
			suggest({
				meal: input.meal ?? null,
				cookNow: input.cookNow,
				maxMinutes: input.maxMinutes ?? null,
				q: input.q,
				limit: Math.min(input.limit ?? 10, 10)
			}),
			(page) => ({
				ok: true as const,
				total: page.total,
				items: page.items.slice(0, 10).map((s) => ({
					id: s.id,
					name: clip(s.name, 120),
					dishName: clip(s.dishName, 120),
					totalMinutes: s.totalMinutes,
					haveCount: s.breakdown.haveCount,
					needCount: s.breakdown.needCount,
					reasons: s.reasons.slice(0, 6).map((r) => clip(r, 80)),
					href: `/food/recipes/${encodeURIComponent(s.id)}`
				}))
			})
		),

	mark_schedule_block_done: (input: { id: string; done: boolean; day?: string; time?: string }) =>
		Effect.map(
			input.done
				? checkBlock(input.id)
				: Effect.as(
						uncheckBlock(input.id, {
							...(input.day ? { day: input.day } : {}),
							...(input.time ? { time: input.time } : {})
						}),
						{ id: input.id }
					),
			({ id }) => ({
				ok: true as const,
				id,
				message: input.done ? 'Marked done.' : 'Marked not done.',
				href: '/',
				undo: {
					tool: 'mark_schedule_block_done',
					input: { id, done: !input.done },
					label: 'Undo'
				}
			})
		),

	log_training_set: (
		input: SetInput & { exerciseId: string; workoutSessionId?: string; requestId?: string }
	) => {
		const setId = input.requestId ?? id();
		return Effect.as(
			recordSet({
				requestId: setId,
				exerciseId: input.exerciseId,
				...setFields(input),
				...(input.workoutSessionId ? { workoutSessionId: input.workoutSessionId } : {})
			}),
			{
				ok: true as const,
				id: setId,
				message: 'Set logged.',
				href: input.workoutSessionId
					? `/train/workout?session=${input.workoutSessionId}`
					: '/train',
				undo: { tool: 'remove_training_set' as const, input: { id: setId }, label: 'Undo' }
			}
		);
	},

	log_workout_round: (input: {
		sets: readonly (SetInput & { exerciseId: string })[];
		workoutSessionId?: string;
		requestId?: string;
	}) =>
		Effect.gen(function* () {
			const workout = yield* workoutId(input);
			const base = input.requestId ?? id();
			// Each set needs an id of its own, and the same one when the round is sent again.
			const sets = input.sets.map((set, n) => ({
				requestId: base.slice(0, -2) + n.toString(16).padStart(2, '0'),
				exerciseId: set.exerciseId,
				...setFields(set)
			}));
			yield* recordRound(workout, sets);
			return {
				ok: true as const,
				id: workout,
				message: `${sets.length === 1 ? '1 set' : `${sets.length} sets`} logged.`,
				href: workoutHref(workout),
				undo: {
					tool: 'undo_workout_round' as const,
					input: { id: workout, sets: sets.map((set) => set.requestId) },
					label: 'Undo'
				}
			};
		}),

	pause_workout: inWorkout(pauseSession, 'Workout paused.', 'resume_workout'),
	resume_workout: inWorkout(goOn, 'The workout goes on.'),
	start_rest: inWorkout((id) => startRest(id), 'Resting.', 'end_rest'),
	end_rest: inWorkout(endRest, 'Rest over.'),
	set_rest_length: (input: { seconds: number; workoutSessionId?: string }) =>
		inWorkout(
			(id) => changeRest(id, input.seconds),
			`Rest about ${restLabel(input.seconds)}.`
		)(input),

	log_body_weight: (input: { weightLb: number; note?: string; requestId?: string }) =>
		Effect.map(
			logWeight({
				requestId: input.requestId ?? id(),
				weightLb: Math.round(input.weightLb * 10) / 10,
				...(input.note ? { note: input.note } : {})
			}),
			(logged) => ({
				ok: true as const,
				id: logged.id,
				message: `Logged ${logged.weightLb} lb.`,
				href: '/train/body',
				weightLb: logged.weightLb,
				undo: { tool: 'remove_body_weight', input: { id: logged.id }, label: 'Undo' }
			})
		),

	get_setup: () => Effect.map(describeSetup, (setup) => ({ ok: true as const, ...setup })),

	set_training_profile: (input: ProfileInput) =>
		setupChange('set_training_profile', setProfile(input), '/more/setup'),

	set_gear: (input: GearInput) =>
		Effect.flatMap(setGear(input), (saved) =>
			setupChange('set_gear', Effect.succeed(saved), saved.href)
		),

	set_body_limit: (input: LimitInput) =>
		setupChange('set_body_limit', setLimit(input), '/train/plan/limits'),

	set_exercise_target: (input: TargetInput) =>
		setupChange('set_exercise_target', setTarget(input), '/goals/exercises'),

	set_avoided_foods: (input: FoodsInput) =>
		setupChange('set_avoided_foods', setAvoidedFoods(input), '/goals/foods'),

	log_food: (input: {
		day?: string;
		name: string;
		portion?: string;
		source: string;
		calories?: number;
		proteinG?: number;
		carbsG?: number;
		fatG?: number;
		requestId?: string;
	}) => {
		const day = input.day ?? today();
		return Effect.as(
			logFood(day, {
				requestId: input.requestId ?? id(),
				name: input.name,
				portion: input.portion ?? '',
				source: input.source,
				calories: num(input.calories),
				proteinG: num(input.proteinG),
				carbsG: num(input.carbsG),
				fatG: num(input.fatG)
			}),
			{
				ok: true as const,
				message: `Logged ${clip(input.name, 60)} on ${dayLabel(day)}.`,
				href: `/food?day=${day}#diary`
			}
		);
	},

	list_supplements: () =>
		Effect.map(readSupplements, ({ items }) => ({
			ok: true as const,
			items: items.map(({ id, name, kind, often, amount, due, taken }) => ({
				id,
				name,
				kind,
				often,
				amount,
				due,
				taken: taken.map(({ id, at, servings }) => ({ id, at, servings }))
			}))
		})),

	log_supplement: (input: { id: string; servings?: number; requestId?: string }) =>
		Effect.map(
			takeSupplement(input.id, {
				requestId: input.requestId ?? id(),
				...(input.servings === undefined ? {} : { servings: input.servings })
			}),
			(taken) => ({
				ok: true as const,
				id: taken.id,
				message: takenText(taken),
				href: supplementsHref,
				undo: { tool: 'undo_supplement' as const, input: { id: taken.id }, label: 'Undo' }
			})
		),

	set_meal_share: (input: { share: number; day?: string; entryId?: string }) => {
		const day = input.day ?? today();
		return Effect.gen(function* () {
			const { entries } = yield* readDiary(day);
			const meal = entries.find(({ requestId, ofDish }) =>
				input.entryId ? requestId === input.entryId : ofDish?.share === null
			);
			if (!meal?.ofDish)
				return yield* invalid('No meal of that day waits to hear how much of it was eaten.', {});
			yield* shareMeal(day, meal.requestId, input.share);
			return {
				ok: true as const,
				message: `Logged ${shareText(input.share).toLowerCase()} of ${clip(meal.name, 60)}.`,
				href: `/food?day=${day}#diary`
			};
		});
	},

	undo_supplement: (input: { id: string }) =>
		Effect.as(untake(input.id), {
			ok: true as const,
			message: 'Taken back.',
			href: supplementsHref
		}),

	add_pantry_item: (input: {
		name?: string;
		barcode?: string;
		quantity?: number;
		unit?: string;
		location?: PantryLocation;
		expiresOn?: string;
		price?: { cents: number; amount?: number; unit?: string };
		requestId?: string;
	}) =>
		input.name || input.barcode
			? Effect.map(
					addPantryItem({
						requestId: input.requestId ?? id(),
						...(input.location ? { location: input.location } : {}),
						...(input.quantity !== undefined ? { quantity: input.quantity } : {}),
						...(input.name ? { name: input.name } : {}),
						...(input.barcode ? { barcode: input.barcode } : {}),
						...(input.unit ? { unit: input.unit } : {}),
						...(input.expiresOn ? { expiresOn: input.expiresOn } : {}),
						...(input.price ? { price: input.price } : {})
					}),
					(item) => ({
						ok: true as const,
						id: item.id,
						message: `Added ${clip(item.name, 60)} to the ${item.location}.`,
						href: '/food/pantry',
						item,
						undo: { tool: 'remove_pantry_item', input: { id: item.id }, label: 'Undo' }
					})
				)
			: Effect.fail(
					new CoachValidationError({
						message: 'Give a name or a barcode.',
						fields: { name: 'Give a name or a barcode.' }
					})
				),

	add_pantry_lines: (input: {
		lines: readonly string[];
		location?: PantryLocation;
		requestId?: string;
	}) =>
		Effect.map(
			addPantryLines({
				requestId: input.requestId ?? id(),
				lines: input.lines,
				...(input.location ? { location: input.location } : {})
			}),
			(items) => ({
				ok: true as const,
				items,
				message:
					items.length === 1
						? `Added ${clip(items[0].name, 60)} to the ${items[0].location}.`
						: `Added ${items.length} items.`,
				href: pantryHref,
				...(items.length === 1
					? {
							undo: {
								tool: 'remove_pantry_item' as const,
								input: { id: items[0].id },
								label: 'Undo'
							}
						}
					: {})
			})
		),

	list_pantry: (input: { q?: string; location?: PantryLocation }) =>
		Effect.map(listPantry, (all) => {
			const q = (input.q ?? '').trim().toLowerCase();
			const items = all.filter(
				(item) =>
					item.name.toLowerCase().includes(q) &&
					(!input.location || item.location === input.location)
			);
			return {
				ok: true as const,
				total: items.length,
				items: items.slice(0, 100).map((item) => ({
					id: item.id,
					version: item.version,
					name: clip(item.name, 120),
					quantity: item.quantity,
					approximate: item.approximate,
					unit: item.unit,
					location: item.location,
					expiresOn: item.expiresOn,
					openedOn: item.openedOn,
					leftovers: item.cookId !== null
				}))
			};
		}),

	set_pantry_amount: (input: {
		id: string;
		version: number;
		quantity: number | null;
		approximate?: boolean;
		unit?: string;
	}) =>
		Effect.map(
			updatePantryItem(input.id, {
				version: input.version,
				quantity: input.quantity,
				...(input.approximate === undefined ? {} : { approximate: input.approximate }),
				...(input.unit ? { unit: input.unit } : {})
			}),
			(item) => ({
				ok: true as const,
				id: item.id,
				item,
				message:
					item.quantity === 0
						? `${clip(item.name, 60)} ran out.`
						: `${clip(item.name, 60)}: ${amountText(item)}.`,
				href: pantryHref,
				...undoLast(item)
			})
		),

	use_pantry_item: (input: {
		id: string;
		amount?: number;
		unit?: string;
		kind: 'used' | 'threwOut';
		requestId?: string;
	}) =>
		Effect.map(
			consumePantryItem(input.id, {
				requestId: input.requestId ?? id(),
				kind: input.kind,
				...(input.amount !== undefined ? { amount: input.amount } : {}),
				...(input.unit ? { unit: input.unit } : {})
			}),
			(item) => ({
				ok: true as const,
				id: item.id,
				item,
				message:
					input.kind === 'threwOut'
						? `Threw out ${input.amount === undefined ? '' : 'some '}${clip(item.name, 60)}.`
						: item.quantity === 0
							? `${clip(item.name, 60)} is all gone.`
							: `${clip(item.name, 60)}: ${amountText(item)} left.`,
				href: pantryHref,
				...undoLast(item)
			})
		),

	eat_leftovers: (input: { id: string; servings: number; day?: string; requestId?: string }) =>
		Effect.map(
			eatLeftovers(input.id, {
				requestId: input.requestId ?? id(),
				servings: input.servings,
				...(input.day ? { day: input.day } : {})
			}),
			({ item, foodLogged }) => ({
				ok: true as const,
				id: item.id,
				item,
				foodLogged,
				message: foodLogged
					? `Logged ${clip(item.name, 60)}.`
					: `Taken from the ${item.location}. Not logged: the recipe has no nutrition.`,
				href: foodLogged ? `/food?day=${input.day ?? today()}#diary` : pantryHref,
				...undoLast(item)
			})
		),

	get_shopping_list: () =>
		Effect.map(readShopping, (lines) => ({
			ok: true as const,
			items: lines.slice(0, 100).map((line) => ({
				id: line.id,
				name: clip(line.shown, 120),
				quantity: line.quantity,
				unit: line.unit,
				buy: shopText(line).pick,
				recipe: line.recipeName ? clip(line.recipeName, 120) : null,
				ticked: line.tickedAt !== null
			}))
		})),

	add_shopping_item: (input: {
		name: string;
		quantity?: number;
		unit?: string;
		ranOut?: boolean;
		requestId?: string;
	}) =>
		Effect.map(
			addShopping({
				requestId: input.requestId ?? id(),
				name: input.name,
				...(input.quantity !== undefined ? { quantity: input.quantity } : {}),
				...(input.quantity !== undefined && input.unit ? { unit: input.unit } : {}),
				reason: input.ranOut ? 'ranOut' : 'manual'
			}),
			(line) => ({
				ok: true as const,
				id: line.id,
				line,
				message: `${clip(line.name, 60)} is on your shopping list.`,
				href: shoppingHref,
				undo: { tool: 'remove_shopping_item' as const, input: { id: line.id }, label: 'Undo' }
			})
		),

	/** Without a location it goes where the shopping list would put it, whoever ticks it. */
	tick_shopping_item: (input: { id: string; ticked: boolean; location?: PantryLocation }) =>
		Effect.map(
			!input.ticked
				? untickShopping(input.id)
				: input.location
					? tickShopping(input.id, input.location)
					: Effect.flatMap(placeOfLine(input.id), (place) => tickShopping(input.id, place)),
			(line) => ({
				ok: true as const,
				id: line.id,
				line,
				message: input.ticked
					? line.itemId
						? `${clip(line.name, 60)} is in your kitchen.`
						: `Ticked off ${clip(line.name, 60)}.`
					: `${clip(line.name, 60)} is back on the list.`,
				href: shoppingHref,
				...(input.ticked
					? {
							undo: {
								tool: 'tick_shopping_item' as const,
								input: { id: line.id, ticked: false },
								label: 'Undo'
							}
						}
					: {})
			})
		),

	add_recipe_to_shopping: (input: { recipeId?: string }, context: Context) => {
		const recipeId = input.recipeId ?? context.recipeId;
		if (!recipeId) return noRecipe();
		return Effect.map(addMissing(recipeId), ({ added, already }) => ({
			ok: true as const,
			added,
			message: added
				? `Added ${added} to your shopping list.`
				: already
					? 'Already on your shopping list.'
					: 'Nothing is missing for this recipe.',
			href: shoppingHref
		}));
	},

	get_dinners: (input: { maxMinutes?: number }) =>
		Effect.map(readDinners(input.maxMinutes ?? null), (week) => {
			const some = (food: { food: string; name: string; dishes: readonly string[] }) => ({
				food: food.food,
				name: clip(food.name, 120),
				dishes: food.dishes.slice(0, 7).map((dish) => clip(dish, 80))
			});
			return {
				ok: true as const,
				days: week.days.slice(0, 7).map(({ day, kind, dish, why, chosen, done }) => ({
					day,
					kind,
					recipeId: dish?.recipeId ?? null,
					dish: dish && clip(dish.name, 120),
					minutes: dish?.totalMinutes ?? null,
					servings: dish?.servings ?? null,
					why: clip(why),
					chosen,
					done
				})),
				buy: week.buy.slice(0, 100).map((line) => ({
					...some(line),
					buy: shopText({
						name: line.name,
						quantity: line.amount?.quantity ?? null,
						unit: line.amount?.unit ?? null,
						purchase: line.purchase
					}).pick,
					listed: line.listed
				})),
				check: week.check
					.slice(0, 100)
					.map((line) => ({ ...some(line), buy: null, listed: line.listed })),
				cost: costLines(week)
			};
		}),

	what_can_i_eat: () =>
		Effect.map(readEatNow, ({ afterWorkout, left, offers }) => ({
			ok: true as const,
			afterWorkout,
			kcalLeft: left.kcal,
			proteinLeftG: left.proteinG,
			leftAbout: left.kcalAbout || left.proteinAbout,
			offers: offers.slice(0, 12).map((offer) => ({
				kind: offer.kind,
				id: offer.id,
				name: clip(offer.name, 120),
				portion: offer.portion,
				proteinG: offer.proteinG,
				kcal: offer.kcal,
				about: offer.about,
				why: clip(offer.why),
				needs: offer.needs.slice(0, 8).map((food) => clip(food, 80))
			}))
		})),

	swap_dinner: (input: { day: string; recipeId: string; to?: string }) =>
		Effect.gen(function* () {
			const kind = yield* kindOf(input.day, input.recipeId);
			yield* input.to
				? chooseDinner(input.day, { kind: 'cook', recipeId: input.to })
				: swapDinner(input.day, input.recipeId);
			return {
				ok: true as const,
				message: 'Swapped.',
				href: dinnersHref,
				undo: {
					tool: 'choose_dinner' as const,
					input: { day: input.day, kind, recipeId: input.recipeId },
					label: 'Undo'
				}
			};
		}),

	skip_dinner: (input: { day: string; skip: boolean }) =>
		Effect.as(input.skip ? chooseDinner(input.day, { kind: 'out' }) : unchooseDinner(input.day), {
			ok: true as const,
			message: input.skip ? 'Nothing to cook that day.' : 'Here is a suggestion again.',
			href: dinnersHref,
			undo: {
				tool: 'skip_dinner' as const,
				input: { day: input.day, skip: !input.skip },
				label: 'Undo'
			}
		}),

	choose_dinner: (input: {
		day: string;
		kind: 'cook' | 'leftovers' | 'out';
		recipeId?: string;
	}) => {
		const { day, kind, recipeId } = input;
		if (kind !== 'out' && !recipeId) return noRecipe();
		return Effect.as(chooseDinner(day, kind === 'out' ? { kind } : { kind, recipeId: recipeId! }), {
			ok: true as const,
			message: 'Back as it was.',
			href: dinnersHref
		});
	},

	shop_for_dinners: (input: { foods: readonly string[]; maxMinutes?: number }) =>
		Effect.map(listForDinners(input.foods, input.maxMinutes ?? null), ({ added }) => ({
			ok: true as const,
			added,
			message: added
				? `Added ${added} ${added === 1 ? 'thing' : 'things'} to your shopping list.`
				: 'All of it was on your list already.',
			href: shoppingHref
		})),

	/** What the owner said, or that nobody knows after all. */
	set_recipe_servings: (input: { recipeId: string; servings: number | null }) =>
		Effect.gen(function* () {
			const recipe = yield* readRecipe(input.recipeId);
			yield* setServings(recipe.id, recipe.version, input.servings);
			return {
				ok: true as const,
				id: recipe.id,
				message: input.servings
					? `${clip(recipe.name, 60)} feeds ${input.servings}.`
					: `How many ${clip(recipe.name, 60)} feeds isn't known again.`,
				href: `/food/recipes/${encodeURIComponent(recipe.id)}`,
				undo: {
					tool: 'set_recipe_servings' as const,
					input: {
						recipeId: recipe.id,
						servings: recipe.servingsSaid ? recipe.servings : null
					},
					label: 'Undo'
				}
			};
		}),

	add_career_log: (
		input: { leadId?: string; text: string; requestId?: string },
		context: Context
	) => {
		const leadId = input.leadId ?? context.leadId;
		if (!leadId)
			return Effect.fail(
				new CoachValidationError({
					message: 'Open a lead or pass leadId.',
					fields: { leadId: 'Open a lead or pass leadId.' }
				})
			);
		return Effect.as(logLead(leadId, { requestId: input.requestId ?? id(), text: input.text }), {
			ok: true as const,
			message: 'Logged.',
			href: `/career?lead=${encodeURIComponent(leadId)}`
		});
	},

	complete_recipe_cook: (
		input: {
			recipeId?: string;
			servingsEaten?: number;
			share?: number;
			deductPantry: boolean;
			feeds?: number;
			scale?: number;
			again?: boolean;
			requestId?: string;
		},
		context: Context
	) => {
		const recipeId = input.recipeId ?? context.recipeId;
		if (!recipeId) return noRecipe();
		return Effect.map(
			completeCook(recipeId, {
				requestId: input.requestId ?? id(),
				...(input.servingsEaten === undefined ? {} : { servingsEaten: input.servingsEaten }),
				...(input.share === undefined ? {} : { share: input.share }),
				deductPantry: input.deductPantry,
				...(input.feeds === undefined ? {} : { feeds: input.feeds }),
				...(input.scale === undefined ? {} : { scale: input.scale }),
				...(input.again ? { again: true } : {})
			}),
			(receipt) => ({
				ok: true as const,
				message: [
					receipt.foodLogEntry?.ofDish?.share === null
						? 'In the food diary, with its numbers unknown until you say how much of the whole dish you ate.'
						: receipt.foodLogged
							? `Logged to the food diary${receipt.foodLogEntry?.source === 'estimate' ? ' as an estimate' : ''}.`
							: 'Not logged to the diary (no nutrition).',
					receipt.deductPantry
						? `${receipt.pantryDeducted.length} pantry items updated.`
						: 'Pantry left as it was.'
				].join(' '),
				href: `/food/recipes/${encodeURIComponent(recipeId)}`,
				receipt,
				foodLogged: receipt.foodLogged,
				pantryDeducted: receipt.pantryDeducted.slice(0, 30).map((p) => ({
					item: clip(p.itemName, 80),
					deducted: p.deducted,
					unit: p.unit,
					remaining: p.remaining
				}))
			})
		);
	},
	// ---- Owner-only actions (the app's forms) ----

	remove_body_weight: (input: { id: string }) =>
		Effect.as(deleteWeight(input.id), {
			ok: true as const,
			message: 'Reading removed.',
			href: '/train/body',
			undo: { tool: 'restore_body_weight', input: { id: input.id }, label: 'Undo' }
		}),

	restore_body_weight: (input: { id: string }) =>
		Effect.as(restoreWeight(input.id), {
			ok: true as const,
			message: 'Reading restored.',
			href: '/train/body'
		}),

	update_pantry_item: (
		input: Omit<PantryChanges, 'quantity' | 'unit' | 'approximate'> & {
			id: string;
			requestId?: string;
		}
	) => {
		const { id: itemId, requestId: _, ...changes } = input;
		return Effect.map(updatePantryItem(itemId, changes), (item) => ({
			ok: true as const,
			id: item.id,
			item,
			message: changes.location
				? `Moved ${clip(item.name, 60)} to the ${item.location}.`
				: `Saved ${clip(item.name, 60)}.`,
			href: `${pantryHref}/${encodeURIComponent(item.id)}`,
			...undoLast(item)
		}));
	},

	check_pantry_item: (input: { id: string; requestId?: string }) =>
		Effect.map(checkPantryItem(input.id, input.requestId ?? id()), (item) => ({
			ok: true as const,
			id: item.id,
			item,
			message: `${clip(item.name, 60)} is still there.`,
			href: pantryHref
		})),

	undo_pantry_change: (input: { event: number; requestId?: string }) =>
		Effect.map(undoPantryChange(input.event, input.requestId ?? id()), (item) => ({
			ok: true as const,
			id: item.id,
			item,
			message: item.deletedAt
				? `Undone. ${clip(item.name, 60)} isn't in your kitchen.`
				: `Undone. ${clip(item.name, 60)}: ${amountText(item)}.`,
			href: pantryHref
		})),

	undo_recipe_cook: (input: { cookId: string }) =>
		Effect.map(undoCook(input.cookId), (cook) => {
			const back = cook.taken.filter((line) => line.returned).length;
			const kept = cook.taken.flatMap((line) => line.kept ?? []);
			return {
				ok: true as const,
				id: cook.id,
				cook,
				message: [
					back
						? `Put ${back} ${back === 1 ? 'ingredient' : 'ingredients'} back.`
						: 'Taken out of the diary.',
					...kept.slice(0, 3)
				].join(' '),
				href: pantryHref
			};
		}),

	keep_leftovers: (input: {
		cookId: string;
		servings: number;
		location: PantryLocation;
		requestId?: string;
	}) =>
		Effect.map(
			keepLeftovers(input.cookId, {
				requestId: input.requestId ?? id(),
				servings: input.servings,
				location: input.location
			}),
			(item) => ({
				ok: true as const,
				id: item.id,
				item,
				message: `Kept ${amountText(item)} in the ${item.location}.`,
				href: pantryHref,
				undo: { tool: 'remove_pantry_item' as const, input: { id: item.id }, label: 'Undo' }
			})
		),

	remove_shopping_item: (input: { id: string }) =>
		Effect.as(removeShopping(input.id), {
			ok: true as const,
			message: 'Off your shopping list.',
			href: shoppingHref,
			undo: { tool: 'restore_shopping_item', input: { id: input.id }, label: 'Undo' }
		}),

	restore_shopping_item: (input: { id: string }) =>
		Effect.as(restoreShopping(input.id), {
			ok: true as const,
			message: 'Back on your shopping list.',
			href: shoppingHref
		}),

	correct_training_set: (input: SetInput & { id: string; version: number }) =>
		Effect.map(correctSet(input.id, { version: input.version, ...setFields(input) }), (set) => ({
			ok: true as const,
			id: set.id,
			set,
			message: 'Set corrected.',
			href: '/train'
		})),

	remove_training_set: (input: { id: string }) =>
		Effect.as(removeSet(input.id), {
			ok: true as const,
			message: 'Set removed.',
			href: '/train',
			undo: { tool: 'restore_training_set', input: { id: input.id }, label: 'Undo' }
		}),

	restore_training_set: (input: { id: string }) =>
		Effect.as(restoreSet(input.id), {
			ok: true as const,
			message: 'Set restored.',
			href: '/train'
		}),

	undo_workout_round: (input: { id: string; sets: readonly string[] }) =>
		Effect.as(undoRound(input.id, input.sets), {
			ok: true as const,
			message: 'Taken back.',
			href: workoutHref(input.id)
		}),

	correct_logged_weights: (input: {
		place: string;
		changes: readonly {
			sets: readonly { id: string; version: number }[];
			weight: number | null;
			unit: 'lb' | 'kg';
		}[];
		workout: boolean;
	}) =>
		Effect.map(
			correctGear({
				place: input.place,
				changes: input.changes.map(({ sets, weight, unit }) => ({
					sets,
					to: weight === null ? null : { weight, unit }
				})),
				workout: input.workout
			}),
			({ sets }) => ({
				ok: true as const,
				message: `${sets.length === 1 ? '1 set' : `${sets.length} sets`} corrected.`,
				href: '/train/history',
				sets
			})
		),

	reopen_workout: (input: { id: string }) =>
		Effect.as(reopenSession(input.id), {
			ok: true as const,
			message: 'The workout is in progress again.',
			href: `/train/workout?session=${encodeURIComponent(input.id)}`
		}),

	remove_workout: (input: { id: string }) =>
		Effect.as(removeSession(input.id), {
			ok: true as const,
			message: 'Workout removed.',
			href: '/train',
			undo: { tool: 'restore_workout', input: { id: input.id }, label: 'Undo' }
		}),

	restore_workout: (input: { id: string }) =>
		Effect.as(restoreSession(input.id), {
			ok: true as const,
			message: 'Workout restored.',
			href: `/train/workout?session=${encodeURIComponent(input.id)}`
		}),

	remove_pantry_item: (input: { id: string }) =>
		Effect.as(removePantryItem(input.id), {
			ok: true as const,
			message: 'Removed.',
			href: '/food/pantry',
			undo: { tool: 'restore_pantry_item', input: { id: input.id }, label: 'Undo' }
		}),

	restore_pantry_item: (input: { id: string }) =>
		Effect.as(restorePantryItem(input.id), {
			ok: true as const,
			message: 'Restored.',
			href: '/food/pantry'
		}),

	add_career_lead: (input: {
		company: string;
		role: string;
		next?: string;
		dueOn?: string;
		requestId?: string;
	}) =>
		Effect.map(
			createLead({
				requestId: input.requestId ?? id(),
				company: input.company,
				role: input.role,
				stage: 'sourced',
				...(input.next
					? { nextStep: { text: input.next, dueOn: input.dueOn ?? today(), time: null } }
					: {})
			}),
			(lead) => ({
				ok: true as const,
				id: lead.id,
				message: 'Lead added.',
				href: `/career?lead=${encodeURIComponent(lead.id)}`
			})
		),

	set_career_stage: (input: {
		leadId: string;
		version: number;
		stage: (typeof careerStages)[number];
	}) =>
		Effect.as(updateLead(input.leadId, { version: input.version, stage: input.stage }), {
			ok: true as const,
			id: input.leadId,
			message: 'Stage changed.',
			href: `/career?lead=${encodeURIComponent(input.leadId)}`
		}),

	set_career_next_step: (input: {
		leadId: string;
		version: number;
		text?: string;
		dueOn?: string;
		time?: string;
	}) =>
		Effect.as(
			updateLead(input.leadId, {
				version: input.version,
				nextStep: input.text
					? { text: input.text, dueOn: input.dueOn ?? today(), time: input.time ?? null }
					: null
			}),
			{
				ok: true as const,
				id: input.leadId,
				message: input.text ? 'Next step saved.' : 'Next step cleared.',
				href: `/career?lead=${encodeURIComponent(input.leadId)}`
			}
		),

	complete_career_step: (input: { leadId: string; text: string; requestId?: string }) =>
		Effect.as(
			completeStep(input.leadId, { requestId: input.requestId ?? id(), text: input.text }),
			{
				ok: true as const,
				id: input.leadId,
				message: 'Step done.',
				href: `/career?lead=${encodeURIComponent(input.leadId)}`
			}
		),

	/** `requestId` is the one the step was finished with. */
	reopen_career_step: (input: {
		leadId: string;
		dueOn: string;
		time?: string;
		requestId?: string;
	}) =>
		Effect.as(
			reopenStep(input.leadId, {
				requestId: input.requestId ?? '',
				dueOn: input.dueOn,
				time: input.time ?? null
			}),
			{
				ok: true as const,
				id: input.leadId,
				message: 'Step is next again.',
				href: `/career?lead=${encodeURIComponent(input.leadId)}`
			}
		),

	delete_career_lead: (input: { leadId: string }) =>
		Effect.as(deleteLead(input.leadId), {
			ok: true as const,
			id: input.leadId,
			message: 'Lead deleted.',
			href: `/career?deleted=${encodeURIComponent(input.leadId)}`,
			undo: { tool: 'restore_career_lead', input: { leadId: input.leadId }, label: 'Undo' }
		}),

	restore_career_lead: (input: { leadId: string }) =>
		Effect.as(restoreLead(input.leadId), {
			ok: true as const,
			id: input.leadId,
			message: 'Lead restored.',
			href: `/career?lead=${encodeURIComponent(input.leadId)}`
		}),

	discard_money_change: (input: { id: string }) =>
		Effect.flatMap(discardChange(input.id), (refused) =>
			refused
				? Effect.fail(moneyError(refused))
				: Effect.succeed({
						ok: true as const,
						message: 'Change discarded.',
						href: '/money/sync',
						undo: { tool: 'restore_money_change', input: { id: input.id }, label: 'Undo' }
					})
		),

	restore_money_change: (input: { id: string }) =>
		Effect.flatMap(restoreChange(input.id), (refused) =>
			refused
				? Effect.fail(moneyError(refused))
				: Effect.succeed({
						ok: true as const,
						message: 'Change restored. It waits to sync again.',
						href: '/money/sync'
					})
		),

	/** A cash expense: kept here, in no figure, until the owner picks account, payee and category. */
	add_cash_entry: (input: {
		amountCents: number;
		memo?: string;
		spentOn?: string;
		requestId?: string;
	}) =>
		Effect.flatMap(
			addCash({
				requestId: input.requestId ?? id(),
				amountCents: input.amountCents,
				...(input.memo ? { memo: input.memo } : {}),
				...(input.spentOn ? { spentOn: input.spentOn } : {})
			}),
			(result) => {
				if (result.kind !== 'needsDetails' && result.kind !== 'applied')
					return Effect.fail(moneyError(result));
				const entryId = result.change?.id;
				return Effect.succeed({
					ok: true as const,
					...(entryId ? { id: entryId } : {}),
					message: `Saved ${cashText({ amountCents: input.amountCents, memo: input.memo ?? null })}. Pick its account, payee and category in Money to send it to your budget.`,
					href: '/money/sync',
					...(entryId
						? {
								undo: {
									tool: 'discard_money_change' as const,
									input: { id: entryId },
									label: 'Undo'
								}
							}
						: {})
				});
			}
		),

	complete_cash_entry: (input: {
		id: string;
		accountId: string;
		payee: string;
		categoryKind: 'category' | 'ready-to-assign';
		categoryId?: string;
	}) => {
		if (input.categoryKind === 'category' && !input.categoryId)
			return invalid('Choose a category.', { categoryId: 'Choose a category.' });
		return Effect.flatMap(
			completeCash(input.id, {
				accountId: input.accountId,
				payee: input.payee,
				categoryKind: input.categoryKind,
				...(input.categoryKind === 'category' ? { categoryId: input.categoryId } : {})
			}),
			(result) =>
				result.kind === 'applied'
					? Effect.succeed({
							ok: true as const,
							id: input.id,
							message: 'Sent to your budget.',
							href: '/money'
						})
					: result.kind === 'waitingToSync'
						? Effect.succeed({
								ok: true as const,
								id: input.id,
								message: result.message,
								href: '/money/sync'
							})
						: Effect.fail(moneyError(result))
		);
	},

	set_pantry_price: (input: {
		id: string;
		cents: number;
		amount?: number;
		unit?: string;
		requestId?: string;
	}) =>
		Effect.map(
			setPantryPrice(input.id, {
				requestId: input.requestId ?? id(),
				cents: input.cents,
				...(input.amount !== undefined ? { amount: input.amount } : {}),
				...(input.unit ? { unit: input.unit } : {})
			}),
			(item) => ({
				ok: true as const,
				id: item.id,
				item,
				message: `Price saved for ${clip(item.name, 60)}.`,
				href: `${pantryHref}/${encodeURIComponent(item.id)}`
			})
		),

	link_ingredient_food: (input: { ingredientId: string; fdcId: number }) =>
		Effect.map(linkIngredient(input.ingredientId, input.fdcId), (detail) => ({
			ok: true as const,
			id: detail.id,
			message: `${clip(detail.name, 60)} now uses ${clip(detail.link?.food.description ?? 'that food', 80)}.`,
			href: `/food/ingredients/${encodeURIComponent(detail.id)}`
		})),

	reject_ingredient_food: (input: { ingredientId: string; fdcId: number }) =>
		Effect.map(rejectIngredientFood(input.ingredientId, input.fdcId), (detail) => ({
			ok: true as const,
			id: detail.id,
			message: "Won't be offered again.",
			href: `/food/ingredients/${encodeURIComponent(detail.id)}`
		})),

	load_usda_source: (input: {
		source: 'fdcFoundation' | 'fdcSrLegacy';
		version: number;
		requestId?: string;
	}) =>
		Effect.as(loadUsdaSource(input.source, input.version, input.requestId ?? id()), {
			ok: true as const,
			message: 'Loading on the coach server. This page shows its progress.',
			href: '/food/ingredients'
		})
} satisfies Record<ActionName, Handler>;

/** Page-only helpers: the confirm dialog's preview. Not actions, never offered to agents. */
const internal = {
	/** What "I cooked this" will touch, shown in the confirm dialog (outside the agent's context). */
	preview_recipe_cook: (input: { recipeId: string; scale?: number }) =>
		Effect.map(readCookRecipe(input.recipeId, '1', input.scale), (recipe) => ({
			ok: true as const,
			name: clip(recipe.name, 120),
			scale: recipe.scale,
			canLogFood: recipe.canLogFood,
			pantry: recipe.ingredients
				.filter((i) => i.pantry.status !== 'notCounted')
				.slice(0, 30)
				.map((i) => ({
					// As written, unless more or less of it was made.
					line: clip(
						recipe.scale !== 1 && i.amount && i.item
							? `${measuredText(i.amount)} ${i.item}`
							: i.line,
						120
					),
					status: i.pantry.status
				}))
		}))
};
type InternalName = keyof typeof internal;

const isAction = (name: string): name is ActionName => Object.hasOwn(handlers, name);
const isInternal = (name: string): name is InternalName => Object.hasOwn(internal, name);

const invalid = (message: string, fields: Record<string, string> = {}, code?: string) =>
	Effect.fail(new CoachValidationError({ message, fields, ...(code ? { code } : {}) }));

export type InvokeOptions = {
	context?: Context;
	/**
	 * The owner confirmed this exact call: the in-app confirm dialog, or their own form submit.
	 * Without it a `confirm` action changes nothing and answers `confirmation_required`.
	 */
	confirmed?: boolean;
};

/**
 * Runs one action: decode with its schema (the JSON Schema an agent saw), fill `requestId`,
 * apply the tier, then the handler. Page-only helpers (previews, Undo) run here too.
 */
export function invokeAction(
	name: string,
	input: unknown,
	options: InvokeOptions = {}
): Effect.Effect<ActionResult, CoachError, CoachApi> {
	const context = options.context ?? {};
	if (isAction(name)) {
		const decoded = decodeInput(name, input);
		if (decoded._tag === 'Failure') {
			const schemaError = Cause.findErrorOption(decoded.cause);
			return Option.isSome(schemaError)
				? Effect.fail(validationError(schemaError.value))
				: invalid('Check the input.');
		}
		const value: Record<string, unknown> = { ...(decoded.value as Record<string, unknown>) };
		const spec = actions[name];
		if (spec.tier !== 'read') value.requestId ??= id();
		if (spec.tier === 'confirm' && !options.confirmed)
			return invalid(
				`${spec.title}: the owner confirms this in the app first.`,
				{},
				'confirmation_required'
			);
		const run = handlers[name] as unknown as (
			i: unknown,
			c: Context
		) => Effect.Effect<ActionResult, CoachError, CoachApi>;
		return run(value, context);
	}
	if (isInternal(name)) {
		const target = (input as { id?: unknown; recipeId?: unknown; scale?: unknown } | null) ?? {};
		const key =
			typeof target.id === 'string'
				? target.id
				: typeof target.recipeId === 'string'
					? target.recipeId
					: null;
		if (!key || key.length > 120) return invalid('Missing id.');
		const run = internal[name] as (i: {
			id: string;
			recipeId: string;
			scale?: number;
		}) => Effect.Effect<ActionResult, CoachError, CoachApi>;
		return run({
			id: key,
			recipeId: key,
			...(typeof target.scale === 'number' ? { scale: target.scale } : {})
		});
	}
	return invalid(`Unknown action ${clip(name, 40)}.`, {}, 'unknown_action');
}
