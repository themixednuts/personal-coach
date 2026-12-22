import { error } from '@sveltejs/kit';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readWeek } from '#lib/server/schedule.js';
import type { PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	event.depends('coach:agenda');
	const start = event.url.searchParams.get('start');
	if (start !== null && !/^\d{4}-\d{2}-\d{2}$/.test(start)) error(404, 'Week not found.');
	const week = await runLoad(event, readWeek(start), {
		notFound: 'Week not found.',
		unavailable: 'Schedule unavailable. Reload to try again.'
	});
	return { week };
};
