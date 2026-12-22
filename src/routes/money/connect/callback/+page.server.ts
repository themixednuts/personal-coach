import { redirect } from '@sveltejs/kit';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { finishConnection } from '#lib/server/money/api.js';
import type { PageServerLoad } from './$types.js';

/**
 * Where the budget's consent page sends the browser back. coach-server trades the `code` for
 * tokens (PKCE, state checked); this page never sees them. A refusal or an expired sign-in says
 * so and offers to start again.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const params = event.url.searchParams;
	const denied = params.get('error');
	if (denied)
		return {
			message:
				denied === 'access_denied'
					? 'You declined access in your budget. Nothing was connected.'
					: `Your budget didn't connect (${denied.slice(0, 60)}).`
		};
	const code = params.get('code') ?? '';
	const state = params.get('state') ?? '';
	if (!code || !state)
		return { message: 'This sign-in link is incomplete. Start again from Settings › Budget.' };
	const finished = await runLoad(event, finishConnection(code, state));
	if (finished.kind === 'refused') return { message: finished.message };
	redirect(303, '/more/budget?connected=1');
};
