/**
 * Golden JSON drift gate (tech design §4.3): every fixture coach-server emits for a `/v1`
 * response must decode through this app's contract. Fixtures come from Neon's
 * `contract_fixtures.rs` in `crates/coach-server/tests/fixtures/contracts/`; until they exist
 * each case is skipped, not passed.
 */
import { assert, describe, it } from '@effect/vitest';
import { Effect, Schema } from 'effect';
import { HealthStatus, Weights } from './body.js';
import { CareerSummary, Lead } from './career.js';
import { BarcodeLookup, Diary, Goal, Pantry, Preferences } from './food.js';
import { HealthReceived, HealthWorkouts } from './health.js';
import { MediaList } from './media.js';
import { CookRecipe, Dishes, RecipeDetail, SuggestPage } from './recipes.js';
import { Agenda, Week } from './today.js';
import {
	ActiveSession,
	DaySummary,
	Exercise,
	ExercisePage,
	Plan,
	SetHistory,
	Workout
} from './train.js';

const fixtures = import.meta.glob<unknown>('/crates/coach-server/tests/fixtures/contracts/*.json', {
	eager: true,
	import: 'default'
});
const fixture = (file: string) => fixtures[`/crates/coach-server/tests/fixtures/contracts/${file}`];

/** Fixture file (named after its route) → the contract that reads it. */
const contracts: Record<string, Schema.Codec<unknown, unknown>> = {
	'schedule-day.json': Agenda,
	'schedule-week.json': Week,
	'nutrition-diary.json': Diary,
	'goals.json': Goal,
	'body-weight.json': Weights,
	'health-status.json': HealthStatus,
	'health-received.json': HealthReceived,
	'health-workouts.json': HealthWorkouts,
	'recipes-suggest.json': SuggestPage,
	'recipes-dishes.json': Dishes,
	'recipe.json': RecipeDetail,
	'cooking-recipe.json': CookRecipe,
	'media.json': MediaList,
	'career-summary.json': CareerSummary,
	'career-lead.json': Lead,
	'pantry.json': Pantry,
	'preferences.json': Preferences,
	'foods-barcode.json': BarcodeLookup,
	'fitness-plan.json': Plan,
	'fitness-today.json': Workout,
	'fitness-exercises.json': ExercisePage,
	'fitness-exercise.json': Exercise,
	'fitness-sets.json': SetHistory,
	'fitness-active-session.json': ActiveSession,
	'fitness-summary.json': DaySummary
};

describe('contracts decode golden fixtures', () => {
	for (const [file, contract] of Object.entries(contracts))
		it.effect.skipIf(fixture(file) === undefined)(file, () =>
			Effect.gen(function* () {
				const decoded = yield* Schema.decodeUnknownEffect(contract)(fixture(file), {
					errors: 'all'
				});
				assert.isDefined(decoded);
			})
		);
});
