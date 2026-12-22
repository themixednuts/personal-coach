import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { readPreferences, saveVoice, type VoiceChange } from '#lib/server/preferences.js';
import { readVoiceModels, readVoiceStatus } from '#lib/server/voice.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Settings › Voice: Hex's state, the chosen model and language, and the model download. The
 * download is the owner's press only (`./prepare`); loading this page never starts it.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const [status, models, prefs] = await runLoad(
		event,
		Effect.all([whenAvailable(readVoiceStatus), readVoiceModels, whenAvailable(readPreferences)], {
			concurrency: 'unbounded'
		})
	);
	const prepared = event.url.searchParams.get('prepared');
	return {
		status,
		models,
		voice: prefs ? { ...prefs.voice, version: prefs.version } : null,
		prepared: prepared === 'ok' ? ('ok' as const) : prepared ? { code: prepared } : null
	};
};

const languagePattern = /^([a-z]{2,3}|auto)$/;
const modelPattern = /^[a-z0-9_-]{1,80}$/;

export const actions: Actions = {
	/** Saves on/off, model or language (each partial) against the version shown. */
	save: async (event) => {
		const form = await event.request.formData();
		const version = Number(form.get('version'));
		const change: VoiceChange = {};
		if (form.has('enabled')) change.enabled = form.get('enabled') === 'true';
		const model = String(form.get('model') ?? '');
		if (model) {
			if (!modelPattern.test(model)) return fail(422, { message: 'Choose a model from the list.' });
			change.model = model;
		}
		const language = String(form.get('language') ?? '');
		if (language) {
			if (!languagePattern.test(language)) return fail(422, { message: 'Choose a language.' });
			change.language = language;
		}
		if (!Number.isInteger(version) || !Object.keys(change).length)
			return fail(422, { message: 'Nothing to save.' });
		return runAction(event, Effect.as(saveVoice(change, version), { saved: true }), {
			redirectTo: () => '/more/voice',
			failure: (problem) => ({
				message:
					problem.status === 409
						? 'Voice settings changed elsewhere. Check them and save again.'
						: problem.message
			})
		});
	}
};
