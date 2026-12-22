<script lang="ts">
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import { actionHref, splitTitle } from '#lib/schedule/DayLine.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { areaMeta } from '#lib/workspaces.js';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const week = $derived(data.week);

	const utc = (day: string) => new Date(`${day}T00:00:00Z`);
	const shift = (day: string, by: number) => {
		const d = utc(day);
		d.setUTCDate(d.getUTCDate() + by);
		return d.toISOString().slice(0, 10);
	};
	const md = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' });
	const dayLabel = new Intl.DateTimeFormat('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' });
	const range = $derived(`${md.format(utc(week.start))} – ${md.format(utc(week.end))}`);
	// Earlier days are dimmed whole; today dims only what has passed.
	const dimmed = (day: string, state: string) => day < week.today || state === 'past';
	const failed = $derived([...new Set(week.days.flatMap((d) => d.failedSources))]);
	const isThisWeek = $derived(week.days.some((d) => d.isToday));
</script>

<svelte:head><title>Week · Personal Coach</title></svelte:head>

<div class="page week">
	<PageHeader title="Week" subtitle={range} back={{ href: '/', label: 'Today' }} />

	<nav class="pc-chips range" aria-label="Week">
		<a class="pc-chip" href="/week?start={shift(week.start, -7)}" data-sveltekit-noscroll><ChevronLeft size={16} aria-hidden="true" />Previous</a>
		{#if !isThisWeek}<a class="pc-chip" href="/week">This week</a>{/if}
		<a class="pc-chip" href="/week?start={shift(week.start, 7)}" data-sveltekit-noscroll>Next<ChevronRight size={16} aria-hidden="true" /></a>
	</nav>
	{#if failed.length}
		<p class="pc-section-note" role="status">Couldn't load {failed.join(', ')}. Showing other items.</p>
	{/if}

	<div class="days">
		{#each week.days as day (day.date)}
			<section class="pc-section" aria-labelledby="day-{day.date}">
				<h2 class="pc-sh" id="day-{day.date}" class:today={day.isToday}>
					{dayLabel.format(utc(day.date)).replace(',', '')}{day.isToday ? ' · today' : ''}
					<span class="pc-num">{day.blocks.length || 'open'}</span>
				</h2>
				{#if day.blocks.length}
					<ul class="pc-card is-flush pc-list">
						{#each day.blocks as block (block.id)}
							{@const meta = areaMeta(block.area)}
							{@const text = splitTitle(block.title, block.area)}
							<li class:past={dimmed(day.date, block.state)}>
								<svelte:element this={block.action ? 'a' : 'div'} class="pc-row" href={block.action ? actionHref(block.action.href) : undefined}>
									<span class="pc-row__lead time" class:all-day={!/^\d/.test(block.start)}>{block.start}</span>
									<span class="pc-row__body">
										<span class="pc-row__meta area">{meta.label}</span>
										<span class="pc-row__title">{text.title}</span>
										{#if text.detail}<span class="pc-row__sub">{text.detail}</span>{/if}
										{#if block.reason}<span class="pc-row__meta">{block.reason}</span>{/if}
									</span>
									{#if block.done}<span class="pc-pill pc-pill--done">Done</span>{/if}
									{#if block.action}<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />{/if}
								</svelte:element>
							</li>
						{/each}
					</ul>
				{/if}
			</section>
		{/each}
	</div>
</div>

<style>
	.range {
		margin-bottom: var(--space-2);
	}
	.today {
		color: var(--accent);
	}
	.time {
		width: 52px;
		place-items: start;
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	.time.all-day {
		font-size: 12px;
		font-weight: 600;
	}
	.area {
		margin-top: 0;
		font-size: 11px;
		font-weight: 700;
		letter-spacing: 0.05em;
		text-transform: uppercase;
	}
	.pc-row {
		align-items: start;
	}
	.past .pc-row__title,
	.past .time {
		color: var(--ink-3);
	}
	@media (min-width: 60rem) {
		.days {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 0 var(--space-6);
		}
		.days > :global(.pc-section:nth-child(2)) {
			margin-top: 0;
		}
	}
</style>
