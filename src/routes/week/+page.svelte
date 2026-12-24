<script lang="ts">
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import { clockIn, clockTime, plusDays } from '#lib/dates.js';
	import { besideSessions, measures } from '#lib/health.js';
	import { actionHref, splitTitle } from '#lib/schedule/DayLine.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { areaMeta } from '#lib/workspaces.js';
	import type { PageProps } from './$types.js';

	/**
	 * A week of the schedule. Days gone by show what was logged on them, or say nothing was; what
	 * was only planned is over. Seven columns when the window has room, a list of days otherwise.
	 */
	let { data }: PageProps = $props();
	const week = $derived(data.week);

	const utc = (day: string) => new Date(`${day}T00:00:00Z`);
	const md = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' });
	const weekday = new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: 'UTC' });
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	// The year goes without saying only while it is this one.
	const year = (day: string) => (day.slice(0, 4) === week.today.slice(0, 4) ? '' : `, ${day.slice(0, 4)}`);
	const range = $derived(
		`${md.format(utc(week.start))}${year(week.start) === year(week.end) ? '' : year(week.start)} – ${md.format(utc(week.end))}${year(week.end)}`
	);
	const failed = $derived([...new Set(week.days.flatMap((d) => d.failedSources))]);
	const isThisWeek = $derived(week.days.some((d) => d.isToday));

	type Row = {
		key: string;
		time: string;
		area: string;
		title: string;
		detail: string | null;
		note: string | null;
		done: boolean;
		sample: boolean;
		href?: string;
	};
	type Day = (typeof week.days)[number];
	type Finished = NonNullable<(typeof data.trained)[string]>[number];
	const finished = (w: Finished): Row => ({
		key: w.id,
		time: clockTime(clockIn(w.startedAt, w.zone)),
		area: 'Train',
		title: w.title,
		detail: `${w.sets} ${w.sets === 1 ? 'set' : 'sets'}`,
		note: null,
		done: true,
		sample: false,
		href: `/train/history?session=${w.id}`
	});
	/** The day's blocks, with the workout done in place of the one planned. */
	function planned(day: Day): Row[] {
		const trained = data.trained[day.date] ?? [];
		const rows = day.blocks.filter((block) => !(trained.length && block.done && block.source === 'fitness')).map(row);
		if (!trained.length) return rows;
		const at = (r: Row) => (r.time === 'All day' ? '' : r.time);
		return [...rows, ...trained.map(finished)].sort((a, b) => at(a).localeCompare(at(b)));
	}
	const row = (block: Day['blocks'][number]): Row => {
			const text = splitTitle(block.title, block.area);
			return {
				key: block.id,
				time: block.start,
				area: areaMeta(block.area).label,
				title: text.title,
				detail: text.detail,
				note: block.reason,
				done: block.done,
				sample: block.sample,
				href: block.action ? actionHref(block.action.href) : undefined
			};
	};
	/** Of the whole week: after a trip, Apple Health's copy can be on the day before or after. */
	const sessions = $derived(Object.values(data.logged).flatMap((log) => log?.workouts ?? []));
	function logged(day: Day): Row[] {
		const log = data.logged[day.date];
		const rows: Row[] = (log?.workouts ?? []).map(finished);
		for (const w of besideSessions(log?.health ?? [], sessions).alone)
			rows.push({
				key: w.id,
				time: clockTime(w.startedAt),
				area: 'Train',
				title: w.activity,
				detail: measures(w),
				note: 'Apple Health',
				done: true,
				sample: false,
				href: '/train/history'
			});
		rows.sort((a, b) => a.time.localeCompare(b.time));
		if (log && log.weightLb !== null)
			rows.push({
				key: `${day.date}-weight`,
				time: '',
				area: 'Body',
				title: `${log.weightLb.toFixed(1)} lb`,
				detail: null,
				note: null,
				done: true,
				sample: false,
				href: '/train/body'
			});
		if (log?.foods)
			rows.push({
				key: `${day.date}-food`,
				time: '',
				area: 'Food',
				title: `${log.foods} ${log.foods === 1 ? 'food' : 'foods'} logged`,
				detail: log.kcal === null ? null : `${log.kcalPartial ? '≥ ' : ''}${fmt(log.kcal)} kcal`,
				note: null,
				done: true,
				sample: false,
				href: `/food?day=${day.date}`
			});
		// Workouts and food above come from their own records; the rest are checked-off items.
		return [...rows, ...planned(day).filter((r) => r.done && r.area !== 'Train')];
	}
	const days = $derived(
		week.days.map((day) => {
			const past = day.date < week.today;
			return { ...day, past, rows: past ? logged(day) : planned(day), unread: past && !data.logged[day.date] };
		})
	);
</script>

<svelte:head><title>Week · Personal Coach</title></svelte:head>

