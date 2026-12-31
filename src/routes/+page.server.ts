import { fail } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { clockTime, isCalendarDay } from '#lib/dates.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { decodeForm, requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { suggest } from '#lib/server/recipes.js';
import { askSleep, isLate } from '#lib/server/sleep.js';
import { readSupplements, takeable } from '#lib/server/supplements.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Today's line comes from the layout; Today adds the dinner suggestions for its Kitchen item. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:agenda');
	// Dinner ideas are optional on Today: unreachable recipes read as "no suggestions".
	const [dinner, ask, taking] = await runLoad(
		event,
		Effect.all(
			[
				whenAvailable(suggest({ meal: 'dinner', limit: 3 })),
				askSleep('/', isLate(clockTime(Date.now()))),
				whenAvailable(readSupplements)
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		dinner,
		ask,
		/** What belongs to this day and wasn't taken yet. */
		due: taking ? takeable(taking).items.filter((item) => item.due) : []
	};
};

const DoneForm = Schema.Struct({
	id: Schema.NonEmptyString,
	done: Schema.Literals(['0', '1']),
	/** With `done=0`: when a career step was due, to bring it back. */
	day: Schema.optionalKey(Schema.String),
	time: Schema.optionalKey(Schema.String),
	/** Where a plain post goes back to ("What happened?" opens on any screen). */
	from: Schema.optionalKey(Schema.String)
});

const safePath = (path: string | undefined) =>
	path?.startsWith('/') && !path.startsWith('//') ? path : '/';

/** What "What happened?" may run: an item's check-off, or its ready action (a career step today). */
const happenedTools = new Set(['mark_schedule_block_done', 'complete_career_step']);

export const actions: Actions = {
	/** One tap in "What happened?": the item's ready action or its check-off, through the action layer. */
	happened: async (event) => {
		const form = await event.request.formData();
		const tool = String(form.get('tool') ?? '');
		const back = safePath(String(form.get('from') ?? '/'));
		let input: unknown = null;
		try {
			input = JSON.parse(String(form.get('input') ?? 'null'));
		} catch {
			input = null;
		}
		if (!happenedTools.has(tool) || !input || typeof input !== 'object')
			return fail(422, { message: 'That item changed. Open What happened? again.' });
		return runAction(
			event,
			Effect.map(
				invokeAction(
					tool as 'mark_schedule_block_done',
					{ ...input, ...requestIdOf(form) },
					{ context: owner }
				),
				(result) => ({
					happened: tool,
					id: String(result.id ?? ''),
					message: String(result.message ?? 'Done.')
				})
			),
			{
				redirectTo: () => back,
				failure: (problem) => ({
					message: problem.status === 422 ? problem.message : "Couldn't save that."
				})
			}
		);
	},

	/** Checks a schedule block off (`done=1`) or clears the check (`done=0`). */
	done: async (event) => {
		const form = await event.request.formData();
		let done = true;
		let back = '/';
		return runAction(
			event,
			Effect.gen(function* () {
				const input = yield* decodeForm(DoneForm)(form);
				done = input.done === '1';
				back = safePath(input.from);
				const marked = yield* invokeAction(
					'mark_schedule_block_done',
					{
						id: input.id,
						done,
						...(!done && isCalendarDay(input.day ?? '') ? { day: input.day } : {}),
						...(!done && /^\d{2}:\d{2}$/.test(input.time ?? '') ? { time: input.time } : {}),
						...requestIdOf(form)
					},
					{ context: owner }
				);
				return { id: String(marked.id), done };
			}),
			{
				redirectTo: () => back,
				failure: () => ({ message: done ? "Couldn't mark it done." : "Couldn't undo that." })
			}
		);
	}
};
