/**
 * How Money's forms behave once answered (with JavaScript):
 * - done: the page reloads its figures and says what happened;
 * - refused: the form stays, with fresh figures and a new requestId, so a corrected form is a new
 *   change checked against what the budget is now;
 * - no answer: nothing moves. The same form sent again is the same change, so it can't be saved
 *   twice, and the answer says whether it was.
 */
import { applyAction, type SubmitFunction } from '$app/forms';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import { maySaved } from './labels.js';

/** `busy` while sending; `done` once it went through. The form's name is its `data-form`. */
export const submitChange =
	(busy: (sending: boolean) => void, done: () => unknown = () => {}): SubmitFunction =>
	({ formElement, formData }) => {
		busy(true);
		return async ({ result, update }) => {
			try {
				if (result.type === 'success' && result.data && 'ok' in result.data) {
					// A form that adds something starts empty next time (`data-clear`).
					if ('clear' in formElement.dataset) formElement.reset();
					// An earlier refusal or preview is answered now.
					await applyAction({ ...result, data: undefined });
					await done();
					await refreshQuietly('all');
					showToast(String(result.data.message));
				} else if (result.type === 'error' && !(result.status && result.status < 500)) {
					// The browser never heard back, or the web server broke after sending.
					await applyAction({
						type: 'failure',
						status: 503,
						location: location.href,
						data: {
							form: formElement.dataset.form,
							message: maySaved,
							uncertain: true,
							requestId: String(formData.get('requestId') ?? '')
						}
					});
				} else {
					const refused = result.type === 'failure' && !result.data?.uncertain;
					await update({ reset: false, refreshAll: refused });
				}
			} finally {
				busy(false);
			}
		};
	};

/**
 * The requestId a form sends: the one it was sent with when no answer came (also without
 * JavaScript, where the page was rendered again), else this page's fresh one.
 */
export const keyFor = (answer: unknown, name: string, fresh: string | undefined) => {
	const kept = answer as { form?: string; uncertain?: boolean; requestId?: string } | null;
	return kept?.uncertain && kept.form === name && kept.requestId ? kept.requestId : fresh;
};
