/**
 * The action layer's contract and safety tests (tech design §5.4; tech-design-voice §7):
 * - every action has a strict Draft 2020-12 JSON Schema with a description inside its budget;
 * - its literal sets match the API contracts, and a sample input becomes the same `/v1` call the
 *   forms make; read actions' outputs decode from the API's own payloads;
 * - writes always carry a `requestId`; `confirm` actions never run without the owner, on the
 *   server (`invokeAction`) or in the page (`ActionExecutor`: one dialog at a time, trusted
 *   Confirm only, abort and queue timeout).
 */
import { assert, describe, it } from '@effect/vitest';
import { Effect, Schema } from 'effect';
import { meals as recipeMeals } from '#lib/recipes.js';
import { stages as apiStages } from '#lib/server/contracts/career.js';
import {
	foodSources as apiFoodSources,
	pantryLocations as apiPantryLocations
} from '#lib/server/contracts/food.js';
import { Agenda, blockStates as apiBlockStates } from '#lib/server/contracts/today.js';
import { fakeCoachApi, json, type Seen } from '#lib/server/effect/testing.js';
import {
	actionNames,
	actions,
	AgendaOutput,
	agentActions,
	blockStates,
	careerStages,
	decodeInput,
	foodSources,
	jsonSchema,
	meals,
	pantryLocations,
	type ActionName
} from './catalog.js';
import { createExecutor, type ActionReply, type ExecutorDeps } from './executor.js';
import { invokeAction } from './handlers.server.js';
import diaryFixture from '../../../crates/coach-server/tests/fixtures/contracts/nutrition-diary.json';
import eatNowFixture from '../../../crates/coach-server/tests/fixtures/contracts/eat-now.json';
import exerciseFixture from '../../../crates/coach-server/tests/fixtures/contracts/fitness-exercise.json';
import dinnersFixture from '../../../crates/coach-server/tests/fixtures/contracts/dinners.json';
import planFixture from '../../../crates/coach-server/tests/fixtures/contracts/fitness-plan.json';
import goalFixture from '../../../crates/coach-server/tests/fixtures/contracts/goals.json';
import recipeFixture from '../../../crates/coach-server/tests/fixtures/contracts/recipe.json';
import setupFixture from '../../../crates/coach-server/tests/fixtures/contracts/setup.json';
import supplementsFixture from '../../../crates/coach-server/tests/fixtures/contracts/supplements.json';

const uuid = '6f2b7d4e-1c2a-4b8e-9f00-aa11bb22cc33';

/** A valid input per action, and the `/v1` call it must make. */
const samples: Record<
	ActionName,
	{ input: Record<string, unknown>; method: string; path: RegExp; body?: string[] }
