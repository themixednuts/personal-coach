import { fail, redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runEndpoint, runLoad } from '#lib/server/effect/sveltekit.js';
import { listMedia, uploadMedia } from '#lib/server/media.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	// Null renders "Couldn't load your photos"; a contract mismatch still fails loudly.
	const [photos, clips] = await runLoad(
		event,
		Effect.all([whenAvailable(listMedia('photo')), whenAvailable(listMedia('clip'))], {
			concurrency: 'unbounded'
		})
	);
	return {
		photos,
		clips,
		requestIds: [crypto.randomUUID(), crypto.randomUUID()] as const
	};
};

const photoTypes: Record<string, string> = {
	jpg: 'image/jpeg',
	jpeg: 'image/jpeg',
	png: 'image/png',
	webp: 'image/webp',
	heic: 'image/heic',
	heif: 'image/heic'
};

export const actions: Actions = {
	// The no-JavaScript path. With JavaScript, photos are re-encoded in the browser and
	// streamed through ./media instead.
	photo: async (event) => {
		const data = await event.request.formData();
		const file = data.get('file');
		if (!(file instanceof File) || file.size === 0)
			return fail(422, { message: 'Choose a photo.' });
		const type = file.type || photoTypes[file.name.split('.').pop()?.toLowerCase() ?? ''] || '';
		const headers = new Headers({
			'content-type': type,
			'x-media-kind': 'photo',
			'x-request-id': String(data.get('requestId') ?? '')
		});
		const takenOn = String(data.get('takenOn') ?? '');
		if (takenOn) headers.set('x-taken-on', takenOn);
		// The upload is a relay: any status comes back, and only an unreachable API is a 503.
		const response = await runEndpoint(event, uploadMedia(file, headers));
		if (response.ok) redirect(303, '/train/progress');
		if ([409, 413, 415, 422].includes(response.status))
			return fail(response.status, { message: await response.text() });
		return fail(503, { message: "Couldn't save photo. Try again." });
	}
};
