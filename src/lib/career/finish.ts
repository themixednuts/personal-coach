import type { SubmitFunction } from '$app/forms';
import { invalidate } from '$app/navigation';
import { postAction } from '#lib/ui/action.js';
import { showToast } from '#lib/ui/toast.svelte.js';

/** Career's screen, and the shell around it: the badge, the floating check and Today's line. */
export const refreshCareer = () =>
	Promise.all([invalidate('coach:career'), invalidate('coach:agenda')]);

/** A next step as the owner saw it, enough to put it back. */
export type DueStep = { leadId: string; dueOn: string; time: string | null };

/** Brings a finished step back, by the request that finished it. */
export async function reopenStep(step: DueStep, requestId: string) {
	const result = await postAction('/career?/reopen', {
		id: step.leadId,
		requestId,
		dueOn: step.dueOn,
		time: step.time ?? ''
	});
	await refreshCareer();
	if (result.type !== 'success')
		showToast(String((result.type === 'failure' && result.data?.message) || "Couldn't undo that."));
}

/**
 * Finishing a step, from its row, its lead or the floating check: it stays on the screen, says what
 * happened and offers it back.
 */
export const finishStep =
	(step: DueStep, busy: (is: boolean) => void = () => {}): SubmitFunction =>
	({ formData }) => {
		busy(true);
		const requestId = String(formData.get('requestId'));
		return async ({ result }) => {
			try {
				await refreshCareer();
				if (result.type === 'success')
					showToast('Step done. Set the next one.', {
						label: 'Undo',
						run: () => reopenStep(step, requestId),
						back: () => document.getElementById('steps-h')
					});
				else
					showToast(
						String((result.type === 'failure' && result.data?.message) || "Couldn't log the step.")
					);
			} finally {
				busy(false);
			}
		};
	};