> = {
	get_today_agenda: { input: {}, method: 'GET', path: /^\/v1\/schedule\/day$/ },
	suggest_recipes: {
		input: { meal: 'dinner', limit: 3 },
		method: 'GET',
		path: /^\/v1\/recipes\/suggest\?meal=dinner&limit=3$/
	},
	mark_schedule_block_done: {
		input: { id: 'fitness:2026-12-10:workout', done: true },
		method: 'PUT',
		path: /^\/v1\/schedule\/blocks\/fitness%3A2026-12-10%3Aworkout\/done$/
	},
	log_training_set: {
		input: { exerciseId: 'barbell-squat', reps: 8, loadLb: 135, rpe: 8.5 },
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/sets$/,
		body: ['requestId', 'exerciseId', 'reps', 'loadLb', 'rpe']
	},
	log_workout_round: {
		input: {
			sets: [
				{ exerciseId: 'goblet-squat', reps: 10, loadLb: 15 },
				{ exerciseId: 'dead-bug', reps: 10 }
			],
			workoutSessionId: uuid
		},
		method: 'POST',
		path: new RegExp(`^/v1/fitness/plan/sessions/${uuid}/sets$`),
		body: ['sets']
	},
	pause_workout: { input: {}, method: 'POST', path: /^\/v1\/fitness\/plan\/sessions\/w1\/pause$/ },
	resume_workout: {
		input: {},
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/sessions\/w1\/go-on$/
	},
	start_rest: { input: {}, method: 'POST', path: /^\/v1\/fitness\/plan\/sessions\/w1\/rest$/ },
	end_rest: { input: {}, method: 'DELETE', path: /^\/v1\/fitness\/plan\/sessions\/w1\/rest$/ },
	set_rest_length: {
		input: { seconds: 90 },
		method: 'PUT',
		path: /^\/v1\/fitness\/plan\/sessions\/w1\/rest$/,
		body: ['seconds']
	},
	log_body_weight: {
		input: { weightLb: 181.44 },
		method: 'POST',
		path: /^\/v1\/body\/weight$/,
		body: ['requestId', 'weightLb', 'source']
	},
	get_setup: { input: {}, method: 'GET', path: /^\/v1\/setup$/ },
	set_training_profile: {
		input: { days: ['mon', 'thu'], pullUps: null },
		method: 'PUT',
		path: /^\/v1\/fitness\/plan$/
	},
	set_gear: {
		input: { gear: 'kettlebell', weights: [{ weight: 35, unit: 'lb', count: 2 }] },
		method: 'PUT',
		path: /^\/v1\/fitness\/plan$/
	},
	set_body_limit: {
		input: { area: 'knee', care: 'modify' },
		method: 'PUT',
		path: /^\/v1\/fitness\/plan$/
	},
	set_exercise_target: {
		input: { exerciseId: 'pullups', reps: 10, by: '2027-06-01' },
		method: 'PUT',
		path: /^\/v1\/fitness\/plan$/
	},
	set_avoided_foods: { input: { add: ['peanuts'] }, method: 'PUT', path: /^\/v1\/goals$/ },
	log_food: {
		input: {
			day: '2026-12-10',
			name: 'Apple',
			portion: '1 medium',
			source: 'estimate',
			calories: 95
		},
		method: 'POST',
		path: /^\/v1\/nutrition\/diary\/2026-12-10$/,
		body: ['requestId', 'name', 'portion', 'source', 'calories', 'proteinG', 'carbsG', 'fatG']
	},
	list_supplements: { input: {}, method: 'GET', path: /^\/v1\/supplements$/ },
	log_supplement: {
		input: { id: 'shake-1', servings: 0.5 },
		method: 'POST',
		path: /^\/v1\/supplements\/shake-1\/taken$/,
		body: ['requestId', 'servings']
	},
	set_meal_share: {
		input: { share: 0.5, day: '2026-07-12', entryId: 'cook:pretend' },
		method: 'POST',
		path: /^\/v1\/nutrition\/diary\/2026-07-12\/cook%3Apretend\/share$/
	},
	undo_supplement: {
		input: { id: uuid },
		method: 'DELETE',
		path: new RegExp(`^/v1/supplements/taken/${uuid}$`)
	},
	add_pantry_item: {
		input: { name: 'Eggs', quantity: 12, unit: 'each', location: 'fridge' },
		method: 'POST',
		path: /^\/v1\/pantry$/,
		body: ['requestId', 'location', 'quantity', 'name', 'unit']
	},
	add_pantry_lines: {
		input: { lines: ['2 cans black beans', 'Rice'], location: 'pantry' },
		method: 'POST',
		path: /^\/v1\/pantry\/lines$/,
		body: ['requestId', 'lines', 'location']
	},
	add_career_log: {
		input: { leadId: 'northwind', text: 'Sent the follow-up' },
		method: 'POST',
		path: /^\/v1\/career\/northwind\/log$/,
		body: ['requestId', 'text']
	},
	complete_recipe_cook: {
		input: { recipeId: 'pollo-guisado', servingsEaten: 1, deductPantry: false },
		method: 'POST',
		path: /^\/v1\/cooking\/recipes\/pollo-guisado\/complete$/,
		body: ['requestId', 'servingsEaten', 'deductPantry']
	},
	remove_body_weight: { input: { id: 'w1' }, method: 'DELETE', path: /^\/v1\/body\/weight\/w1$/ },
	restore_body_weight: {
		input: { id: 'w1' },
		method: 'POST',
		path: /^\/v1\/body\/weight\/w1\/restore$/
	},
	list_pantry: { input: { q: 'egg' }, method: 'GET', path: /^\/v1\/pantry$/ },
	set_pantry_amount: {
		input: { id: 'p1', version: 2, quantity: null },
		method: 'PATCH',
		path: /^\/v1\/pantry\/p1$/,
		body: ['version', 'quantity']
	},
	use_pantry_item: {
		input: { id: 'p1', amount: 2, kind: 'threwOut' },
		method: 'POST',
		path: /^\/v1\/pantry\/p1\/consume$/,
		body: ['requestId', 'amount', 'kind']
	},
	eat_leftovers: {
		input: { id: 'p1', servings: 1 },
		method: 'POST',
		path: /^\/v1\/pantry\/p1\/eat$/,
		body: ['requestId', 'servings']
	},
	get_shopping_list: { input: {}, method: 'GET', path: /^\/v1\/shopping$/ },
	add_shopping_item: {
		input: { name: 'Milk', quantity: 2, unit: 'carton', ranOut: true },
		method: 'POST',
		path: /^\/v1\/shopping$/,
		body: ['requestId', 'name', 'quantity', 'unit', 'reason']
	},
	tick_shopping_item: {
		input: { id: 's1', ticked: true, location: 'fridge' },
		method: 'POST',
		path: /^\/v1\/shopping\/s1\/tick$/,
		body: ['location']
	},
	get_dinners: {
		input: { maxMinutes: 30 },
		method: 'GET',
		path: /^\/v1\/dinners\?minutes=30$/
	},
	what_can_i_eat: { input: {}, method: 'GET', path: /^\/v1\/eat-now$/ },
	swap_dinner: {
		input: { day: '2026-12-31', recipeId: 'stew' },
		method: 'POST',
		path: /^\/v1\/dinners\/2026-12-31\/swap$/,
		body: ['recipeId']
	},
	skip_dinner: {
		input: { day: '2026-12-31', skip: true },
		method: 'PUT',
		path: /^\/v1\/dinners\/2026-12-31$/,
		body: ['kind']
	},
	choose_dinner: {
		input: { day: '2026-12-31', kind: 'leftovers', recipeId: 'stew' },
		method: 'PUT',
		path: /^\/v1\/dinners\/2026-12-31$/,
		body: ['kind', 'recipeId']
	},
	shop_for_dinners: {
		input: { foods: ['onion'], maxMinutes: 45 },
		method: 'POST',
		path: /^\/v1\/dinners\/list$/,
		body: ['foods', 'minutes']
	},
	set_recipe_servings: {
		input: { recipeId: 'stew', servings: 4 },
		method: 'PATCH',
		path: /^\/v1\/recipes\/stew$/,
		body: ['version', 'servings']
	},
	add_recipe_to_shopping: {
		input: { recipeId: 'pollo-guisado' },
		method: 'POST',
		path: /^\/v1\/shopping\/recipes\/pollo-guisado$/
	},
	update_pantry_item: {
		input: { id: 'p1', version: 2, location: 'freezer', expiresOn: null },
		method: 'PATCH',
		path: /^\/v1\/pantry\/p1$/,
		body: ['version', 'location', 'expiresOn']
	},
	check_pantry_item: {
		input: { id: 'p1' },
		method: 'POST',
		path: /^\/v1\/pantry\/p1\/check$/,
		body: ['requestId']
	},
	undo_pantry_change: {
		input: { event: 7 },
		method: 'POST',
		path: /^\/v1\/pantry\/events\/7\/undo$/,
		body: ['requestId']
	},
	undo_recipe_cook: {
		input: { cookId: 'cook-1' },
		method: 'POST',
		path: /^\/v1\/cooking\/cooks\/cook-1\/undo$/
	},
	keep_leftovers: {
		input: { cookId: 'cook-1', servings: 2, location: 'fridge' },
		method: 'POST',
		path: /^\/v1\/cooking\/cooks\/cook-1\/leftovers$/,
		body: ['requestId', 'servings', 'location']
	},
	remove_shopping_item: { input: { id: 's1' }, method: 'DELETE', path: /^\/v1\/shopping\/s1$/ },
	restore_shopping_item: {
		input: { id: 's1' },
		method: 'POST',
		path: /^\/v1\/shopping\/s1\/restore$/
	},
	correct_training_set: {
		input: { id: uuid, version: 1, reps: 10, loadKg: 22.5, side: 'left' },
		method: 'PUT',
		path: new RegExp(`^/v1/fitness/plan/sets/${uuid}$`),
		body: ['version', 'reps', 'loadKg', 'side', 'rpe']
	},
	remove_training_set: {
		input: { id: uuid },
		method: 'DELETE',
		path: new RegExp(`^/v1/fitness/plan/sets/${uuid}$`)
	},
	restore_training_set: {
		input: { id: uuid },
		method: 'POST',
		path: new RegExp(`^/v1/fitness/plan/sets/${uuid}/restore$`)
	},
	undo_workout_round: {
		input: { id: 'w1', sets: [uuid] },
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/sessions\/w1\/undo$/,
		body: ['sets']
	},
	correct_logged_weights: {
		input: {
			place: 'home',
			changes: [{ sets: [{ id: uuid, version: 1 }], weight: 15, unit: 'lb' }],
			workout: true
		},
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/gear\/correct$/,
		body: ['place', 'changes', 'workout']
	},
	reopen_workout: {
		input: { id: 'w1' },
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/sessions\/w1\/reopen$/
	},
	remove_workout: {
		input: { id: 'w1' },
		method: 'DELETE',
		path: /^\/v1\/fitness\/plan\/sessions\/w1$/
	},
	restore_workout: {
		input: { id: 'w1' },
		method: 'POST',
		path: /^\/v1\/fitness\/plan\/sessions\/w1\/restore$/
	},
	remove_pantry_item: { input: { id: 'p1' }, method: 'DELETE', path: /^\/v1\/pantry\/p1$/ },
	restore_pantry_item: { input: { id: 'p1' }, method: 'POST', path: /^\/v1\/pantry\/p1\/restore$/ },
	add_career_lead: {
		input: { company: 'Northwind', role: 'Developer', next: 'Apply' },
		method: 'POST',
		path: /^\/v1\/career$/,
		body: ['requestId', 'company', 'role', 'stage', 'nextStep']
	},
	set_career_stage: {
		input: { leadId: 'northwind', version: 3, stage: 'screen' },
		method: 'PATCH',
		path: /^\/v1\/career\/northwind$/,
		body: ['version', 'stage']
	},
	set_career_next_step: {
		input: { leadId: 'northwind', version: 3, text: 'Call', dueOn: '2026-12-11' },
		method: 'PATCH',
		path: /^\/v1\/career\/northwind$/,
		body: ['version', 'nextStep']
	},
	complete_career_step: {
		input: { leadId: 'northwind', text: 'Call' },
		method: 'POST',
		path: /^\/v1\/career\/northwind\/done$/,
		body: ['requestId', 'text']
	},
	reopen_career_step: {
		input: { leadId: 'northwind', dueOn: '2026-12-10', time: '10:30', requestId: uuid },
		method: 'POST',
		path: /^\/v1\/career\/northwind\/reopen$/,
		body: ['requestId', 'dueOn', 'time']
	},
	delete_career_lead: {
		input: { leadId: 'northwind' },
		method: 'DELETE',
		path: /^\/v1\/career\/northwind$/
	},
	restore_career_lead: {
		input: { leadId: 'northwind' },
		method: 'POST',
		path: /^\/v1\/career\/northwind\/restore$/
	},
	discard_money_change: {
		input: { id: 'c1' },
		method: 'DELETE',
		path: /^\/v1\/money\/outbox\/c1$/
	},
	restore_money_change: {
		input: { id: 'c1' },
		method: 'POST',
		path: /^\/v1\/money\/outbox\/c1\/restore$/
	},
	add_cash_entry: {
		input: { amountCents: 640, memo: 'coffee', spentOn: '2026-12-09' },
		method: 'POST',
		path: /^\/v1\/money\/cash$/,
		body: ['requestId', 'amountCents', 'memo', 'spentOn']
	},
	complete_cash_entry: {
		input: { id: 'c1', accountId: 'checking', payee: 'Cafe', categoryKind: 'ready-to-assign' },
		method: 'PUT',
		path: /^\/v1\/money\/outbox\/c1\/details$/,
		body: ['accountId', 'payee', 'categoryKind']
	},
	set_pantry_price: {
		input: { id: 'p1', cents: 129, amount: 6, unit: 'oz' },
		method: 'POST',
		path: /^\/v1\/pantry\/p1\/price$/,
		body: ['requestId', 'cents', 'amount', 'unit']
	},
	link_ingredient_food: {
		input: { ingredientId: 'garlic', fdcId: 1104647 },
		method: 'PUT',
		path: /^\/v1\/ingredients\/garlic\/fdc$/,
		body: ['fdcId']
	},
	reject_ingredient_food: {
		input: { ingredientId: 'garlic', fdcId: 1104647 },
		method: 'PUT',
		path: /^\/v1\/ingredients\/garlic\/fdc\/rejections\/1104647$/
	},
	load_usda_source: {
		input: { source: 'fdcSrLegacy', version: 1 },
		method: 'POST',
		path: /^\/v1\/library\/refresh$/,
		body: ['requestId', 'sources']
	}
};

