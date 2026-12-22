import { redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { prepareModel } from '#lib/server/voice.js';
import type { RequestHandler } from './$types.js';

const modelPattern = /^[a-z0-9_-]{1,80}$/;
const languagePattern = /^([a-z]{2,3}|auto)$/;

/** The last `event: ok|error` in a server-sent event stream, with its data. */
function outcomeOf(text: string): 'ok' | string {
	let result = 'interrupted';
	for (const block of text.split(/\r?\n\r?\n/)) {
		const name = /^event:\s*(\w+)/m.exec(block)?.[1];
		if (name === 'ok') result = 'ok';
		if (name === 'error') {
			try {
				const data = JSON.parse(/^data:\s*(.*)$/m.exec(block)?.[1] ?? '{}') as { code?: unknown };
				result = typeof data.code === 'string' ? data.code : 'error';
			} catch {
				result = 'error';
			}
		}
	}
	return result;
}

/**
 * The owner's "Download speech model" press: the only path that downloads (Hex's
 * `POST /v1/voice/models/{id}/prepare`). With JavaScript the page asks for `text/event-stream`
 * and Hex's progress events are relayed as is. A plain form post (no JavaScript) waits for the
 * end and comes back to Settings › Voice with the outcome.
 */
export const POST: RequestHandler = async (event) => {
	const { request, url } = event;
	const origin = request.headers.get('origin');
	if (origin && origin !== url.origin) return new Response('Same-origin only.', { status: 403 });
	const form = await request.formData().catch(() => null);
	const model = String(form?.get('model') ?? '');
	const language = String(form?.get('language') ?? 'en');
	if (!modelPattern.test(model) || !languagePattern.test(language))
		return new Response('Choose a model and language.', { status: 422 });
	const streaming = request.headers.get('accept')?.includes('text/event-stream') ?? false;
	const response = await runEndpoint(
		event,
		Effect.map(prepareModel(model, language), (upstream) => upstream)
	);
	if (streaming)
		return new Response(response.body, {
			status: response.status,
			headers: {
				'content-type': response.headers.get('content-type') ?? 'text/plain; charset=utf-8',
				'cache-control': 'private, no-store'
			}
		});
	const text = await response.text().catch(() => '');
	const outcome = response.ok ? outcomeOf(text) : `http${response.status}`;
	redirect(303, `/more/voice?prepared=${encodeURIComponent(outcome)}#download`);
};
