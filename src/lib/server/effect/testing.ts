/**
 * Test layers: a scripted `HttpClient` and a `CoachApi` built on it, so programs run without a
 * coach-server. Only tests import this.
 */
import { Effect, Layer } from 'effect';
import { HttpClient, HttpClientError, HttpClientResponse } from 'effect/http';
import { layerOf, type CoachConfigShape } from './config.js';
import { layer as coachApiLayer } from './http.js';

export type Seen = { method: string; url: string; headers: Record<string, string>; body: unknown };

/** What the fake server does: answer, drop the connection, or never answer. */
export type Reply = (seen: Seen, attempt: number) => Response | 'network' | 'hang';

/** A scripted `HttpClient`; `seen` records every request it got. */
export function fakeHttp(reply: Reply) {
	const seen: Seen[] = [];
	const client = HttpClient.make((request, url) =>
		Effect.suspend(() => {
			const body =
				request.body._tag === 'Uint8Array'
					? JSON.parse(new TextDecoder().decode(request.body.body))
					: undefined;
			const entry: Seen = {
				method: request.method,
				url: url.href,
				headers: { ...request.headers },
				body
			};
			seen.push(entry);
			const answer = reply(entry, seen.length);
			if (answer === 'hang') return Effect.never;
			if (answer === 'network')
				return Effect.fail(
					new HttpClientError.HttpClientError({
						reason: new HttpClientError.TransportError({
							request,
							description: 'connection refused'
						})
					})
				);
			return Effect.succeed(HttpClientResponse.fromWeb(request, answer));
		})
	);
	return { seen, layer: Layer.succeed(HttpClient.HttpClient, client) };
}

/** `CoachApi` on a fake client. */
export function fakeCoachApi(reply: Reply, config: Partial<CoachConfigShape> = {}) {
	const http = fakeHttp(reply);
	return {
		seen: http.seen,
		layer: coachApiLayer.pipe(
			Layer.provide(Layer.merge(layerOf({ apiUrl: 'http://coach.test', ...config }), http.layer))
		)
	};
}

export const json = (body: unknown, status = 200) =>
	new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