const agenda = {
	clock: '09:15',
	blocks: [
		{
			id: 'fitness:2026-12-10:workout',
			source: 'fitness',
			area: 'fitness',
			title: 'Workout · Home · 45 min',
			reason: 'Muscle growth',
			done: false,
			kind: 'block',
			start: 'All day',
			minutes: null,
			state: 'due',
			action: { label: 'Open workout', href: '/train' }
		}
	],
	nextActionId: 'fitness:2026-12-10:workout',
	nextActionWhen: 'now',
	remaining: 1,
	hasCurrent: false,
	failedSources: [],
	evening: null,
	beforeBed: [],
	ideas: [],
	ahead: null
};

const lead = { id: 'northwind', version: 4 };
/** An outbox item, as `/v1/money/cash` and the details call answer with it. */
const change = {
	id: 'c1',
	operation: 'addTransaction',
	state: 'needsDetails',
	outcomeUnknown: false,
	method: 'POST',
	path: 'transactions',
	body: { date: '2026-12-09', amountMilliunits: -6400, memo: 'coffee' },
	ifMatch: null,
	attempts: 0,
	lastAttemptAt: null,
	lastError: null,
	reason: null,
	problem: null,
	createdAt: '2026-12-10T10:00:00Z',
	appliedAt: null,
	discardedAt: null
};
const item = {
	id: 'p1',
	gtin: null,
	name: 'Eggs',
	quantity: 12,
	foodKey: 'egg',
	approximate: false,
	each: null,
	openedOn: null,
	cookId: null,
	updatedAt: '2026-12-10T09:00:00.000Z',
	addedAt: '2026-12-01T12:00:00.000Z',
	seenAt: '2026-12-01T12:00:00.000Z',
	lastEvent: 7,
	deletedAt: null,
	unit: 'each',
	location: 'fridge',
	expiresOn: null,
	version: 1,
	price: null
};

