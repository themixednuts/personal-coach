/** `/v1/media` contracts (progress photos and form clips). */
import { Schema } from 'effect';

export const MediaItem = Schema.Struct({
	id: Schema.String,
	kind: Schema.Literals(['photo', 'clip']),
	mime: Schema.String,
	bytes: Schema.Number,
	sha256: Schema.String,
	takenOn: Schema.NullOr(Schema.String),
	label: Schema.NullOr(Schema.String),
	durationMs: Schema.NullOr(Schema.Number),
	createdAt: Schema.String,
	deletedAt: Schema.NullOr(Schema.String)
});
export type MediaItem = typeof MediaItem.Type;
export type MediaKind = MediaItem['kind'];

/** `GET /v1/media?kind=`: newest first. */
export const MediaList = Schema.Array(MediaItem);
