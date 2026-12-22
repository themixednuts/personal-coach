/** Browser side of progress media. Requests go through the SvelteKit proxy under `base`. */

export type MediaItem = {
	readonly id: string;
	readonly kind: 'photo' | 'clip';
	readonly mime: string;
	readonly bytes: number;
	readonly takenOn: string | null;
	readonly label: string | null;
	readonly durationMs: number | null;
	readonly createdAt: string;
	readonly deletedAt: string | null;
};

const base = '/train/progress/media';

export const fileUrl = (item: Pick<MediaItem, 'id'>) =>
	`${base}/${encodeURIComponent(item.id)}/file`;

export const photoTypes = ['image/jpeg', 'image/png', 'image/webp', 'image/heic'];
export const clipTypes = ['video/mp4', 'video/quicktime', 'video/webm'];
export const limits = { photo: 50 * 1024 * 1024, clip: 1024 * 1024 * 1024 };

const extensionTypes: Record<string, string> = {
	jpg: 'image/jpeg',
	jpeg: 'image/jpeg',
	png: 'image/png',
	webp: 'image/webp',
	heic: 'image/heic',
	heif: 'image/heic',
	mp4: 'video/mp4',
	m4v: 'video/mp4',
	mov: 'video/quicktime',
	webm: 'video/webm'
};

/** Some systems leave `File.type` empty for HEIC and MOV, so fall back to the extension. */
export const fileType = (file: File) =>
	file.type || extensionTypes[file.name.split('.').pop()?.toLowerCase() ?? ''] || '';

/** The file's last-modified day as YYYY-MM-DD in the local zone. */
export function fileDate(file: File) {
	if (!file.lastModified) return '';
	const d = new Date(file.lastModified);
	return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/**
 * Re-encodes a photo as JPEG at most 2560 px on the long edge. Decoding applies the EXIF
 * orientation and drawing to a canvas drops all metadata. Files the browser can't decode
 * (often HEIC) are returned unchanged.
 */
export async function prepareImage(file: File): Promise<{ body: Blob; type: string }> {
	const original = { body: file as Blob, type: fileType(file) };
	let bitmap: ImageBitmap;
	try {
		bitmap = await createImageBitmap(file, { imageOrientation: 'from-image' });
	} catch {
		return original;
	}
	try {
		const scale = Math.min(1, 2560 / Math.max(bitmap.width, bitmap.height));
		const canvas = document.createElement('canvas');
		canvas.width = Math.max(1, Math.round(bitmap.width * scale));
		canvas.height = Math.max(1, Math.round(bitmap.height * scale));
		const context = canvas.getContext('2d');
		if (!context) return original;
		context.fillStyle = '#fff';
		context.fillRect(0, 0, canvas.width, canvas.height);
		context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
		const blob = await new Promise<Blob | null>((resolve) =>
			canvas.toBlob(resolve, 'image/jpeg', 0.9)
		);
		return blob ? { body: blob, type: 'image/jpeg' } : original;
	} finally {
		bitmap.close();
	}
}

/** Reads a clip's length from its metadata, or null if the browser can't tell quickly. */
export function probeDuration(file: Blob): Promise<number | null> {
	return new Promise((resolve) => {
		const url = URL.createObjectURL(file);
		const video = document.createElement('video');
		const done = (ms: number | null) => {
			clearTimeout(timer);
			video.removeAttribute('src');
			video.load();
			URL.revokeObjectURL(url);
			resolve(ms);
		};
		const timer = setTimeout(() => done(null), 5000);
		video.preload = 'metadata';
		video.muted = true;
		video.onloadedmetadata = () =>
			done(Number.isFinite(video.duration) ? Math.round(video.duration * 1000) : null);
		video.onerror = () => done(null);
		video.src = url;
	});
}

type UploadMeta = {
	kind: MediaItem['kind'];
	type: string;
	takenOn?: string;
	label?: string;
	durationMs?: number | null;
};

/**
 * Uploads with progress and resolves to the saved item. Rejects with a short message
 * that can be shown as is.
 */
export function upload(
	body: Blob,
	meta: UploadMeta,
	onprogress?: (fraction: number) => void
): Promise<MediaItem> {
	return new Promise((resolve, reject) => {
		const fallback = "Couldn't save. Try again.";
		const xhr = new XMLHttpRequest();
		xhr.open('POST', base);
		xhr.setRequestHeader('content-type', meta.type);
		xhr.setRequestHeader('x-media-kind', meta.kind);
		xhr.setRequestHeader('x-request-id', crypto.randomUUID());
		if (meta.takenOn) xhr.setRequestHeader('x-taken-on', meta.takenOn);
		if (meta.label) xhr.setRequestHeader('x-label', encodeURIComponent(meta.label.slice(0, 120)));
		if (meta.durationMs != null) xhr.setRequestHeader('x-duration-ms', String(meta.durationMs));
		xhr.upload.onprogress = (event) => {
			if (event.lengthComputable) onprogress?.(event.loaded / event.total);
		};
		xhr.onload = () => {
			if (xhr.status === 200 || xhr.status === 201) {
				try {
					resolve(JSON.parse(xhr.responseText) as MediaItem);
				} catch {
					reject(new Error(fallback));
				}
			} else if ([409, 413, 415, 422].includes(xhr.status) && xhr.responseText.length < 200) {
				reject(new Error(xhr.responseText || fallback));
			} else {
				reject(new Error(fallback));
			}
		};
		xhr.onerror = () => reject(new Error("Couldn't reach your server. Try again."));
		xhr.send(body);
	});
}

async function call(url: string, init: RequestInit) {
	const response = await fetch(url, init).catch(() => null);
	return response?.ok ?? false;
}

const itemUrl = (id: string) => `${base}/${encodeURIComponent(id)}`;

export const updateMedia = (
	id: string,
	changes: { takenOn?: string | null; label?: string | null }
) =>
	call(itemUrl(id), {
		method: 'PATCH',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify(changes)
	});

export const removeMedia = (id: string) => call(itemUrl(id), { method: 'DELETE' });

export const restoreMedia = (id: string) => call(`${itemUrl(id)}/restore`, { method: 'POST' });
