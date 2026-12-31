/**
 * Every answer coach-server's own tests recorded must decode here with nothing lost.
 * `crates/coach-server/src/contract_fixtures.rs` takes the files from the real server and fails
 * when an answer changes, so both sides check the same JSON.
 */
import { assert, describe, it } from '@effect/vitest';
import { Effect, Schema, SchemaAST } from 'effect';
import { HealthStatus, Weights } from './body.js';
import { CareerSummary, Lead } from './career.js';
import {
	Again,
	BarcodeLookup,
	Diary,
	Dinners,
	EatNow,
	Goal,
	Intake,
	Pantry,
	PantryHistory,
	MealSource,
	PantryPast,
	Preferences,
	RefusedDishes,
	ShoppingList
} from './food.js';
import { HealthFacts, HealthNotes, HealthReceived, HealthWorkouts } from './health.js';
import { MediaList } from './media.js';
import { LiveTimerState } from '../live-timer.js';
import { NotifiedList } from '../notifications.js';
import { Cook, CookRecipe, Dishes, RecipeDetail, SuggestPage } from './recipes.js';
import { Setup } from './setup.js';
import { UsualSleep } from './sleep.js';
import { Supplements } from './supplements.js';
import { Agenda, Week } from './today.js';
import {
	ActiveSession,
	DaySummary,
	Exercise,
	ExerciseChoices,
	ExercisePage,
	Plan,
	PlanBasis,
	SetHistory,
	TrainProgress,
	Workout
} from './train.js';

const folder = '/crates/coach-server/tests/fixtures/contracts/';
const fixtures = Object.fromEntries(
	Object.entries(
		import.meta.glob<unknown>('/crates/coach-server/tests/fixtures/contracts/*.json', {
			eager: true,
			import: 'default'
		})
	).map(([path, value]) => [path.slice(folder.length), value])
);

/** The contract that reads each endpoint, and the files recorded from it. */
const contracts: [Schema.Codec<unknown, unknown>, ...string[]][] = [
	[Agenda, 'schedule-day.json', 'schedule-day-night.json'],
	[Week, 'schedule-week.json'],
	[Diary, 'nutrition-diary.json', 'nutrition-diary-night.json'],
	[Again, 'nutrition-again.json'],
	[Goal, 'goals.json', 'goals-unset.json'],
	[Intake, 'nutrition-intake.json', 'nutrition-intake-unset.json'],
	[Dinners, 'dinners.json', 'dinners-unset.json'],
	[RefusedDishes, 'dinners-refused.json'],
	[EatNow, 'eat-now.json'],
	[Setup, 'setup.json', 'setup-unset.json'],
	[UsualSleep, 'usual-sleep.json', 'usual-sleep-unset.json'],
	[Weights, 'body-weight.json', 'body-weight-none.json', 'body-weight-water.json'],
	[Supplements, 'supplements.json', 'supplements-unset.json'],
	[HealthStatus, 'health-status.json', 'health-status-unlinked.json'],
	[HealthReceived, 'health-received.json'],
	[HealthWorkouts, 'health-workouts.json'],
	[HealthFacts, 'health-facts.json'],
	[HealthNotes, 'health-notes.json'],
	[SuggestPage, 'recipes-suggest.json', 'recipes-suggest-page.json'],
	[Dishes, 'recipes-dishes.json'],
	[RecipeDetail, 'recipe.json', 'recipe-sparse.json'],
	[CookRecipe, 'cooking-recipe.json', 'cooking-recipe-sparse.json'],
	[Cook, 'cooking-cook.json'],
	[MediaList, 'media.json'],
	[NotifiedList, 'notifications.json', 'notifications-none.json'],
	[LiveTimerState, 'live-timer.json', 'live-timer-none.json'],
	[CareerSummary, 'career-summary.json', 'career-summary-night.json'],
	[Lead, 'career-lead.json', 'career-lead-sparse.json'],
	[Pantry, 'pantry.json'],
	[PantryHistory, 'pantry-history.json'],
	[PantryPast, 'pantry-past.json'],
	[MealSource, 'pantry-meal.json'],
	[ShoppingList, 'shopping.json', 'shopping-dinners.json'],
	[Preferences, 'preferences.json', 'preferences-unset.json'],
	[BarcodeLookup, 'foods-barcode.json', 'foods-barcode-sparse.json', 'foods-barcode-unknown.json'],
	[Plan, 'fitness-plan.json', 'fitness-plan-unset.json'],
	[Workout, 'fitness-today.json'],
	[Workout, 'fitness-today-changed.json'],
	[TrainProgress, 'fitness-progress.json'],
	[PlanBasis, 'fitness-basis.json'],
	[ExercisePage, 'fitness-exercises.json'],
	[ExerciseChoices, 'fitness-choices.json'],
	[Exercise, 'fitness-exercise.json', 'fitness-exercise-photos.json'],
	[SetHistory, 'fitness-sets.json', 'fitness-sets-hold.json'],
	[
		ActiveSession,
		'fitness-active-session.json',
		'fitness-active-session-none.json',
		'fitness-finished-session.json',
		'fitness-logged-later-session.json'
	],
	[DaySummary, 'fitness-summary.json', 'fitness-logged-later-summary.json']
];

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

