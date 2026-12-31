<script lang="ts">
	import { page } from '$app/state';
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import { dayLabel, clockTime, weekdayName } from '#lib/dates.js';
	import DayLine, { actionHref, dueText, splitTitle } from '#lib/schedule/DayLine.svelte';
	import Due from '#lib/supplements/Due.svelte';
	import AskCard from '#lib/ui/AskCard.svelte';
	import { areaMeta } from '#lib/workspaces.js';
	import type { PageProps } from './$types.js';

	/**
	 * Today: Up next, At a glance and the Schedule. Phones show one picked item in place
	 * of the day (`?item=`); wide screens keep the day on the left and the item on the right.
	 * Everything comes from `/v1/schedule/day` and the shell's reads.
	 */
	let { data }: PageProps = $props();
	const agenda = $derived(data.agenda);
	/** After midnight, before the owner slept: what is open from the day before. Its times are that day's. */
	const stillOpen = $derived(
		(agenda?.evening?.blocks ?? []).map((b) => ({ ...b, start: b.start.replace(/^\D+/, ''), state: 'later' as const }))
	);
	const asked = $derived(page.url.searchParams.get('item'));
	// A finished step has a new id, so an old link to it opens the day, not some other item.
	const picked = $derived([...(agenda?.blocks ?? []), ...stillOpen].some((b) => b.id === asked) ? asked : null);
	// Done blocks never come up next (the server also leaves them out of nextActionId).
	const open = $derived(agenda?.blocks.filter((b) => !b.done) ?? []);
	const upNext = $derived(
		open.find((b) => b.state === 'now') ??
			open.find((b) => b.id === agenda?.nextActionId) ??
			open.find((b) => b.state === 'next' || b.state === 'due' || b.state === 'later') ??
			null
	);
	// Wide screens open on Up next when nothing is picked.
	const item = $derived([...(agenda?.blocks ?? []), ...stillOpen].find((b) => b.id === picked) ?? upNext);
	const meta = $derived(item ? areaMeta(item.area) : null);
	const text = $derived(item ? splitTitle(item.title, item.area) : null);
	const ofEvening = $derived(!!item && stillOpen.some((b) => b.id === item.id));
	const when = $derived(!item || !agenda ? '' : ofEvening ? weekdayName(agenda.evening!.day) : dueText(item, agenda));
	const kindText = { block: 'Planned block', calendarEvent: 'Calendar event (read-only)', reminder: 'Reminder (read-only)' } as const;
	const sourceText = (source: string) =>
		source.endsWith('-preview') ? 'Preview from the schedule' : `${areaMeta(source).label} schedule`;

	/** "17:30 · in 42 min"; "Overdue since 10:30" already says the time. */
	const timed = (start: string, when: string) =>
		[/^\d/.test(start) && !when.includes(start) ? start : null, when].filter(Boolean).join(' · ');

	let shelf = $state<HTMLElement>();
	let mounted = $state(false);
	$effect(() => {
		mounted = true;
	});
	const scrollShelf = (step: 1 | -1) => shelf?.scrollBy({ left: step * 162 });
</script>

<svelte:head><title>{picked && text ? `${text.title} · Today` : 'Today · Personal Coach'}</title></svelte:head>

