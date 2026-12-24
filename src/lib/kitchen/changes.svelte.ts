import type { SubmitFunction } from '$app/forms';
import type { PantryItem } from '#lib/server/pantry.js';
import { once, postAction, problemText, unanswered } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

export type Changed = { item?: PantryItem; message?: string; listed?: string };

/** Shows what is saved now. Without an answer the page stays as it is. */
export const refreshKitchen = () => refreshQuietly('coach:kitchen');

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

/**
 * The kitchen's buttons, one change at a time: a tapped form shows it is on its way, and the next
 * one tapped waits for it. The same tap after a lost answer is sent as the same request, so what
 * did get through isn't done twice.
 */
export class Changes {
	/** Said next to the form it came from, too: a toast is gone in a moment. */
	problem = $state<string | null>(null);
	#lost: { fields: string; requestId: string } | null = null;
	#before: Promise<void> = Promise.resolve();

	submit = (done?: (changed: Changed) => unknown): SubmitFunction =>
		once(async ({ formData, formElement, action }) => {
			const before = this.#before;
			let finish = () => {};
			this.#before = new Promise((resolve) => (finish = resolve));
			await before;
			// What it waited for was the owner's own change, so it follows on from that.
			const now = new FormData(formElement);
			for (const key of ['version', 'have'])
				if (formElement.isConnected && now.has(key)) formData.set(key, String(now.get(key)));
			this.problem = null;
			// A purchase from Money comes with the one it is put away by.
			const own = formData.has('bought') ? String(formData.get('requestId')) : null;
			formData.delete('requestId');
			const fields = JSON.stringify([action.search, ...formData]);
			const requestId =
				own ?? (this.#lost?.fields === fields ? this.#lost.requestId : crypto.randomUUID());
			formData.set('requestId', requestId);
			return async ({ result }) => {
				try {
					this.#lost = unanswered(result) ? { fields, requestId } : null;
					const refreshed = await refreshKitchen();
					if (result.type !== 'success') {
						this.problem = problemText(result, refreshed, "Couldn't save. Try again.");
						showToast(this.problem);
						return;
					}
					const changed = (result.data ?? {}) as Changed;
					if (done) await done(changed);
					else sayChange(changed);
				} finally {
					finish();
				}
			};
		});
}
