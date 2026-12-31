import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { showsWorkout } from '#lib/server/notifications.js';
import type { RequestHandler } from './$types.js';

/** A browser with notifications says whether the workout is on its screen (`notify.svelte.ts`). */
export const POST: RequestHandler = async (event) => {
	const form = await event.request.formData().catch(() => null);
	const id = String(form?.get('id') ?? '');
	if (!/^[0-9a-f]{64}$/.test(id)) return new Response(null, { status: 422 });
	const visible = form?.get('visible') === 'true';
	return runEndpoint(
		event,
		Effect.as(showsWorkout(id, visible), new Response(null, { status: 204 }))
	);
};
