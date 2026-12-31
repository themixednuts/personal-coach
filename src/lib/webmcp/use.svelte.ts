/**
 * Registers WebMCP tools for as long as the calling component lives (the root layout for global
 * tools, a route for its own). Leaving the route aborts the registration, so no stale tool
 * survives navigation. Without `document.modelContext` this does nothing and loads nothing.
 */
import type { ActionName } from '#lib/actions/catalog.js';
import type { ActionContext } from '#lib/actions/executor.js';
import { modelContext } from './detect.js';

/** Tools on every screen. Literal here so the layout never bundles the catalog (tested). */
export const globalToolNames = [
	'get_today_agenda',
	'suggest_recipes',
	'mark_schedule_block_done',
	'log_training_set',
	'log_workout_round',
	'pause_workout',
	'resume_workout',
	'start_rest',
	'end_rest',
	'set_rest_length',
	'log_body_weight',
	'log_food',
	'set_meal_share',
	'list_supplements',
	'log_supplement',
	'undo_supplement',
	'get_setup',
	'set_training_profile',
	'set_gear',
	'set_body_limit',
	'set_exercise_target',
	'set_avoided_foods',
	'add_pantry_item',
	'add_pantry_lines',
	'list_pantry',
	'set_pantry_amount',
	'use_pantry_item',
	'eat_leftovers',
	'get_shopping_list',
	'add_shopping_item',
	'tick_shopping_item',
	'get_dinners',
	'what_can_i_eat',
	'swap_dinner',
	'skip_dinner',
	'shop_for_dinners',
	'set_recipe_servings'
] as const satisfies readonly ActionName[];

export function useWebMcp(
	names: () => readonly ActionName[],
	context: () => ActionContext = () => ({})
) {
	$effect(() => {
		const target = modelContext();
		const list = names();
		const ctx = context();
		if (!target || !list.length) return;
		const controller = new AbortController();
		const ready = import('./runtime.js').then((runtime) =>
			runtime.register(target, list, ctx, controller.signal)
		);
		target.waitForToolsUntil?.(ready);
		return () => controller.abort();
	});
}