/** Fails unless every value the contract reads is exactly the one the server sent. */
function assertKept(sent: unknown, read: unknown, path: string) {
	if (Array.isArray(read) && Array.isArray(sent)) {
		assert.strictEqual(read.length, sent.length, `${path} length`);
		read.forEach((value, i) => assertKept(sent[i], value, `${path}[${i}]`));
	} else if (isRecord(read) && isRecord(sent)) {
		for (const [key, value] of Object.entries(read)) {
			assert.property(sent, key, `${path}.${key} wasn't sent`);
			assertKept(sent[key], value, `${path}.${key}`);
		}
	} else assert.strictEqual(read, sent, path);
}

/** Notes which optional keys of a contract the server sent, and which it left out. */
function noteOptional(ast: SchemaAST.AST, sent: unknown, path: string, seen: Map<string, boolean>) {
	if (SchemaAST.isUnion(ast)) {
		for (const type of ast.types) noteOptional(type, sent, path, seen);
	} else if (SchemaAST.isArrays(ast) && Array.isArray(sent)) {
		for (const value of sent)
			for (const type of ast.rest) noteOptional(type, value, `${path}[]`, seen);
	} else if (SchemaAST.isObjects(ast) && isRecord(sent)) {
		for (const { name, type } of ast.propertySignatures) {
			const at = `${path}.${String(name)}`;
			const has = String(name) in sent;
			if (SchemaAST.isOptional(type)) seen.set(at, (seen.get(at) ?? false) || has);
			if (has) noteOptional(type, sent[String(name)], at, seen);
		}
	}
}

describe('contracts read what coach-server sends', () => {
	/** Read by the widget's script, not by this server (`widget/widget.test.ts`). */
	const elsewhere = (file: string) => file.startsWith('glance');

	it('covers every recorded answer', () => {
		assert.deepStrictEqual(
			contracts.flatMap(([, ...files]) => files).sort(),
			Object.keys(fixtures)
				.filter((file) => !elsewhere(file))
				.sort()
		);
	});

	for (const [contract, ...files] of contracts) {
		for (const file of files)
			it.effect(file, () =>
				Effect.gen(function* () {
					const read = yield* Schema.decodeUnknownEffect(contract)(fixtures[file], {
						errors: 'all'
					});
					assertKept(fixtures[file], read, file);
				})
			);

		// An optional key the server never sends decodes quietly to nothing, so a renamed or
		// moved field would look unknown forever.
		it(`${files[0]}: every optional key is really sent`, () => {
			const seen = new Map<string, boolean>();
			for (const file of files) noteOptional(contract.ast, fixtures[file], '', seen);
			assert.deepStrictEqual(
				[...seen].filter(([, sent]) => !sent).map(([key]) => key),
				[]
			);
		});
	}

	it.effect('the plan is read whole, so saving it drops nothing', () =>
		Schema.decodeUnknownEffect(Plan)(fixtures['fitness-plan.json'], {
			errors: 'all',
			onExcessProperty: 'error'
		})
	);
});
