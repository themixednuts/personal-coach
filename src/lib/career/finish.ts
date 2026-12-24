import type { SubmitFunction } from '$app/forms';
import { postAction, problemText } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

/** Career's screen, and the shell around it: the badge, the bar's check and Today's line. */
export const refreshCareer = () => refreshQuietly('coach:career', 'coach:agenda');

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
	const fresh = await refreshCareer();
	if (result.type !== 'success') showToast(problemText(result, fresh, "Couldn't undo that."));
}

/**
 * Finishing a step, from its row, its lead or the bar's check: it stays on the screen, says what
 * happened and offers it back.
 */
export const finishStep =
	(step: DueStep, busy: (is: boolean) => void = () => {}): SubmitFunction =>
	({ formData }) => {
		busy(true);
		const requestId = String(formData.get('requestId'));
		return async ({ result }) => {
			try {
				const fresh = await refreshCareer();
				if (result.type === 'success')
					showToast('Step done. Set the next one.', {
						label: 'Undo',
						run: () => reopenStep(step, requestId),
						back: () => document.getElementById('steps-h')
					});
				else showToast(problemText(result, fresh, "Couldn't log the step."));
			} finally {
				busy(false);
			}
		};
	};
