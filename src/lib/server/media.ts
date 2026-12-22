/**
 * Progress photos and form clips (`/v1/media`). Lists decode through the contract; files and
 * uploads are relayed as streams, never buffered.
 */
import { Effect } from 'effect';
import { MediaList, type MediaKind } from './contracts/media.js';
import { exec, get, segment, stream } from './effect/http.js';

export type { MediaItem, MediaKind } from './contracts/media.js';

/** Saved photos or clips, newest first. */
export const listMedia = (kind: MediaKind) => get(`/v1/media?kind=${kind}`, MediaList);

const pick = (headers: Headers, names: string[]) => {
	const picked = new Headers();
	for (const name of names) {
		const value = headers.get(name);
		if (value) picked.set(name, value);
	}
	return picked;
};

const uploadHeaders = [
	'content-type',
	'x-media-kind',
	'x-request-id',
	'x-taken-on',
	'x-label',
	'x-duration-ms'
];

/**
 * Streams an upload to the API. Large clips take as long as they take, so only the caller's
 * abort limits it. Any status comes back as-is (409/413/415/422 carry a message).
 */
export const uploadMedia = (body: ReadableStream<Uint8Array> | Blob, headers: Headers) =>
	stream('POST', '/v1/media', { headers: pick(headers, uploadHeaders), body });

/** A saved file, Range and ETag aware. */
export const readMediaFile = (id: string, headers: Headers) =>
	stream('GET', `/v1/media/${segment(id)}/file`, {
		headers: pick(headers, ['range', 'if-none-match'])
	});

const itemPath = (id: string, suffix = '') => `/v1/media/${segment(id)}${suffix}`;

export const updateMedia = (
	id: string,
	changes: { takenOn?: string | null; label?: string | null }
) => exec('PATCH', itemPath(id), changes);

/** Soft delete: the file stays on the server and `restoreMedia` brings it back. */
export const removeMedia = (id: string) => exec('DELETE', itemPath(id));

export const restoreMedia = (id: string) => exec('POST', itemPath(id, '/restore'));

/** A cached image (recipe or exercise photo) by API path, ETag aware. */
export const cachedImage = (path: string, headers: Headers) =>
	stream('GET', path, { headers: pick(headers, ['if-none-match']) });

/** 204 for the browser once a JSON write went through. */
export const noContent = Effect.as(new Response(null, { status: 204 }));

const relayedHeaders = [
	'content-type',
	'content-length',
	'content-range',
	'accept-ranges',
	'cache-control',
	'etag',
	'x-content-type-options'
];

/** Passes an API response through to the browser, streaming the body. */
export function relay(response: Response) {
	const headers = pick(response.headers, relayedHeaders);
	const empty = response.status === 204 || response.status === 304;
	return new Response(empty ? null : response.body, { status: response.status, headers });
}
