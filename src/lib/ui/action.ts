import { deserialize, type ActionResult } from '$app/forms';

/**
 * Keeps the page's query on a form's `?/action`. An enhanced form ends on its action's address, so
 * `/career?lead=…` would close the lead, and `/money?month=…` go back to this month.
 */
export function keepQuery({ target }: SubmitEvent) {
	const form = target as HTMLFormElement;
	const action = form.getAttribute('action');
	if (!action?.startsWith('?/')) return;
	const to = new URL(action, location.href);
	for (const [key, value] of new URLSearchParams(location.search))
		if (!key.startsWith('/') && !to.searchParams.has(key)) to.searchParams.append(key, value);
	form.setAttribute('action', to.search.replace(/^\?%2F([^=&]*)=?/, '?/$1') + to.hash);
	// Read by now, by `use:enhance` and by the browser; the page's query may differ next time.
	setTimeout(() => form.setAttribute('action', action));
}

/**
 * What to say when a change didn't go through. A refusal has its reason. No clear answer (a timeout,
 * a dropped connection) may still have been saved: after a refresh the page shows whether it was.
 */
export function problemText(result: ActionResult, refreshed: boolean, fallback: string) {
	if (result.type === 'failure' && result.status < 500)
		return String(result.data?.message ?? fallback);
	return refreshed
		? 'No clear answer. This is what was saved.'
		: 'No connection. Try again in a moment.';
}

/** Calls a SvelteKit form action from script (e.g. for Undo), exactly as `use:enhance` would. */
export async function postAction(
	action: string,
	fields: Record<string, string | number | readonly string[]>
): Promise<ActionResult> {
	const body = new FormData();
	for (const [key, value] of Object.entries(fields)) {
		if (Array.isArray(value)) for (const item of value) body.append(key, item);
		else body.append(key, String(value));
	}
	try {
		const response = await fetch(action, {
			method: 'POST',
			body,
			headers: { accept: 'application/json', 'x-sveltekit-action': 'true' }
		});
		return deserialize(await response.text());
	} catch {
		return {
			type: 'error',
			status: 503,
			error: { status: 503, message: "Couldn't reach the server." }
		};
	}
}