{#snippet hero()}
	{#if upNext}
		{@const m = areaMeta(upNext.area)}
		{@const t = splitTitle(upNext.title, upNext.area)}
		{@const w = agenda ? dueText(upNext, agenda) : ''}
		<section class="pc-hero" aria-labelledby="up-h">
			<div class="pc-card__head">
				<p class="pc-caption">Up next · {m.label}</p>
				{#if /^\d/.test(upNext.start) || w}
					<span class="pc-pill pc-pill--soon">{timed(upNext.start, w)}</span>
				{/if}
			</div>
			<h2 class="pc-hero__title" id="up-h">{t.title}</h2>
			{#if t.detail || upNext.minutes !== null}
				<p class="pc-hero__sub">{[t.detail, upNext.minutes !== null ? `${upNext.minutes} min` : null].filter(Boolean).join(' · ')}</p>
			{/if}
			{#if upNext.reason}<p class="pc-hero__sub reason">{upNext.reason}</p>{/if}
			<div class="pc-actions">
				{#if upNext.action}<a class="pc-btn pc-btn--sm" href={actionHref(upNext.action.href)}>{upNext.action.label}</a>{/if}
				{#if m.href}<a class="pc-btn pc-btn--sm pc-btn--ghost" href={m.href}>Open {m.label}</a>{/if}
			</div>
		</section>
	{:else if agenda}
		<section class="pc-hero" aria-labelledby="up-h">
			<p class="pc-caption">Up next</p>
			<h2 class="pc-hero__title" id="up-h">Nothing else on today</h2>
			<p class="pc-hero__sub">Capture anything that comes up with +.</p>
		</section>
	{/if}
{/snippet}

<div class="page today" class:picked={!!picked && !!item}>
	<div class="day">
		{#if data.ask}<AskCard {...data.ask} />{/if}
		{@render hero()}
		{#if data.due.length}<Due items={data.due} />{/if}

		{#if agenda && agenda.evening && stillOpen.length}
			<section aria-labelledby="open-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="open-h">Still open from {weekdayName(agenda.evening.day)}</h2></div>
				<div class="pc-card is-flush">
					<DayLine
						agenda={{ ...agenda, blocks: stillOpen, hasCurrent: true, nextActionId: null, nextActionWhen: null }}
						selected={picked}
						label="Still open"
						day={agenda.evening.day}
					/>
				</div>
			</section>
		{/if}

		{#if data.glance.length}
			<section aria-labelledby="glance-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="glance-h">At a glance</h2>
					{#if mounted}
						<div class="shelf-nav">
							<button class="pc-iconbtn is-sm" onclick={() => scrollShelf(-1)} aria-label="Scroll back"><ChevronLeft size={18} aria-hidden="true" /></button>
							<button class="pc-iconbtn is-sm" onclick={() => scrollShelf(1)} aria-label="Scroll on"><ChevronRight size={18} aria-hidden="true" /></button>
						</div>
					{/if}
				</div>
				<ul class="pc-shelf glance" bind:this={shelf} aria-labelledby="glance-h">
					{#each data.glance as g (g.id)}
						<li>
							<a class="pc-glance" href={g.href}>
								<span class="pc-glance__label"><span class="pc-dot" class:pc-dot--soon={g.hot}></span>{g.label}</span>
								<span class="pc-glance__value pc-num" class:is-word={!g.known || !/^[\d$−-]/.test(g.value)}
									>{g.value}{#if g.unit}<small>{g.unit}</small>{/if}</span
								>
								<span class="pc-glance__note">{g.note}</span>
							</a>
						</li>
					{/each}
				</ul>
			</section>
		{/if}

		{#if agenda}
			<section aria-labelledby="line-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="line-h">Schedule</h2>
					<span class="pc-sh__meta">{agenda.remaining} ahead</span>
				</div>
				{#each agenda.beforeBed as due (due.id)}
					<a class="pc-card overdue" href={due.action ? actionHref(due.action.href) : '/'}>
						<span class="pc-dot pc-dot--soon" aria-hidden="true"></span>
						<span>
							{due.title}
							<small>{dayLabel(due.at)}, {clockTime(due.at)}, when you're usually asleep</small>
						</span>
						<ChevronRight size={16} aria-hidden="true" />
					</a>
				{/each}
				{#if data.overdueSteps}
					<a class="pc-card overdue" href="/career">
						<span class="pc-dot pc-dot--soon" aria-hidden="true"></span>
						{data.overdueSteps === 1 ? '1 career step from an earlier day' : `${data.overdueSteps} career steps from earlier days`}
						<ChevronRight size={16} aria-hidden="true" />
					</a>
				{/if}
				{#if agenda.blocks.length}
					<div class="pc-card is-flush"><DayLine {agenda} selected={picked} /></div>
				{:else}
					<div class="pc-empty">
						<p class="pc-empty__title">Nothing scheduled</p>
						<p class="pc-empty__body">Plan a workout or a dinner and it shows up here.</p>
					</div>
				{/if}
				{#if agenda.failedSources.length}
					<p class="pc-section-note">Couldn't load: {agenda.failedSources.join(', ')}.</p>
				{/if}
			</section>
		{:else}
			<div class="pc-empty unavailable">
				<p class="pc-empty__title">Today's schedule is unavailable</p>
				<p class="pc-empty__body">The schedule service didn't answer. Reload to try again.</p>
			</div>
		{/if}
		<p class="more-links"><a href="/week">Week</a> · <a href="/more">Settings</a></p>
	</div>

	{#if item && meta && text}
		<article class="detail" aria-labelledby="detail-h">
			<a class="pc-back phone-back" href="/"><ChevronLeft size={22} aria-hidden="true" />Today</a>
			<div class="pc-head">
				<p class="pc-caption">{[meta.label, timed(item.start, when)].filter(Boolean).join(' · ')}</p>
				<h2 class="pc-large-title" id="detail-h">{text.title}</h2>
				{#if text.detail}<p class="pc-head__sub">{text.detail}</p>{/if}
			</div>
			<div class="pc-actions">
				{#if item.action && item.state !== 'past'}
					<a class="pc-btn pc-btn--primary" href={actionHref(item.action.href)}>{item.action.label}</a>
				{/if}
				{#if meta.href}<a class="pc-btn" href={meta.href}>Open {meta.label}</a>{/if}
			</div>
			<section aria-labelledby="why-h">
				<div class="pc-sh"><h3 class="pc-sh__title" id="why-h">{ofEvening ? "Why it's still open" : 'Why it is on today'}</h3></div>
								<dl class="pc-card is-flush">
					{#if item.reason}
						<div class="pc-row is-fact"><dt class="pc-row__meta">Reason</dt><dd>{item.reason}</dd></div>
					{/if}
					{#if item.done}
						<div class="pc-row is-fact"><dt class="pc-row__meta">Status</dt><dd>Done</dd></div>
					{/if}
					<div class="pc-row is-fact"><dt class="pc-row__meta">Source</dt><dd>{sourceText(item.source)}{text.detail ? ` · ${text.detail}` : ''}</dd></div>
					<div class="pc-row is-fact">
						<dt class="pc-row__meta">Kind</dt>
						<dd>{kindText[item.kind]}{item.minutes !== null ? ` · ${item.minutes} min` : ''}</dd>
					</div>
					{#if item.sample}
						<div class="pc-row is-fact"><dt class="pc-row__meta">Data</dt><dd>Sample, until real data replaces it</dd></div>
					{/if}
				</dl>
			</section>
			{#if meta.id === 'food' && data.dinner && /dinner/i.test(item.title)}
				{@const onHand = data.dinner.items.some((s) => s.breakdown.haveCount > 0)}
				<section aria-labelledby="dinner-h">
					<div class="pc-sh"><h3 class="pc-sh__title" id="dinner-h">Dinner from what is here</h3></div>
					{#if onHand}
						<ul class="pc-card is-flush pc-list">
							{#each data.dinner.items as s (s.dishId)}
								<li>
									<a class="pc-row" href="/food/recipes/{encodeURIComponent(s.id)}">
										<span class="pc-row__body">
											<span class="pc-row__title">{s.name}</span>
											<span class="pc-row__sub">{s.reasons.slice(0, 3).join(' · ')}</span>
										</span>
										<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
									</a>
								</li>
							{/each}
						</ul>
					{:else}
						<div class="pc-card">
							<p class="pc-callout">Nothing in the pantry matches a recipe yet, so there's nothing to rank.</p>
						</div>
					{/if}
				</section>
			{/if}
		</article>
	{/if}
</div>

<style>
	.today > .day > :first-child {
		margin-top: var(--space-2);
	}
	.shelf-nav {
		display: flex;
		gap: var(--space-2);
	}
	/* One height, so a taller card off screen doesn't push the next section away. */
	.glance {
		align-items: stretch;
	}
	.glance .pc-glance {
		height: 100%;
	}
	.is-word {
		font-size: 18px;
	}
	.reason {
		opacity: 0.65;
		font-size: 13px;
	}
	.unavailable {
		margin-top: var(--space-6);
	}
	.overdue {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--tap);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
		color: var(--ink);
		font-size: 15px;
		font-weight: 600;
		text-decoration: none;
	}
	.overdue small {
		display: block;
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 500;
	}
	.overdue > :global(svg) {
		flex: none;
		margin-left: auto;
		color: var(--ink-3);
	}
	.more-links {
		padding: var(--space-5) var(--space-1) 0;
		color: var(--ink-3);
		font-size: 13px;
	}
	.more-links a {
		color: var(--ink-2);
		font-weight: 600;
	}
	.pc-head {
		padding-inline: 0;
	}
	.pc-head .pc-large-title {
		margin-top: var(--space-1);
	}
	dd {
		font-size: 16px;
		line-height: 22px;
	}
	/* Phones: the day, or one picked item. */
	.detail {
		display: none;
	}
	.picked .detail {
		display: block;
	}
	.picked .day {
		display: none;
	}
	.phone-back {
		margin: 0 0 var(--space-2) calc(var(--space-1) * -1);
	}
	@media (min-width: 60rem) {
		.today {
			display: grid;
			grid-template-columns: minmax(320px, 352px) minmax(0, 1fr);
			gap: 0 var(--space-6);
			max-width: none;
			padding-right: 0;
		}
		.day,
		.picked .day {
			display: block;
		}
		.shelf-nav {
			display: none;
		}
		.glance {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			margin-bottom: 0;
		}
		.glance :global(.pc-glance) {
			width: auto;
			height: 100%;
		}
		.detail {
			display: block;
			align-self: stretch;
			min-height: 100%;
			margin-top: calc(var(--space-6) * -1);
			padding: var(--space-6) var(--space-8) 0;
			box-shadow: inset 1px 0 0 var(--hairline);
		}
		.detail .pc-actions {
			margin-top: 0;
		}
		.phone-back {
			display: none;
		}
		.pc-head {
			padding-top: 0;
		}
	}
</style>