<div class="page week">
	<PageHeader title="Week" subtitle={range} back={{ href: '/', label: 'Today' }} />

	<nav class="pc-chips range" aria-label="Week">
		<a class="pc-chip" href="/week?start={plusDays(week.start, -7)}" data-sveltekit-noscroll><ChevronLeft size={16} aria-hidden="true" />Previous</a>
		{#if !isThisWeek}<a class="pc-chip" href="/week">This week</a>{/if}
		<a class="pc-chip" href="/week?start={plusDays(week.start, 7)}" data-sveltekit-noscroll>Next<ChevronRight size={16} aria-hidden="true" /></a>
	</nav>
	{#if failed.length}
		<p class="pc-section-note" role="status">Couldn't load {failed.join(', ')}. Showing other items.</p>
	{/if}

	<div class="days">
		{#each days as day (day.date)}
			<section class="day" class:past={day.past} class:today={day.isToday} aria-labelledby="day-{day.date}">
				<h2 id="day-{day.date}">
					<span class="wd">{weekday.format(utc(day.date))}</span>
					<span class="pc-num">{md.format(utc(day.date))}</span>
					{#if day.isToday}<span class="now">Today</span>{/if}
				</h2>
				{#if day.rows.length}
					<ul class="pc-card is-flush pc-list">
						{#each day.rows as row (row.key)}
							<li>
								<svelte:element this={row.href ? 'a' : 'div'} class="pc-row" href={row.href}>
									<span class="time" class:all-day={!/^\d/.test(row.time)}>{row.time}</span>
									<span class="pc-row__body">
										<span class="pc-caption">{row.area}</span>
										<span class="pc-row__title">{row.title}</span>
										{#if row.detail}<span class="pc-row__sub">{row.detail}</span>{/if}
										{#if row.note}<span class="pc-row__meta">{row.note}</span>{/if}
										{#if row.sample || (row.done && !day.past)}
											<span class="pc-tags">
												{#if row.done && !day.past}<span class="pc-pill pc-pill--done">Done</span>{/if}
												{#if row.sample}<span class="pc-tag">Sample</span>{/if}
											</span>
										{/if}
									</span>
								</svelte:element>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="none">{day.unread ? "Didn't load" : day.past ? 'Nothing logged' : 'Nothing planned'}</p>
				{/if}
			</section>
		{/each}
	</div>
</div>

<style>
	.range {
		margin-bottom: var(--space-5);
	}
	.day + .day {
		margin-top: var(--space-6);
	}
	h2 {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		padding: 0 var(--space-1) var(--space-3);
		color: var(--ink-2);
		font-size: 15px;
		line-height: 22px;
		font-weight: 600;
	}
	.wd {
		color: var(--ink);
		font-size: 18px;
		font-weight: 700;
	}
	.now {
		margin-left: auto;
		color: var(--accent);
		font-size: 13px;
		font-weight: 700;
	}
	.pc-row {
		align-items: start;
	}
	.time {
		flex: none;
		width: 48px;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	.time.all-day {
		font-size: 12px;
	}
	.none {
		padding: 0 var(--space-1);
		color: var(--ink-3);
		font-size: 14px;
	}
	.today .pc-card {
		box-shadow:
			0 0 0 2px var(--ink),
			var(--shadow-card);
	}
	.past .pc-card {
		background: none;
		box-shadow: inset 0 0 0 1px var(--line);
	}
	.past :is(.wd, .pc-row__title) {
		color: var(--ink-2);
	}

	@media (min-width: 60rem) {
		.week {
			max-width: none;
		}
		.days {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
			align-items: start;
			gap: var(--space-6) var(--space-4);
			margin-top: var(--space-4);
		}
		.day + .day {
			margin-top: 0;
		}
	}
	/* Room for the whole week: a column a day, today the widest. */
	@media (min-width: 78rem) {
		.days {
			display: flex;
			gap: var(--space-2);
		}
		.day {
			flex: 1 1 0;
			min-width: 0;
		}
		.day.today {
			flex-grow: 1.3;
		}
		h2 {
			flex-wrap: wrap;
			gap: 0 6px;
			min-height: 48px;
			align-content: start;
			font-size: 14px;
		}
		.wd {
			font-size: 16px;
		}
		.now {
			flex-basis: 100%;
			margin: 0;
		}
		.pc-row {
			flex-direction: column;
			gap: 2px;
			min-height: 0;
			padding: var(--space-3);
		}
		.time,
		.time.all-day {
			width: auto;
			font-size: 13px;
			line-height: 18px;
		}
		.time:empty {
			display: none;
		}
		.pc-row__body {
			width: 100%;
		}
		.pc-row__title {
			font-size: 14px;
			line-height: 19px;
			hyphens: auto;
		}
		.pc-row__sub {
			font-size: 13px;
			line-height: 18px;
		}
		.none {
			padding-top: var(--space-3);
			font-size: 13px;
		}
	}
</style>
