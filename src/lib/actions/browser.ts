/**
 * The executor wired to this app in the browser: same-origin fetch to `/api/actions/{name}`,
 * the in-app confirm dialog, SvelteKit refresh and toasts (with Undo when the action offers
 * one). Loaded lazily by its callers (the WebMCP runtime), never in the main bundle.
 */
import { mount, unmount } from 'svelte';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import Confirm from './Confirm.svelte';
import {
	createExecutor,
	type ActionReply,
	type ConfirmRequest,
	type ExecutorDeps
} from './executor.js';

const call: ExecutorDeps['call'] = async (name, body, signal) => {
	const response = await fetch(`/api/actions/${encodeURIComponent(name)}`, {
		method: 'POST',
		credentials: 'same-origin',
		headers: { 'content-type': 'application/json', accept: 'application/json' },
		body: JSON.stringify(body),
		signal
	});
	const reply = (await response.json().catch(() => null)) as ActionReply | null;
	return (
		reply ?? { ok: false, code: 'unreachable', message: "Couldn't reach the app.", retryable: true }
	);
};

function confirm(request: ConfirmRequest, signal?: AbortSignal) {
	return new Promise<boolean>((resolve, reject) => {
		let dialog: ReturnType<typeof mount> | null = null;
		const finish = (value: boolean | Error) => {
			signal?.removeEventListener('abort', onAbort);
			if (dialog) void unmount(dialog);
			dialog = null;
			if (value instanceof Error) reject(value);
			else resolve(value);
		};
		const onAbort = () => finish(signal?.reason ?? new DOMException('Aborted', 'AbortError'));
		signal?.addEventListener('abort', onAbort, { once: true });
		dialog = mount(Confirm, {
			target: document.body,
			props: { request, onanswer: (ok: boolean) => finish(ok) }
		});
	});
}

function done(reply: ActionReply) {
	void refreshQuietly('all');
	const undo = reply.undo as { tool: string; input: unknown; label: string } | undefined;
	showToast(
		reply.message ?? 'Done.',
		undo
			? {
					label: undo.label,
					run: () =>
						void call(undo.tool, { input: undo.input, context: {} }).then((result) => {
							void refreshQuietly('all');
							showToast(result.ok ? 'Undone.' : (result.message ?? "Couldn't undo."));
						})
				}
			: undefined
	);
}

export const executor = createExecutor({ call, confirm, done, newId: () => crypto.randomUUID() });
