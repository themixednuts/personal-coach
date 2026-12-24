/**
 * Voice through coach-server (endpoints-phase-a "Voice in"): Hex transcribes on the owner's PC.
 * - `GET /v1/voice/status`: the state and its reason, shown as is under a disabled mic;
 * - `GET /v1/voice/models` and `POST /v1/voice/models/{id}/prepare` (the only path that
 *   downloads, owner-initiated from Settings › Voice; progress as server-sent events);
 * - `POST /v1/voice/transcribe?parse=true`: one WAV clip → transcript and the parse outcome.
 * No audio is kept on any hop; transcripts aren't stored.
 */
import { Duration, Effect, Schema } from 'effect';
import { isUnavailable } from './effect/errors.js';
import { exchange, get, segment, stream } from './effect/http.js';

export const voiceStates = [
	'ready',
	'disabled',
	'notInstalled',
	'hexNotRunning',
	'unsupported',
	'modelUnknown',
	'modelNotPrepared',
	'unavailable'
] as const;

export const VoiceStatus = Schema.Struct({
	state: Schema.String,
	reason: Schema.NullOr(Schema.String),
	backend: Schema.NullOr(Schema.String),
	hexVersion: Schema.NullOr(Schema.String),
	model: Schema.String,
	language: Schema.String,
	modelReady: Schema.Boolean,
	modelDownloadBytes: Schema.NullOr(Schema.Number)
});
export type VoiceStatus = typeof VoiceStatus.Type;

export const VoiceModels = Schema.Struct({
	backend: Schema.NullOr(Schema.String),
	models: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			name: Schema.String,
			installed: Schema.Boolean,
			verified: Schema.Boolean,
			downloadBytes: Schema.NullOr(Schema.Number),
			languages: Schema.Array(Schema.String),
			supportsLanguageDetection: Schema.Boolean,
			selected: Schema.Boolean
		})
	)
});
export type VoiceModels = typeof VoiceModels.Type;

/** What the mic shows. `ready` is the only state where it records; `hint` is the server's reason. */
export type MicState = { state: string; hint: string | null };

const unreachable: MicState = { state: 'unreachable', hint: "Can't reach your coach server." };

export const readVoiceStatus = get('/v1/voice/status', VoiceStatus);

export const micState = readVoiceStatus.pipe(
	Effect.map((status): MicState =>
		status.state === 'ready'
			? { state: 'ready', hint: null }
			: { state: status.state, hint: status.reason ?? "Voice isn't available right now." }
	),
	Effect.catchIf(isUnavailable, () => Effect.succeed(unreachable))
);

export type ModelsAnswer =
	| { kind: 'models'; models: VoiceModels }
	| { kind: 'unavailable'; code: string; message: string };

/** Hex's catalog, or Hex's state when it can't be reached (503 `{code, message}`). */
export const readVoiceModels = Effect.gen(function* () {
	const answer = yield* exchange('GET', '/v1/voice/models');
	if (answer.status === 200) {
		const models = yield* Schema.decodeUnknownEffect(VoiceModels)(answer.body).pipe(
			Effect.orElseSucceed(() => null)
		);
		if (models) return { kind: 'models', models } as ModelsAnswer;
	}
	const body = (answer.body ?? {}) as { code?: unknown; message?: unknown };
	return {
		kind: 'unavailable',
		code: typeof body.code === 'string' ? body.code : `http${answer.status}`,
		message: typeof body.message === 'string' ? body.message : "Hex's model list isn't available."
	} as ModelsAnswer;
});

/**
 * Starts the model download and relays Hex's progress events as is. Only an owner's press calls
 * this (Settings › Voice); nothing starts it automatically. No timeout: a download takes minutes
 * and the owner's request (or closing the page) ends it.
 */
export const prepareModel = (id: string, language: string) =>
	stream(
		'POST',
		`/v1/voice/models/${segment(id)}/prepare?language=${encodeURIComponent(language)}`,
		{ headers: new Headers({ accept: 'text/event-stream' }) }
	);

/**
 * Sends one WAV clip (≤ 1 MiB), read as something told to the coach, or as said in cook mode. No
 * retry (a retry would upload the audio again); 25 s at most (the server gives up at 20 s). Any status comes back for the endpoint.
 */
export const transcribe = (
	body: ReadableStream<Uint8Array>,
	query: { exerciseId?: string; zone?: string; cook?: boolean } = {}
) => {
	const params = new URLSearchParams({ parse: query.cook ? 'cook' : 'true' });
	if (query.exerciseId) params.set('exerciseId', query.exerciseId);
	if (query.zone) params.set('zone', query.zone);
	return stream('POST', `/v1/voice/transcribe?${params}`, {
		headers: new Headers({ 'content-type': 'audio/wav' }),
		body
	}).pipe(
		Effect.timeoutOrElse({
			duration: Duration.seconds(25),
			orElse: () =>
				Effect.succeed(
					Response.json(
						{ code: 'voiceTimeout', message: 'Transcribing took too long. Try a shorter clip.' },
						{ status: 504 }
					)
				)
		})
	);
};

/** What can be said in cook mode with messy hands. `name` is the timer meant, as said. */
export const CookCommand = Schema.Union([
	Schema.Struct({ kind: Schema.Literals(['next', 'back', 'repeat']) }),
	Schema.Struct({
		kind: Schema.Literals(['startTimer', 'stopTimer']),
		name: Schema.NullOr(Schema.String)
	})
]);
export type CookCommand = typeof CookCommand.Type;

export const Transcription = Schema.Struct({
	transcript: Schema.String,
	durationMs: Schema.Number,
	model: Schema.String,
	language: Schema.String,
	backend: Schema.NullOr(Schema.String),
	parse: Schema.NullOr(Schema.Unknown),
	parseError: Schema.NullOr(Schema.Unknown),
	cook: Schema.NullOr(CookCommand)
});
