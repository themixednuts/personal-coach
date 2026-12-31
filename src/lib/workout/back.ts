/** Changing the open workout from another screen leads to it: finished, or going on. */
import type { SubmitFunction } from '$app/forms';
import { goto } from '$app/navigation';
import { once } from '#lib/ui/action.js';
import { showToast } from '#lib/ui/toast.svelte.js';

export const toWorkout = (id: string): SubmitFunction =>
	once(() => async ({ result, update }) => {
		if (result.type === 'success')
			return goto(`/train/workout?session=${id}`, { invalidateAll: true });
		if (result.type !== 'failure') return update();
		showToast(String(result.data?.message ?? "Couldn't change the workout. Try again."));
	});
