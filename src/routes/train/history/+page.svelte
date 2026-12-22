<script lang="ts">
	import { ChevronRight, History } from '@lucide/svelte';
	import type { PageProps } from './$types.js';

	/** Train · History (derived from StDone and the v2 lists): finished workouts, newest first. */
	let { data }: PageProps = $props();

	const dayName = (iso: string) =>
		new Intl.DateTimeFormat('en-US', { weekday: 'short', month: 'short', day: 'numeric' }).format(new Date(`${iso}T12:00`));
	const time = (iso: string) => new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit' }).format(new Date(iso));
	const sessions = $derived(data.history.flatMap((d) => d.sessions.map((s) => ({ ...s, date: d.date }))));
	const trainedDays = $derived(data.history.filter((d) => d.sessions.length).length);
	const totalSets = $derived(sessions.reduce((n, s) => n + s.sets, 0));
	// Oldest first for the strip, so it reads left to right.
	const strip = $derived([...data.history].reverse());
</script>

<svelte:head><title>History · Train</title></svelte:head>

<div class="page history">
	{#if data.active}
		<div class="pc-card is-flush live">
		<a class="pc-row" href="/train/workout?session={data.active.id}">
			<span class="pc-dot pc-dot--soon"></span>
			<span class="pc-row__body"><span class="pc-row__title">{data.active.title}</span><span class="pc-row__sub">In progress</span></span>
			<span class="pc-btn pc-btn--sm pc-btn--accent">Resume</span>
		</a>
		</div>
	{/if}

	<section class="pc-card" aria-labelledby="span-h">
		<h2 class="pc-caption" id="span-h">Last {data.days} days</h2>
		<dl class="pc-triad">
			<div><dt class="pc-stat__label">Workouts</dt><dd class="pc-stat__value">{sessions.length}</dd></div>
			<div><dt class="pc-stat__label">Sets</dt><dd class="pc-stat__value">{totalSets}</dd></div>
			<div><dt class="pc-stat__label">Days trained</dt><dd class="pc-stat__value">{trainedDays}</dd></div>
		</dl>
		<ol class="strip" aria-label="Days trained, oldest first">
			{#each strip as d (d.date)}
				<li class:is-on={d.sessions.length > 0} class:is-unknown={!d.known} title={dayName(d.date)}>
					<span class="pc-sr">{dayName(d.date)}: {!d.known ? 'unknown' : d.sessions.length ? 'trained' : 'rest'}</span>
				</li>
			{/each}
		</ol>
		{#if data.missing}<p class="pc-section-note">{data.missing} {data.missing === 1 ? "day didn't" : "days didn't"} load, so these counts may be low.</p>{/if}
	</section>

	<section aria-labelledby="done-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="done-h">Finished workouts</h2>
			<span class="pc-sh__meta">{sessions.length}</span>
		</div>
		{#if sessions.length}
			<ul class="pc-card is-flush pc-list">
				{#each sessions as s (s.id)}
					<li>
						<a class="pc-row" href="/train/workout?session={s.id}">
							<span class="pc-row__body">
								<span class="pc-row__title">{s.title}</span>
								<span class="pc-row__sub">{dayName(s.date)} · finished <span class="pc-num">{time(s.finishedAt)}</span></span>
							</span>
							<span class="pc-row__trail pc-num">{s.sets} {s.sets === 1 ? 'set' : 'sets'}</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</a>
					</li>
				{/each}
			</ul>
		{:else}
			<div class="pc-empty">
				<span class="pc-empty__icon"><History size={24} aria-hidden="true" /></span>
				<p class="pc-empty__title">No finished workouts</p>
				<p class="pc-empty__body">Workouts you finish in the last {data.days} days show up here with their sets.</p>
				<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="/train">Today's workout</a></div>
			</div>
		{/if}
	</section>
</div>

<style>
	.live {
		margin-bottom: var(--space-3);
	}
	.live .pc-dot {
		margin-left: var(--space-1);
	}
	.pc-triad {
		margin: var(--space-2) calc(var(--space-2) * -1) 0;
	}
	.pc-triad dd {
		margin: 0;
	}
	.strip {
		display: grid;
		grid-template-columns: repeat(14, minmax(0, 1fr));
		gap: 4px;
		margin-top: var(--space-3);
	}
	.strip li {
		height: 24px;
		border-radius: var(--radius-xs);
		background: var(--surface-3);
	}
	.strip li.is-on {
		background: var(--done);
	}
	.strip li.is-unknown {
		background: repeating-linear-gradient(135deg, var(--surface-3) 0 3px, transparent 3px 6px);
	}
</style>