const line = {
	id: 's1',
	name: 'Milk',
	shown: 'Milk',
	said: null,
	foodKey: 'milk',
	quantity: 2,
	unit: 'carton',
	reason: 'ranOut',
	recipeName: null,
	recipeId: null,
	createdAt: '2026-12-01T12:00:00.000Z',
	tickedAt: null,
	itemId: null,
	version: 1
};
const cook = {
	id: 'cook-1',
	recipeId: 'pollo-guisado',
	recipeName: 'Pollo guisado',
	startedAt: '2026-12-01T12:00:00.000Z',
	finishedAt: '2026-12-01T13:00:00.000Z',
	abandonedAt: null,
	undoneAt: '2026-12-01T14:00:00.000Z',
	receipt: null,
	taken: [],
	inDiary: false,
	leftoversUsed: false
};
const set = {
	id: uuid,
	version: 2,
	kind: 'work',
	side: 'left',
	reps: 10,
	durationSec: null,
	loadLb: 49.6,
	loadKg: 22.5,
	loadMode: null,
	rpe: null,
	performedAt: '2026-12-01T12:00:00Z',
	workoutSessionId: null
};
const session = {
	id: 'w1',
	version: 3,
	startedAt: '2026-12-01T12:00:00.000Z',
	finishedAt: null,
	pausedSec: 0,
	logged: [],
	workout: {
		title: 'Upper body',
		dayType: 'upper',
		locationId: 'home',
		locationName: 'Home',
		minutes: 30,
		includeWarmup: true,
		exercises: [],
		changes: [],
		canLower: [],
		weighted: [],
		watchTip: false
	}
};

