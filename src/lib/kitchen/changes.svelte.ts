import type { ActionResult, SubmitFunction } from '$app/forms';
import { invalidate } from '$app/navigation';
import type { PantryItem } from '#lib/server/pantry.js';
import { postAction, problemText } from '#lib/ui/action.js';
import { reachable } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

export type Changed = { item?: PantryItem; message?: string; listed?: string };

/** Shows what is saved now, and leaves an open sheet open. Without an answer the page stays as it is. */
export async function refreshKitchen() {
	if (!(await reachable())) return false;
	await invalidate('coach:kitchen', true);
	return true;
}

const undoChange = (event: number) => async () => {
	const result = await postAction('/food/pantry?/undo', {
		event,
		requestId: crypto.randomUUID()
	});
	const refreshed = await refreshKitchen();
	showToast(
		result.type === 'success'
			? String(result.data?.message ?? 'Undone.')
			: problemText(result, refreshed, "Couldn't undo it. Try again.")
	);
};

/** Says what a change did, with Undo for it. */
export function sayChange({ item, message }: Changed) {
	showToast(
		message || 'Saved.',
		item?.lastEvent ? { label: 'Undo', run: undoChange(item.lastEvent) } : undefined
	);
}

const unanswered = (result: ActionResult) =>
	result.type === 'error' || (result.type === 'failure' && result.status >= 500);

/**
 * The kitchen's buttons as one queue of one: a second tap waits for the first, and the page shows
 * what was saved before the next. The same tap after a lost answer is sent as the same request, so
 * what did get through isn't done twice.
 */
export class Changes {
	busy = $state(false);
	/** Said next to the form it came from, too: a toast is gone in a moment. */
	problem = $state<string | null>(null);
	#lost: { fields: string; requestId: string } | null = null;

	submit =
		(done?: (changed: Changed) => unknown): SubmitFunction =>
		({ formData, action, cancel }) => {
			if (this.busy) return cancel();
			this.busy = true;
			this.problem = null;
			// A purchase from Money comes with the one it is put away by.
			const own = formData.has('bought') ? String(formData.get('requestId')) : null;
			formData.delete('requestId');
			const fields = JSON.stringify([action.search, ...formData]);
			const requestId =
				own ?? (this.#lost?.fields === fields ? this.#lost.requestId : crypto.randomUUID());
			formData.set('requestId', requestId);
			return async ({ result }) => {
				this.#lost = unanswered(result) ? { fields, requestId } : null;
				const refreshed = await refreshKitchen();
				this.busy = false;
				if (result.type !== 'success') {
					this.problem = problemText(result, refreshed, "Couldn't save. Try again.");
					showToast(this.problem);
					return;
				}
				const changed = (result.data ?? {}) as Changed;
				if (done) await done(changed);
				else sayChange(changed);
			};
		};
}
