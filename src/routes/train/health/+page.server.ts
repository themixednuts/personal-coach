import { Effect } from 'effect';
import { isoDay } from '#lib/dates.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readFacts, readReceived } from '#lib/server/health.js';
import type { PageServerLoad } from './$types.js';

const periods = [28, 91, 365];

/** Train · Health: each day's facts from Apple Health, and what the phone is doing. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:health');
	const asked = Number(event.url.searchParams.get('days'));
	const days = periods.includes(asked) ? asked : periods[0];
	const [facts, mail] = await runLoad(
		event,
		Effect.all([readFacts({ days }), whenAvailable(readReceived)], { concurrency: 'unbounded' })
	);
	const now = Date.now();
	return { facts, mail, days, periods, now, today: facts.days.at(-1)?.day ?? isoDay(now) };
};