/** Fake API answers good enough for each action to succeed. */
const answer = (seen: Seen) => {
	const path = new URL(seen.url).pathname;
	if (path === '/v1/schedule/day') return json(agenda);
	if (path === '/v1/fitness/plan/sessions') return json(session);
	if (/\/sessions\/[^/]+\/(reopen|restore|pause|go-on|rest|sets|undo)$/.test(path))
		return json(session);
	if (path === '/v1/fitness/plan' && seen.method === 'GET') return json(planFixture);
	if (path === '/v1/goals' && seen.method === 'GET') return json(goalFixture);
	if (path === '/v1/setup' || path === '/v1/setup/marks') return json(setupFixture);
	if (path.startsWith('/v1/fitness/exercises/')) return json(exerciseFixture);
	if (path === '/v1/dinners') return json(dinnersFixture);
	if (path === '/v1/dinners/list') return json({ added: 2, already: 0 });
	if (path === '/v1/pantry/past')
		return json([
			{
				foodKey: 'milk',
				name: 'Milk',
				quantity: 1,
				unit: 'carton',
				location: 'freezer',
				productId: null,
				addedAt: '2026-11-01T12:00:00.000Z',
				inKitchen: false
			}
		]);
	if (path === '/v1/recipes/stew') return json({ ...recipeFixture, id: 'stew', version: 3 });
	if (path === '/v1/nutrition/diary/2026-07-12') {
		const ofDish = {
			calories: 1900,
			proteinG: 120,
			carbsG: null,
			fatG: null,
			share: null,
			usual: null
		};
		const [meal] = diaryFixture.entries;
		return json({ ...diaryFixture, entries: [{ ...meal, requestId: 'cook:pretend', ofDish }] });
	}
	if (path === '/v1/eat-now') return json(eatNowFixture);
	if (path === '/v1/supplements') return json(supplementsFixture);
	if (path.endsWith('/taken'))
		return json({
			id: uuid,
			name: 'Sample shake',
			amount: '0.5 servings',
			at: '2026-12-10T08:10:00.000-05:00',
			inDiary: true,
			already: false
		});
	if (path === '/v1/recipes/suggest')
		return json({
			day: '2026-12-10',
			meal: 'dinner',
			leftOut: 0,
			total: 0,
			limit: 3,
			offset: 0,
			nextOffset: null,
			remaining: { kcal: null, proteinG: null, about: false },
			items: []
		});
	if (/^\/v1\/career\/[^/]+\/(done|reopen)$/.test(path))
		return json({ id: 'northwind', version: 3 });
	if (/^\/v1\/schedule\/blocks\/[^/]+\/done$/.test(path) && seen.method === 'PUT')
		return json({ id: 'fitness:2026-12-10:workout' });
	if (path === '/v1/body/weight') return json({ id: 'w1', weightLb: 181.4 }, 201);
	if (path === '/v1/pantry' && seen.method === 'GET') return json([item]);
	if (path === '/v1/pantry/lines') return json([item]);
	if (path.endsWith('/eat')) return json({ item, foodLogged: true });
	if (path === '/v1/cooking/cooks/cook-1/undo') return json(cook);
	if (
		path === '/v1/pantry' ||
		(path.startsWith('/v1/pantry/') && seen.method === 'PATCH') ||
		/\/(consume|check|undo|leftovers)$/.test(path)
	)
		return json(item, 201);
	if (path === '/v1/shopping' && seen.method === 'GET')
		return json([
			{ ...line, recipeName: null, dishes: [], aisle: 'dairy', purchase: null, freeze: false }
		]);
	if (path.startsWith('/v1/shopping/recipes/'))
		return json({ lines: [line], added: 1, already: 0 });
	if (path === '/v1/shopping' || path.endsWith('/tick')) return json(line, 201);
	if (path.startsWith('/v1/fitness/plan/sets/') && seen.method === 'PUT') return json(set);
	if (path === '/v1/fitness/plan/gear/correct') return json({ sets: [{ id: uuid, version: 2 }] });
	if (path === '/v1/money/cash') return json({ outcome: 'needsDetails', change }, 201);
	if (path.endsWith('/details'))
		return json(
			{
				status: 'connected',
				outcome: 'applied',
				data: { transactionId: 't1' },
				change: { ...change, state: 'applied' }
			},
			201
		);
	if (path.endsWith('/price'))
		return json(
			{
				...item,
				price: {
					id: 'pr1',
					ingredientId: 'egg',
					cents: 129,
					amount: 6,
					unit: 'oz',
					observedOn: '2026-12-10',
					deletedAt: null
				}
			},
			201
		);
	if (path.startsWith('/v1/ingredients/'))
		return json({
			id: 'garlic',
			name: 'garlic',
			recipeCount: 3,
			link: {
				origin: 'owner',
				decidedAt: null,
				food: {
					fdcId: 1104647,
					description: 'Garlic, raw',
					sourceId: 'fdcSrLegacy',
					category: null,
					retired: false
				}
			},
			rejectedCount: 0,
			candidates: [],
			rejected: []
		});
	if (
		path.startsWith('/v1/career') &&
		(seen.method === 'PATCH' || path.endsWith('/log') || path === '/v1/career')
	)
		return json(lead);
	if (path.endsWith('/complete'))
		return json({
			recipeName: 'Pollo guisado',
			servingsEaten: 1,
			scale: 1,
			servingsMade: 4,
			foodLogged: false,
			foodLogEntry: null,
			foodSkippedReason: 'noNutrition',
			deductPantry: false,
			id: 'cook-1',
			pantryDeducted: [],
			pantryShort: [],
			pantrySkipped: []
		});
	return new Response(null, { status: 204 });
};

