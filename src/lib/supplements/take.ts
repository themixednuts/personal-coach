/** Logging a shake or a supplement from any screen: the same forms, the same answer, with Undo. */
import type { ActionResult, SubmitFunction } from '$app/forms';
import { clockTime } from '#lib/dates.js';
import type { takeable } from '#lib/server/supplements.js';
import { once, postAction, problemText } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

export const takeAction = '/food/supplements?/take';

export type Takeable = ReturnType<typeof takeable>['items'][number];

/** What a form action answers after logging one. */
export type TakenNow = { id: string; text: string; already: boolean };

type Back = () => HTMLElement | null | undefined;

/** Says what was logged, with Undo when it was logged now. */
export function sayTaken({ id, text, already }: TakenNow, back?: Back) {
	if (already) return showToast(text);
	showToast(text, {
		label: 'Undo',
		run: async () => {
			const undone = await postAction('/food/supplements?/untake', { id });
			const refreshed = await refreshQuietly('all');
			showToast(
				undone.type === 'success'
					? 'Taken back.'
					: problemText(undone, refreshed, "Couldn't take it back. Try again.")
			);
		},
		back
	});
}

const answered = async (
	result: ActionResult,
	fallback: string,
	done: (data: Record<string, unknown>) => void
) => {
	const refreshed = await refreshQuietly('all');
	if (result.type === 'success') done(result.data ?? {});
	else showToast(problemText(result, refreshed, fallback));
};

/** For the forms that log one. `back`: where the keyboard goes on from once the button is gone. */
export const taking = (back?: Back): SubmitFunction =>
	once(
		() =>
			({ result }) =>
				answered(result, "Couldn't log it. Try again.", (data) =>
					sayTaken(data.taken as TakenNow, back)
				)
	);

/** For the other small forms: says `message`, or why it didn't work. */
export const saying = (message: string, fallback: string): SubmitFunction =>
	once(
		() =>
			({ result }) =>
				answered(result, fallback, () => showToast(message))
	);

/** "Had at 08:10 and 14:00", or null. */
export function takenAt({ kind, taken }: Pick<Takeable, 'kind' | 'taken'>) {
	if (!taken.length) return null;
	const times = taken.map(
		({ at, amount, afterMidnight }) =>
			`${clockTime(at)}${afterMidnight ? ' after midnight' : ''}${kind === 'shake' && amount ? ` (${amount})` : ''}`
	);
	const last = times.pop();
	return `${kind === 'shake' ? 'Had' : 'Taken'} at ${times.length ? `${times.join(', ')} and ` : ''}${last}`;
}
