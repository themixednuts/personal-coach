import { json } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { MAX_BYTES } from '#lib/voice/wav.js';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { ParseOutcome } from '#lib/server/tell.js';
import { Transcription, transcribe } from '#lib/server/voice.js';
import type { RequestHandler } from './$types.js';

/**
 * One clip from the mic: `audio/wav`, ≤ 1 MiB, same origin. The body streams straight through
 * to coach-server (`/v1/voice/transcribe?parse=true`) and is never written anywhere. Answers
 * `{ ok: true, transcript, parse }` (parse is what `/v1/coach/parse` returns for the text; nothing
 * is saved), with `?for=cook` `{ ok: true, command }` and nothing of what else was said, or `{ ok: false, code, message }` with the server's own message.
 */
const answer = (status: number, body: Record<string, unknown>) =>
	json(body, { status, headers: { 'cache-control': 'private, no-store' } });

const fallback: Record<number, string> = {
	413: 'That clip is too long. Keep it under 30 seconds.',
	415: 'Send 16 kHz WAV audio.',
	422: "That recording couldn't be read. Try again.",
	429: 'Still transcribing the last clip.',
	504: 'Transcribing took too long. Try a shorter clip.'
};

const decodeParse = Schema.decodeUnknownOption(ParseOutcome);

export const POST: RequestHandler = (event) => {
	const { request, url } = event;
	const origin = request.headers.get('origin');
	if (origin && origin !== url.origin)
		return answer(403, { ok: false, code: 'forbidden', message: 'Same-origin only.' });
	if (!request.headers.get('content-type')?.startsWith('audio/wav'))
		return answer(415, { ok: false, code: 'invalidAudio', message: fallback[415] });
	const size = Number(request.headers.get('content-length'));
	if (!request.body || !Number.isFinite(size) || size > MAX_BYTES)
		return answer(413, { ok: false, code: 'invalidAudio', message: fallback[413] });
	const body = request.body;
	const exerciseId = url.searchParams.get('exerciseId') ?? undefined;
	const zone = url.searchParams.get('zone') ?? undefined;
	const cook = url.searchParams.get('for') === 'cook';
	return runEndpoint(
		event,
		Effect.gen(function* () {
			const response = yield* transcribe(body, {
				...(exerciseId ? { exerciseId } : {}),
				...(zone ? { zone } : {}),
				cook
			});
			const reply: unknown = yield* Effect.promise(() => response.json().catch(() => null));
			if (!response.ok) {
				const said = (reply ?? {}) as { code?: unknown; message?: unknown };
				return answer(response.status, {
					ok: false,
					code: typeof said.code === 'string' ? said.code : `http${response.status}`,
					message:
						typeof said.message === 'string'
							? said.message
							: (fallback[response.status] ?? "Voice isn't available right now.")
				});
			}
			const decoded = Schema.decodeUnknownOption(Transcription)(reply);
			if (decoded._tag === 'None')
				return answer(502, {
					ok: false,
					code: 'contract_mismatch',
					message: "The speech engine's answer couldn't be read."
				});
			if (cook) return answer(200, { ok: true, command: decoded.value.cook });
			const parsed = decoded.value.parse === null ? null : decodeParse(decoded.value.parse);
			return answer(200, {
				ok: true,
				transcript: decoded.value.transcript.trim(),
				parse: parsed && parsed._tag === 'Some' ? parsed.value : null
			});
		})
	);
};