describe('action JSON Schemas', () => {
	for (const name of actionNames)
		it(`${name}: strict object schema, described, within budget`, () => {
			const spec = actions[name];
			assert.match(name, /^[a-z]+(_[a-z]+)+$/);
			assert.isAbove(spec.title.length, 0);
			assert.isAbove(spec.description.length, 20);
			assert.isAtMost(spec.description.length, 300);
			for (const schema of [jsonSchema(spec.input), jsonSchema(spec.output)]) {
				assert.strictEqual(schema.type, 'object');
				assert.strictEqual(schema.additionalProperties, false);
			}
			if (spec.tier !== 'read')
				assert.property((jsonSchema(spec.input) as { properties: object }).properties, 'requestId');
		});

	it('rejects keys the schema does not list', () => {
		assert.strictEqual(decodeInput('log_body_weight', { weightLb: 180, extra: 1 })._tag, 'Failure');
		assert.strictEqual(decodeInput('log_body_weight', { weightLb: 'heavy' })._tag, 'Failure');
	});

	it.effect('an RPE off the scale is refused in plain words, and none is never filled in', () =>
		Effect.gen(function* () {
			const set = { exerciseId: 'barbell-squat', reps: 8 };
			const api = fakeCoachApi(answer);
			for (const rpe of [0, 0.5, 8.3, 10.5]) {
				const refused = yield* Effect.flip(invokeAction('log_training_set', { ...set, rpe })).pipe(
					Effect.provide(api.layer)
				);
				assert.strictEqual(
					refused.message,
					'Enter an RPE from 1 to 10 in half steps, or leave it blank.'
				);
			}
			assert.lengthOf(api.seen, 0);
			yield* invokeAction('log_training_set', set).pipe(Effect.provide(api.layer));
			assert.strictEqual((api.seen[0].body as { rpe: unknown }).rpe, '');
		})
	);

	it("the agent catalog is the design's list (platform §5.2), less Money and drafts", () => {
		assert.deepStrictEqual([...agentActions].sort(), [
			'add_career_log',
			'add_pantry_item',
			'add_pantry_lines',
			'add_recipe_to_shopping',
			'add_shopping_item',
			'complete_recipe_cook',
			'eat_leftovers',
			'end_rest',
			'get_dinners',
			'get_setup',
			'get_shopping_list',
			'get_today_agenda',
			'list_pantry',
			'list_supplements',
			'log_body_weight',
			'log_food',
			'log_supplement',
			'log_training_set',
			'log_workout_round',
			'mark_schedule_block_done',
			'pause_workout',
			'resume_workout',
			'set_avoided_foods',
			'set_body_limit',
			'set_exercise_target',
			'set_gear',
			'set_meal_share',
			'set_pantry_amount',
			'set_recipe_servings',
			'set_rest_length',
			'set_training_profile',
			'shop_for_dinners',
			'skip_dinner',
			'start_rest',
			'suggest_recipes',
			'swap_dinner',
			'tick_shopping_item',
			'undo_supplement',
			'use_pantry_item',
			'what_can_i_eat'
		]);
	});
});

describe('actions match the API contracts', () => {
	it('literal sets are the API contracts’ sets', () => {
		assert.deepStrictEqual([...pantryLocations], [...apiPantryLocations]);
		assert.deepStrictEqual([...foodSources], [...apiFoodSources]);
		assert.deepStrictEqual([...meals], [...recipeMeals]);
		assert.deepStrictEqual([...blockStates], [...apiBlockStates]);
		assert.deepStrictEqual([...careerStages], [...apiStages]);
	});

	for (const name of actionNames)
		it.effect(`${name}: sample input decodes and makes the forms' /v1 call`, () =>
			Effect.gen(function* () {
				const sample = samples[name];
				assert.strictEqual(decodeInput(name, sample.input)._tag, 'Success');
				const api = fakeCoachApi(answer);
				const input =
					actions[name].tier === 'read' ? sample.input : { ...sample.input, requestId: uuid };
				const result = yield* Effect.provide(
					invokeAction(name, input, { confirmed: true }),
					api.layer
				);
				assert.isTrue(result.ok);
				const call = api.seen.at(-1)!;
				assert.strictEqual(call.method, sample.method);
				const url = new URL(call.url);
				assert.match(url.pathname + url.search, sample.path);
				if (sample.body) {
					assert.deepStrictEqual(Object.keys(call.body as object).sort(), [...sample.body].sort());
					if (sample.body.includes('requestId'))
						assert.strictEqual((call.body as { requestId: string }).requestId, uuid);
				}
				const decoded = Schema.decodeUnknownExit(actions[name].output)(result, {
					onExcessProperty: 'ignore'
				});
				assert.strictEqual(decoded._tag, 'Success');
			})
		);

	it.effect('undoing a setup change sends what was there before', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			const run = (name: string, input: unknown) =>
				Effect.provide(invokeAction(name, input), api.layer);
			const place = planFixture.locations.find((l) => l.isDefault)!;
			const missing = ['kettlebell', 'medicineBall'].find(
				(g) => !(place.equipment as string[]).includes(g)
			)!;
			const added = yield* run('set_gear', { gear: missing });
			assert.deepStrictEqual(added.undo?.input, { place: place.id, gear: missing, have: false });
			const sent = api.seen.at(-1)!.body as typeof planFixture;
			assert.include(sent.locations.find((l) => l.isDefault)!.equipment, missing);

			const foods = yield* run('set_avoided_foods', { add: ['Okra', 'soy'], remove: ['peanuts'] });
			assert.deepStrictEqual(foods.undo?.input, { add: ['peanuts'], remove: ['soy'] });

			const profile = yield* run('set_training_profile', { sessionMinutes: 20 });
			assert.deepStrictEqual(profile.undo?.input, { sessionMinutes: planFixture.sessionMinutes });
			assert.strictEqual(
				(yield* Effect.flip(run('set_training_profile', {}))).message,
				'Say what to change.'
			);
		})
	);

	it.effect("get_today_agenda's output is a projection of the API's Agenda", () =>
		Effect.gen(function* () {
			const source = Schema.decodeUnknownSync(Agenda)(agenda);
			const api = fakeCoachApi(() => json(source));
			const result = yield* Effect.provide(invokeAction('get_today_agenda', {}), api.layer);
			const out = Schema.decodeUnknownSync(AgendaOutput)(result);
			assert.strictEqual(out.blocks[0].id, source.blocks[0].id);
		})
	);

	it.effect('an invalid input is a 422 with field errors, and nothing is sent', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			const error = yield* Effect.flip(
				Effect.provide(invokeAction('log_body_weight', { weightLb: 0 }), api.layer)
			);
			assert.strictEqual(error._tag, 'CoachValidationError');
			if (error._tag === 'CoachValidationError') assert.property(error.fields, 'weightLb');
			assert.strictEqual(api.seen.length, 0);
		})
	);
});

