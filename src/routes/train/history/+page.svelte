<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { page } from '$app/state';
	import { ChevronLeft, ChevronRight, History, X } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { clockTime as time, dayLabel as dayName } from '#lib/dates.js';
	import { workoutTimes } from '#lib/fitness/when.js';
	import SessionDetail from '#lib/fitness/SessionDetail.svelte';
	import { besideSessions, measures, type HealthWorkout } from '#lib/health.js';
	import { once, postAction } from '#lib/ui/action.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Train · History (derived from StDone and the v2 lists): finished workouts, newest first. What
	 * Apple Health measured during a session shows under it and isn't counted again; the rest are
	 * workouts of their own.
	 */
	let { data, form }: PageProps = $props();

	/** Phones show the list or one workout; wide screens show both. */
	const picked = $derived(page.url.searchParams.has('session'));
	const sessions = $derived(data.history.flatMap((d) => d.sessions.map((s) => ({ ...s, date: d.date }))));
	const going = $derived(data.going);
	const beside = $derived(besideSessions(data.health ?? [], going ? [...sessions, going] : sessions));
	type Alone = HealthWorkout & { date: string };
	const list = $derived(
		[
			...sessions.map((s) => ({ kind: 'session' as const, at: s.finishedAt, id: s.id, session: s })),
			...(beside.alone as Alone[]).map((w) => ({ kind: 'health' as const, at: w.endedAt, id: w.id, workout: w }))
		].sort((a, b) => Date.parse(b.at) - Date.parse(a.at))
	);
	/** The open one is a workout of its day once it has a set. */
	const begun = $derived(going?.sets ? [going] : []);
	const days = $derived(new Set([...[...sessions, ...begun].map((s) => s.date), ...(beside.alone as Alone[]).map((w) => w.date)]));
	const trainedDays = $derived(days.size);
	const totalSets = $derived([...sessions, ...begun].reduce((n, s) => n + s.sets, 0));
	// Oldest first for the strip, so it reads left to right.
	const strip = $derived([...data.history].reverse());

	const remove =
		(workout: HealthWorkout): SubmitFunction =>
		() =>
		async ({ result }) => {
			await refreshQuietly('coach:history');
			// Without an answer it may be gone all the same: the list shows it.
			if (result.type !== 'success' && data.health?.some((w) => w.id === workout.id)) return showToast("Couldn't remove the workout. Try again.");
			showToast(`Removed ${workout.activity}.`, {
				label: 'Undo',
				run: async () => {
					await postAction('?/restoreHealth', { id: workout.id });
					await refreshQuietly('coach:history');
					if (!data.health?.some((w) => w.id === workout.id)) showToast("Couldn't bring the workout back. Try again.");
				}
			});
		};
</script>

<svelte:head><title>History · Train</title></svelte:head>

