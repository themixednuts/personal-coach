/** Checking a schedule item off, from its row or from the top of Today: the same answer, with Undo. */
import type { ActionResult, SubmitFunction } from '$app/forms';
import { once, postAction, problemText } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

type Checked = {
	id: string;
	start: string;
	/** As the screen names it. */
	title: string;
	/** Its day when it isn't today, so that Undo puts a step back on it. */
	day?: string;
};

export const checking = ({ id, start, title, day }: Checked, done: boolean): SubmitFunction =>
	once(() => async ({ result }: { result: ActionResult }) => {
		const fresh = await refreshQuietly('coach:agenda');
		if (result.type !== 'success')
			return showToast(
				problemText(result, fresh, done ? "Couldn't mark it done." : "Couldn't undo that.")
			);
		if (!done) return;
		showToast(`Done · ${title}`, {
			label: 'Undo',
			run: async () => {
				// A finished career step is a new block, so the answer says which check to clear.
				const checked = String(result.data?.id ?? id);
				const undone = await postAction('/?/done', {
					id: checked,
					done: '0',
					time: start,
					...(day ? { day } : {})
				});
				const back = await refreshQuietly('coach:agenda');
				if (undone.type !== 'success') showToast(problemText(undone, back, "Couldn't undo that."));
			}
		});
	});
