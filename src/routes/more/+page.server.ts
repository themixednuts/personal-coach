import { fail, redirect } from '@sveltejs/kit';
import { isActionFailure, runAction } from '#lib/server/effect/sveltekit.js';
import { rememberTabOrder, saveTabOrder, tabOrder } from '#lib/server/preferences.js';
import { moveTab, tabIds, type TabId } from '#lib/workspaces.js';
import type { Actions } from './$types.js';

const isTab = (value: unknown): value is TabId => tabIds.includes(value as TabId);
const enhanced = (request: Request) => request.headers.has('x-sveltekit-action');
/** Plain posts from the Tabs sheet go back to the screen it was opened on. */
const back = (form: FormData) => {
	const to = String(form.get('to') ?? '');
	return to.startsWith('/') && !to.startsWith('//') ? to : '/more';
};

export const actions: Actions = {
	/** Moves one tab up or down (`move=id:1` or `move=id:-1`). */
	tabs: async (event) => {
		const { cookies, url, request } = event;
		const form = await request.formData();
		const [id, step] = String(form.get('move') ?? '').split(':');
		if (!isTab(id) || (step !== '1' && step !== '-1'))
			return fail(422, { message: "Can't move that tab." });
		const order = await tabOrder(event);
		const next = moveTab(order, id, Number(step) as 1 | -1);
		if (!next) return fail(422, { message: "Can't move that tab." });
		const saved = await runAction(event, saveTabOrder(next), {
			failure: () => ({ message: "Couldn't save the order. Try again." })
		});
		if (isActionFailure(saved)) return saved;
		rememberTabOrder(cookies, url, next);
		if (!enhanced(request)) redirect(303, back(form));
		return { tabs: next };
	}
};