{#snippet removeButton(workout: HealthWorkout)}
	<form method="POST" action="?/removeHealth" use:enhance={once(remove(workout))}>
		<input type="hidden" name="id" value={workout.id} />
		<button class="pc-iconbtn remove" aria-label="Remove {workout.activity} from Apple Health, {time(workout.startedAt)}"><X size={16} aria-hidden="true" /></button>
	</form>
{/snippet}

{#snippet source(workout: HealthWorkout)}
	Measured by Apple Health{workout.sourceName ? ` · ${workout.sourceName}` : ''}
{/snippet}

{#snippet measuredWith(session: string)}
	{#each beside.withSession.get(session) ?? [] as w (w.id)}
		<div class="measured">
			<div>
				<p class="pc-row__sub pc-num">{w.activity} · {measures(w)}</p>
				<p class="pc-row__meta">{@render source(w)}</p>
			</div>
			{@render removeButton(w)}
		</div>
	{/each}
{/snippet}

<div class="page history" class:picked>
<div class="overview">
	{#if data.active}
		<div class="pc-card is-flush live">
		<a class="pc-row" href="/train/workout?session={data.active.id}">
			<span class="pc-dot pc-dot--soon"></span>
			<span class="pc-row__body"><span class="pc-row__title">{data.active.title}</span><span class="pc-row__sub"
					>{going ? `Open · ${dayName(going.date)}${going.loggedAt ? '' : ` · ${time(going.startedAt)}`} · ${going.sets} ${going.sets === 1 ? 'set' : 'sets'} so far` : 'In progress'}</span
				></span>
			<span class="pc-btn pc-btn--sm pc-btn--accent">Resume</span>
		</a>
		{#if going}{@render measuredWith(going.id)}{/if}
		</div>
	{/if}

	<section class="pc-card" aria-labelledby="span-h">
		<h2 class="pc-caption" id="span-h">Last {data.days} days</h2>
		<dl class="pc-triad">
			<div><dt class="pc-stat__label">Workouts</dt><dd class="pc-stat__value">{list.length + begun.length}</dd></div>
			<div><dt class="pc-stat__label">Sets</dt><dd class="pc-stat__value">{totalSets}</dd></div>
			<div><dt class="pc-stat__label">Days trained</dt><dd class="pc-stat__value">{trainedDays}</dd></div>
		</dl>
		<ol class="strip" aria-label="Days trained, oldest first">
			{#each strip as d (d.date)}
				<li class:is-on={days.has(d.date)} class:is-unknown={!d.known && !days.has(d.date)} title={dayName(d.date)}>
					<span class="pc-sr">{dayName(d.date)}: {days.has(d.date) ? 'trained' : d.known ? 'nothing logged' : 'unknown'}</span>
				</li>
			{/each}
		</ol>
		{#if data.missing}<p class="pc-section-note">{data.missing} {data.missing === 1 ? "day didn't" : "days didn't"} load, so these counts may be low.</p>{/if}
		{#if !data.health}<p class="pc-section-note">Workouts from Apple Health didn't load, so these counts may be low.</p>{/if}
		{#if form && 'message' in form}<p class="pc-error" role="alert">{form.message}</p>{/if}
	</section>

	<section aria-labelledby="done-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="done-h">Finished workouts</h2>
			<span class="pc-sh__meta">{list.length}</span>
		</div>
		{#if list.length}
			<ul class="pc-card is-flush pc-list">
				{#each list as item (item.id)}
					{#if item.kind === 'health'}
						{@const w = item.workout}
						<li class="pc-row">
							<span class="pc-row__body">
								<span class="pc-row__title">{w.activity}</span>
								<span class="pc-row__sub">{dayName(w.date)} · <span class="pc-num">{time(w.startedAt)}–{time(w.endedAt)}</span></span>
								<span class="pc-row__sub pc-num">{measures(w)}</span>
								<span class="pc-row__meta">{@render source(w)}</span>
							</span>
							{@render removeButton(w)}
						</li>
					{:else}
					{@const s = item.session}
					<li>
						<a class="pc-row" href="?session={s.id}" data-sveltekit-noscroll aria-current={s.id === data.openId ? 'true' : undefined}>
							<span class="pc-row__body">
								<span class="pc-row__title">{s.title}</span>
								<span class="pc-row__sub">{dayName(s.date)}{#if workoutTimes(s)}{' · '}<span class="pc-num">{workoutTimes(s)}</span>{/if}</span>
							</span>
							<span class="pc-row__trail pc-num">{s.sets} {s.sets === 1 ? 'set' : 'sets'}</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</a>
						{@render measuredWith(s.id)}
					</li>
					{/if}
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
{#if data.openId}
	<section class="detail" aria-label="Workout">
		<a class="pc-back back" href="/train/history" data-sveltekit-noscroll><ChevronLeft size={22} aria-hidden="true" />History</a>
		{#if data.open}
			<SessionDetail session={data.open} unit={data.unit} />
		{:else}
			<p class="pc-section-note">This workout didn't load. Reload to try again.</p>
		{/if}
	</section>
{/if}
</div>

<style>
	@media not (min-width: 60rem) {
		.history:not(.picked) .detail,
		.history.picked .overview {
			display: none;
		}
	}
	.back {
		margin-left: calc(var(--space-2) * -1);
	}
	@media (min-width: 60rem) {
		.history:has(.detail) {
			display: grid;
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			align-items: start;
			gap: var(--space-6);
		}
		.detail {
			position: sticky;
			top: var(--space-6);
		}
		.detail :global(.pc-head) {
			padding-top: 0;
		}
		.back {
			display: none;
		}
		.overview .pc-row[aria-current='true'] {
			background: var(--surface-2);
		}
	}
	.live {
		margin-bottom: var(--space-3);
	}
	.live .pc-dot {
		margin-left: var(--space-1);
	}
	.measured {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		margin: 0 var(--space-4) var(--space-3);
		padding: var(--space-2) 0 var(--space-2) var(--space-3);
		border-left: 3px solid var(--hairline);
	}
	.measured > div {
		flex: 1;
		min-width: 0;
	}
	.remove {
		width: 36px;
		height: 36px;
		color: var(--ink-3);
	}
	.pc-error {
		margin-top: var(--space-2);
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
