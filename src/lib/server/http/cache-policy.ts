/**
 * Every page holds the owner's data, so nothing SvelteKit renders may be stored by a shared
 * cache (tech design §4.2). Routes that chose their own policy (image relays) keep it. Headers
 * are changed in place; the body is never buffered.
 */
export function privateNoStore(response: Response) {
	const set = (target: Response) => {
		if (!target.headers.has('cache-control'))
			target.headers.set('cache-control', 'private, no-store');
		// WebMCP tools are this origin's only: no embedded frame may register or call them (§5.1).
		target.headers.set('permissions-policy', 'tools=(self)');
		return target;
	};
	try {
		return set(response);
	} catch {
		// A relayed `fetch` response has immutable headers: wrap it (the body still streams).
		return set(new Response(response.body, response));
	}
}
