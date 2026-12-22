import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { noContent, removeMedia, updateMedia } from '#lib/server/media.js';
import type { RequestHandler } from './$types.js';

const nullableText = (value: unknown) =>
	value === null || typeof value === 'string' ? value : undefined;

export const PATCH: RequestHandler = async (event) => {
	const input: unknown = await event.request.json().catch(() => null);
	const record = input && typeof input === 'object' ? (input as Record<string, unknown>) : {};
	const changes: { takenOn?: string | null; label?: string | null } = {};
	if ('takenOn' in record) changes.takenOn = nullableText(record.takenOn);
	if ('label' in record) changes.label = nullableText(record.label);
	return runEndpoint(event, noContent(updateMedia(event.params.id, changes)));
};

export const DELETE: RequestHandler = (event) =>
	runEndpoint(event, noContent(removeMedia(event.params.id)));
