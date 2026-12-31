import { appearanceCookie, parseAppearance } from '#lib/server/theme.js';
import { tabOrder } from '#lib/server/preferences.js';
import { readShell } from '#lib/server/shell.js';
import type { LayoutServerLoad } from './$types.js';

/** Cook mode is full screen: it shows no shell, so it skips its reads. */
const immersive = (path: string) => /^\/food\/recipes\/[^/]+\/cook$/.test(path);

export const load: LayoutServerLoad = async (event) => {
	const { cookies, url, depends } = event;
	depends('coach:agenda');
	const [tabs, shell] = await Promise.all([
		tabOrder(event),
		immersive(url.pathname) ? null : readShell(event)
	]);
	return {
		tabs,
		appearance: parseAppearance(cookies.get(appearanceCookie)),
		agenda: shell?.agenda ?? null,
		expected: shell?.expected ?? null,
		primary: shell?.primary ?? { workout: null, careerStep: null },
		status: shell?.status ?? {},
		glance: shell?.glance ?? [],
		overdueSteps: shell?.overdueSteps ?? 0,
		sample: shell?.sample ?? false,
		clock: shell?.clock ?? { date: '', time: null, now: Date.now() }
	};
};
