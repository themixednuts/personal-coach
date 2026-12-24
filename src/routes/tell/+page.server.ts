import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { actions as catalog, type ActionName } from '#lib/actions/catalog.js';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { tell } from '#lib/server/tell.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * "Tell the coach" (owner, Dec 10: context first): text, typed or spoken, becomes an action
 * proposal the owner confirms. The server reads it (`/v1/coach/parse`) and never writes; nothing
 * is saved until Confirm. When nothing maps it says so and links the screen the words point to.
 */
export const load: PageServerLoad = async (event) => {
	const text = (event.url.searchParams.get('text') ?? '').trim().slice(0, 500);
	const choice = event.url.searchParams.get('choice') ?? undefined;
	if (!text) return { text, outcome: null, unread: false };
	const outcome = await runLoad(
		event,
		whenAvailable(tell({ text, ...(choice ? { choice } : {}) }))
	);
	// What was typed stays in its field, to check again.
	return { text, outcome, unread: !outcome };
};

const isAction = (name: string): name is ActionName => Object.hasOwn(catalog, name);

export const actions: Actions = {
	/** Confirm one proposal: the owner's press runs it through the action layer. */
	run: async (event) => {
		const form = await event.request.formData();
		const name = String(form.get('tool') ?? '');
		const text = String(form.get('text') ?? '');
		let input: unknown = null;
		try {
			input = JSON.parse(String(form.get('input') ?? 'null'));
		} catch {
			input = null;
		}
		if (!isAction(name) || !input || typeof input !== 'object')
			return fail(422, { text, message: 'That proposal is out of date. Read it again.' });
		return runAction(
			event,
			// The proposal's own requestId comes with its input, so a repeated Confirm can't log twice.
			Effect.map(invokeAction(name, input, { context: owner }), (result) => ({
				href: String(result.href ?? '/'),
				message: String(result.message ?? 'Done.')
			})),
			{
				redirectTo: (result) => result.href,
				failure: (problem) => ({
					text,
					message:
						problem.status === 422 &&
						problem.error._tag === 'CoachValidationError' &&
						problem.error.code === 'confirmation_required'
							? 'This one needs its own screen to confirm.'
							: problem.status === 422 || problem.status === 409
								? problem.message
								: "Couldn't save. Try again."
				})
			}
		);
	}
};