describe('the server applies the tier', () => {
	for (const name of ['complete_recipe_cook', 'undo_recipe_cook', 'load_usda_source'] as const)
		it.effect(`${name} without the owner confirming changes nothing`, () =>
			Effect.gen(function* () {
				const api = fakeCoachApi(answer);
				const error = yield* Effect.flip(
					Effect.provide(invokeAction(name, samples[name].input), api.layer)
				);
				assert.strictEqual(
					error._tag === 'CoachValidationError' ? error.code : null,
					'confirmation_required'
				);
				assert.strictEqual(api.seen.length, 0);
			})
		);

	it.effect('a write without a requestId gets one', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			yield* Effect.provide(invokeAction('add_cash_entry', { amountCents: 640 }), api.layer);
			assert.match((api.seen[0].body as { requestId: string }).requestId, /^[0-9a-f-]{36}$/);
		})
	);

	it.effect(
		'a career step without a day is due today, since the server keeps none without one',
		() =>
			Effect.gen(function* () {
				const api = fakeCoachApi(answer);
				yield* Effect.all([
					invokeAction('add_career_lead', {
						company: 'Pretend Pots',
						role: 'Potter',
						next: 'Call'
					}),
					invokeAction('set_career_next_step', { leadId: 'northwind', version: 1, text: 'Call' })
				]).pipe(Effect.provide(api.layer));
				for (const { body } of api.seen)
					assert.match(
						(body as { nextStep: { dueOn: string } }).nextStep.dueOn,
						/^\d{4}-\d{2}-\d{2}$/
					);
				assert.strictEqual(api.seen.length, 2);
			})
	);

	it.effect('food ticked by anyone goes where it was kept last, as on the shopping list', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			const tick = (input: object) =>
				Effect.provide(invokeAction('tick_shopping_item', { id: 's1', ...input }), api.layer);
			yield* tick({ ticked: true });
			assert.deepStrictEqual(api.seen.at(-1)!.body, { location: 'freezer' });
			yield* tick({ ticked: true, location: 'fridge' });
			assert.deepStrictEqual(api.seen.at(-1)!.body, { location: 'fridge' });
		})
	);

	it.effect('a swapped dinner can come back as what it was, leftovers too', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			const { day, dish } = dinnersFixture.days.find((one) => one.kind === 'leftovers')!;
			const input = { day, recipeId: dish!.recipeId };
			const swapped = yield* Effect.provide(invokeAction('swap_dinner', input), api.layer);
			assert.deepStrictEqual(swapped.undo, {
				tool: 'choose_dinner',
				input: { ...input, kind: 'leftovers' },
				label: 'Undo'
			});
			yield* Effect.provide(invokeAction('swap_dinner', { ...input, to: 'stew' }), api.layer);
			assert.deepStrictEqual(api.seen.at(-1)!.body, { kind: 'cook', recipeId: 'stew' });
		})
	);

	it.effect('how many a recipe feeds is never saved without the owner', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(answer);
			const input = { recipeId: 'stew', servings: 4 };
			const refused = yield* Effect.flip(
				Effect.provide(invokeAction('set_recipe_servings', input), api.layer)
			);
			assert.include(refused.message, 'the owner confirms this');
			assert.lengthOf(api.seen, 0);
			const said = yield* Effect.provide(
				invokeAction('set_recipe_servings', input, { confirmed: true }),
				api.layer
			);
			assert.deepStrictEqual(api.seen.at(-1)!.body, { version: 3, servings: 4 });
			assert.deepStrictEqual(said.undo?.input, { recipeId: 'stew', servings: null });
		})
	);

	it.effect('an unknown action is refused', () =>
		Effect.gen(function* () {
			const error = yield* Effect.flip(invokeAction('drop_tables', {}));
			assert.strictEqual(error._tag, 'CoachValidationError');
		}).pipe(Effect.provide(fakeCoachApi(answer).layer))
	);
});

