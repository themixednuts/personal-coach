import { deserialize, type ActionResult } from '$app/forms';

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