describe('ActionExecutor safety', () => {
	const fake = (confirmAnswer: boolean | 'hang' = true, queueTimeoutMs?: number) => {
		const calls: { name: string; body: { input: Record<string, unknown>; confirmed?: boolean } }[] =
			[];
		const asked: { origin: string; lines: string[] }[] = [];
		const done: ActionReply[] = [];
		const deps: ExecutorDeps = {
			call: async (name, body) => {
				calls.push({ name, body: body as (typeof calls)[number]['body'] });
				if (name === 'get_dinners')
					return {
						ok: true,
						days: [{ kind: 'cook', dish: 'Stew' }],
						buy: [
							{ food: 'onion', name: 'onion', buy: '2', listed: false },
							{ food: 'salt', name: 'salt', buy: null, listed: true }
						],
						check: [{ food: 'rice', name: 'rice', buy: null, listed: false }]
					};
				return name === 'preview_recipe_cook'
					? {
							ok: true,
							name: 'Pollo guisado',
							canLogFood: false,
							scale: body.input && (body.input as { scale?: number }).scale,
							pantry: [{ line: '1 onion', status: 'have' }]
						}
					: { ok: true, message: 'Done.', undo: { tool: 'x', input: {}, label: 'Undo' } };
			},
			confirm: (request, signal) => {
				asked.push(request);
				return confirmAnswer === 'hang'
					? new Promise((_, reject) =>
							signal?.addEventListener('abort', () => reject(new Error('aborted')))
						)
					: Promise.resolve(confirmAnswer);
			},
			done: (reply) => done.push(reply),
			newId: () => uuid,
			queueTimeoutMs
		};
		return { calls, asked, done, executor: createExecutor(deps) };
	};
	const cook = { servingsEaten: 1, deductPantry: true };
	const context = { recipeId: 'pollo-guisado' };

	it('writes get a requestId when the caller leaves it out, then refresh + toast', async () => {
		const { executor, calls, done } = fake();
		await executor.run('log_body_weight', { weightLb: 180 }, { origin: 'webmcp' });
		assert.strictEqual(calls[0].body.input.requestId, uuid);
		assert.strictEqual(done.length, 1);
	});

	it('reads send no requestId and show no toast', async () => {
		const { executor, calls, done } = fake();
		await executor.run('get_today_agenda', {}, { origin: 'webmcp' });
		assert.notProperty(calls[0].body.input, 'requestId');
		assert.strictEqual(done.length, 0);
	});

	it('a bad input never leaves the page', async () => {
		const { executor, calls } = fake();
		const reply = await executor.run(
			'log_body_weight',
			{ weightLb: 'heavy' },
			{ origin: 'webmcp' }
		);
		assert.strictEqual(reply.code, 'validation_error');
		assert.strictEqual(calls.length, 0);
	});

	it('a confirm action shows the preview and who asked; Cancel sends nothing', async () => {
		const { executor, calls, asked } = fake(false);
		const reply = await executor.run('complete_recipe_cook', cook, { origin: 'webmcp', context });
		assert.strictEqual(reply.code, 'cancelled');
		assert.strictEqual(asked[0].origin, 'Requested by a browser agent');
		assert.deepStrictEqual(
			calls.map((c) => c.name),
			['preview_recipe_cook']
		);
	});

	it('shopping for the dinners shows each thing it adds, and asks nothing when there is none', async () => {
		const { executor, calls, asked } = fake(true);
		const run = (foods: string[]) =>
			executor.run('shop_for_dinners', { foods, maxMinutes: 30 }, { origin: 'webmcp' });
		await run(['onion', 'salt', 'rice']);
		assert.deepStrictEqual(calls[0].body.input, { maxMinutes: 30 });
		assert.deepStrictEqual(asked[0].lines, [
			'• onion, 2',
			'• rice',
			'The dinners stay as planned: Stew.'
		]);
		assert.isTrue(calls[1].body.confirmed);
		assert.strictEqual((await run(['salt'])).code, 'nothing_to_add');
		assert.lengthOf(asked, 1);
	});

	it('says how much was made only when it is not the recipe as written', async () => {
		const { executor, calls, asked } = fake(false);
		const options = { origin: 'voice', context } as const;
		await executor.run('complete_recipe_cook', { ...cook, scale: 2 }, options);
		assert.strictEqual(calls[0].body.input.scale, 2);
		assert.include(asked[0].lines, 'Made: 2 times the recipe');
		await executor.run('complete_recipe_cook', cook, options);
		assert.isFalse(asked[1].lines.some((line) => line.startsWith('Made')));
	});

	it('Confirm sends the write once, marked confirmed', async () => {
		const { executor, calls } = fake(true);
		await executor.run('complete_recipe_cook', cook, { origin: 'voice', context });
		assert.deepStrictEqual(
			calls.map((c) => c.name),
			['preview_recipe_cook', 'complete_recipe_cook']
		);
		assert.isTrue(calls[1].body.confirmed);
	});

	it('one confirm dialog at a time: a second call waits, then times out with confirmation_busy', async () => {
		const { executor, asked } = fake('hang', 20);
		const controller = new AbortController();
		const first = executor
			.run('complete_recipe_cook', cook, { origin: 'voice', context, signal: controller.signal })
			.catch(() => null);
		await new Promise((r) => setTimeout(r, 0));
		const second = await executor.run('complete_recipe_cook', cook, { origin: 'webmcp', context });
		assert.strictEqual(second.code, 'confirmation_busy');
		assert.strictEqual(asked.length, 1);
		controller.abort();
		await first;
	});

	it('aborting while the owner decides stops the call', async () => {
		const { executor, calls } = fake('hang');
		const controller = new AbortController();
		const pending = executor.run('complete_recipe_cook', cook, {
			origin: 'webmcp',
			context,
			signal: controller.signal
		});
		await new Promise((r) => setTimeout(r, 0));
		controller.abort();
		let rejected = false;
		await pending.catch(() => (rejected = true));
		assert.isTrue(rejected);
		assert.deepStrictEqual(
			calls.map((c) => c.name),
			['preview_recipe_cook']
		);
	});

	it('an already-aborted call does nothing', async () => {
		const { executor, calls } = fake();
		const controller = new AbortController();
		controller.abort();
		let rejected = false;
		await executor
			.run('log_body_weight', { weightLb: 180 }, { origin: 'webmcp', signal: controller.signal })
			.catch(() => (rejected = true));
		assert.isTrue(rejected);
		assert.strictEqual(calls.length, 0);
	});
});
