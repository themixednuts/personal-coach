<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronDown, ChevronLeft, ChevronRight, Dumbbell, MapPin } from '@lucide/svelte';
	import {
		areaLabel,
		dayTypeLabel,
		equipmentLabel,
		experienceLabel,
		goalLabel,
		placeEquipmentLabel,
		regionLabel
	} from '#lib/fitness/labels.js';
	import { howText, loadAim, setsText } from '#lib/fitness/aim.js';
	import { isNote } from '#lib/fitness/changes.js';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import PlanChanges from '#lib/fitness/PlanChanges.svelte';
	import StopNote from '#lib/fitness/StopNote.svelte';
	import TrainProgress from '#lib/fitness/TrainProgress.svelte';
	import { focusChoices, minuteChoices, overrideQuery } from '#lib/fitness/overrides.js';
	import { once } from '#lib/ui/action.js';
	import AskCard from '#lib/ui/AskCard.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import OpenCard from '#lib/workout/OpenCard.svelte';
	import type { PageProps } from './$types.js';

	/**
	 * Train · Plan (StFitPlan): today's workout at the chosen place, what is new in it and why, and
	 * whether it brings the owner closer to what they want. While one is open, that is the workout
	 * here, and the next one is only named.
	 */
	let { data, form }: PageProps = $props();
	const workout = $derived(data.workout);
	const chosen = $derived(data.chosen);

	const currentPlace = $derived(
		data.plan.locations.find((l) => l.id === (data.active?.locationId ?? workout?.locationId ?? chosen.location)) ??
			data.plan.locations.find((l) => l.isDefault) ??
			null
	);
	const minutes = $derived(workout?.minutes ?? chosen.minutes ?? data.plan.sessionMinutes ?? 45);
	const minutesText = $derived(`${minutes} min`);
	const focusText = $derived(chosen.focus ? dayTypeLabel[chosen.focus as keyof typeof dayTypeLabel] : 'Auto');
	const gear = $derived((currentPlace?.equipment ?? []).map((id) => placeEquipmentLabel[id] ?? id));
	const gearHref = $derived(currentPlace ? `/train/plan/places/${encodeURIComponent(currentPlace.id)}?from=fitness` : '/train/plan/places');
	/** The moves after this one in its superset, to do back to back. Said once, on the first. */
	const partners = (index: number) => {
		const all = workout?.exercises ?? [];
		const { superset } = all[index];
		if (superset === null || all.findIndex((one) => one.superset === superset) !== index) return [];
		return all.filter((one, i) => i > index && one.superset === superset).map((one) => one.name);
	};
	/** Trained in the last days, the most first. */
	const trained = $derived([...(workout?.rationale.areaSets ?? [])].filter((a) => a.sets > 0).sort((a, b) => b.sets - a.sets));
	const totalSets = $derived(workout?.exercises.reduce((n, e) => n + e.sets, 0) ?? 0);
	// The schedule's training block gives the time; without one the card just says Today.
	const block = $derived(data.agenda?.blocks.find((b) => b.area === 'fitness') ?? null);
	const status = $derived(
		data.finishedToday ? { text: 'Done', tone: 'done' } : { text: 'Planned', tone: '' }
	);
	// Target muscles: today's moves grouped by their primary areas.
	const muscles = $derived.by(() => {
		const by = new Map<string, { area: string; sets: number; moves: number }>();
		for (const e of workout?.exercises ?? [])
			for (const area of e.primaryAreas) {
				const m = by.get(area) ?? { area, sets: 0, moves: 0 };
				m.sets += e.sets;
				m.moves += 1;
				by.set(area, m);
			}
		return [...by.values()].sort((a, b) => b.sets - a.sets);
	});
	/** What wants an answer stands before the exercises. What is only good to know is under "Why this". */
	const asks = $derived((workout?.changes ?? []).filter((change) => !isNote(change)));
	const notes = $derived((workout?.changes ?? []).filter((change) => isNote(change) && !change.answered));
	const answerAction = $derived(`?/answer${overrideQuery(chosen).replace('?', '&')}`);
	const answerProblem = $derived(form?.about === 'change' ? form.message : undefined);
	const limited = $derived(!!workout?.rationale.inputs.activeLimitations.length);
	/** The muscles the one most useful piece of gear would add. */
	const added = $derived((workout?.gaps ?? []).filter((gap) => gap.addedBy));
	const and = new Intl.ListFormat('en-US', { type: 'conjunction' });
	const exclusionText = (reason: string, region?: string) =>
		({
			notWorkingSets: 'not strength work',
			noBodyMapArea: 'no muscle map',
			equipment: 'equipment not here',
			excludedByYou: 'excluded by you',
			tooHeavy: 'too heavy here for now',
			specialSetup: 'need a partner or a special setup',
			limitation: `${region ? regionLabel[region as keyof typeof regionLabel] : 'limitation'} limitation`,
			experience: 'experience level'
		})[reason] ?? reason;

	const sourceText = (source: string) =>
		({ request: 'chosen today', plan: 'from your plan', split: 'next in your split', goal: 'from your goal', default: 'default' })[
			source
		] ?? source;

	let shelf = $state<HTMLElement>();
	let mounted = $state(false);
	$effect(() => {
		mounted = true;
	});

</script>

<svelte:head>
	<title>{(data.active ?? workout) ? `${(data.active ?? workout)?.title} · Train` : 'Train · Personal Coach'}</title>
</svelte:head>

{#snippet choice(href: string, label: string, current: boolean)}
	<a class="pc-chip" {href} aria-current={current ? 'true' : undefined} data-sveltekit-noscroll data-sveltekit-replacestate>
		{label}
	</a>
{/snippet}

<div class="page train">
		<!-- Today-only place: it never changes the saved plan. -->
		<nav class="pc-chips is-scroll places" aria-label="Place, today only">
			<!-- The open workout stays where it is. -->
			{#each data.active ? [] : data.plan.locations as location (location.id)}
				<a
					class="pc-chip"
					href={overrideQuery(chosen, { location: location.id }) || '/train'}
					aria-current={location.id === currentPlace?.id ? 'true' : undefined}
					data-sveltekit-noscroll
					data-sveltekit-replacestate><MapPin size={16} aria-hidden="true" />{location.name}</a
				>
			{/each}
			{#if currentPlace}<a class="pc-chip is-soft" href={gearHref} aria-label="Edit gear at {currentPlace.name}">Edit gear</a>{/if}
		</nav>

		{#if data.ask}<AskCard {...data.ask} />{/if}

		{#if data.active}
			<OpenCard open={data.active} now={data.now} />
			{#if workout}
				<p class="pc-section-note">After this: {workout.title}, {totalSets} {totalSets === 1 ? 'set' : 'sets'}, about {workout.estimatedMinutes} min.</p>
			{/if}
		{:else if workout}
			<section class="pc-card session" aria-labelledby="session-h">
				<div class="pc-card__head">
					<div>
						<p class="pc-caption">Today{block && /^\d/.test(block.start) ? ` · ${block.start}` : ''}</p>
						<h2 class="pc-title" id="session-h">{workout.title}</h2>
					</div>
					<span class="pc-pill" class:pc-pill--soon={status.tone === 'soon'} class:pc-pill--done={status.tone === 'done'}>{status.text}</span>
				</div>
				<dl class="pc-stats stats">
					<div><dt class="pc-stat__label">Time</dt><dd class="pc-stat__value">{workout.estimatedMinutes}<small>of {minutes} min</small></dd></div>
					<div><dt class="pc-stat__label">Moves</dt><dd class="pc-stat__value">{workout.exercises.length}</dd></div>
					<div><dt class="pc-stat__label">Sets</dt><dd class="pc-stat__value">{totalSets}</dd></div>
					<div>
						<dt class="pc-stat__label">Done</dt>
						{#if data.setsToday === null}
							<dd class="pc-stat__value is-unknown">Unknown</dd>
						{:else}
							<dd class="pc-stat__value">{data.setsToday}<small>/ {totalSets}</small></dd>
						{/if}
					</div>
				</dl>
				<div class="pc-chips mods">
					<a class="pc-chip is-soft" href="#minutes-sheet" aria-label="Length: {minutesText}">{minutesText} <ChevronDown size={16} aria-hidden="true" /></a>
					<a class="pc-chip is-soft" href="#focus-sheet" aria-label="Focus: {focusText}">{focusText} <ChevronDown size={16} aria-hidden="true" /></a>
					<a class="pc-chip is-soft" href="#why">Why this{#if notes.length}{' '}· {notes.length} {notes.length === 1 ? 'note' : 'notes'}{/if}</a>
				</div>
				<!-- Start pins this workout on the server. -->
					<!-- The overrides ride in the action URL too, so a refused start re-renders the same workout. -->
					<form class="start" method="POST" action="?/start{overrideQuery(chosen).replace('?', '&')}" use:enhance={once()}>
						<input type="hidden" name="requestId" value={data.requestId} />
						{#if chosen.location}<input type="hidden" name="location" value={chosen.location} />{/if}
						{#if chosen.minutes}<input type="hidden" name="minutes" value={chosen.minutes} />{/if}
						{#if chosen.focus}<input type="hidden" name="focus" value={chosen.focus} />{/if}
						<button class="pc-btn pc-btn--lg pc-btn--primary">Start workout</button>
						{#if form?.message && form.about !== 'change'}<p class="pc-error" role="alert">{form.message}</p>{/if}
					</form>
			</section>

			<PlanChanges id="changes" title="What's new" changes={asks} unit={data.plan.units} action={answerAction} message={answerProblem} />

			{#if muscles.length}
				<section aria-labelledby="muscles-h">
					<div class="pc-sh">
						<h2 class="pc-sh__title" id="muscles-h">Target muscles</h2>
						{#if mounted}
							<div class="shelf-nav">
								<button class="pc-iconbtn is-sm" onclick={() => shelf?.scrollBy({ left: -180 })} aria-label="Scroll back"><ChevronLeft size={18} aria-hidden="true" /></button>
								<button class="pc-iconbtn is-sm" onclick={() => shelf?.scrollBy({ left: 180 })} aria-label="Scroll on"><ChevronRight size={18} aria-hidden="true" /></button>
							</div>
						{/if}
					</div>
					<!-- svelte-ignore a11y_no_noninteractive_tabindex (the cards have no links, so the shelf itself takes focus to scroll by keyboard) -->
					<ul class="pc-shelf" bind:this={shelf} aria-labelledby="muscles-h" tabindex="0">
						{#each muscles as m (m.area)}
							<li class="pc-musclecard">
								<span class="mini"><MuscleMap primary={[m.area]} label={areaLabel[m.area] ?? m.area} compact /></span>
								<span>
									<span class="pc-headline">{areaLabel[m.area] ?? m.area}</span>
									<span class="pc-row__meta">{m.moves} {m.moves === 1 ? 'move' : 'moves'}<br />{m.sets} {m.sets === 1 ? 'set' : 'sets'}</span>
								</span>
							</li>
						{/each}
					</ul>
					{#if workout.gaps.length}
						<p class="pc-section-note">
							No exercise your gear{limited ? ' and limitations allow' : ' allows'} is mainly for {#each workout.gaps as gap, i (gap.area)}{i ? (i === workout.gaps.length - 1 ? ' or ' : ', ') : ''}{(areaLabel[gap.area] ?? gap.area).toLowerCase()}{gap.helpedBy ? ` (${gap.helpedBy} helps)` : ''}{/each}.{#if added.length}{' '}With {added[0].addedBy} there would be one for {added.length === workout.gaps.length ? 'each' : and.format(added.map((gap) => (areaLabel[gap.area] ?? gap.area).toLowerCase()))}.{/if}
						</p>
					{/if}
				</section>
			{/if}

			<section aria-labelledby="moves-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="moves-h">{workout.exercises.length} {workout.exercises.length === 1 ? 'exercise' : 'exercises'}</h2>
					{#if gear.length}<span class="pc-sh__meta gear">{gear.join(' · ')}</span>{/if}
				</div>
				<ol class="pc-card is-flush pc-list">
					{#each workout.exercises as exercise, index (exercise.exerciseId)}
						{@const detail = data.exercises[index]}
						{@const needs = detail?.equipment.map((x) => equipmentLabel[x] ?? x).join(', ') || 'Bodyweight'}
						{@const load = loadAim(exercise, detail?.equipment ?? [], data.plan.units)}
						{@const others = partners(index)}
						<li>
							<a class="pc-row" href="/train/exercises/{exercise.exerciseId}?from=fitness">
								<span class="pc-thumb">
									<!-- The icon shows when there is no picture or it can't load (offline, not cached). -->
									<Dumbbell size={20} aria-hidden="true" />
									{#if detail?.thumbnailUrl}
										<img src={detail.thumbnailUrl} alt="" width="48" height="48" loading="lazy" onerror={(e) => e.currentTarget.remove()} />
									{/if}
								</span>
								<span class="pc-row__body">
									<span class="pc-row__title">{exercise.name}</span>
									<span class="pc-row__sub"
										>{[needs, exercise.primaryAreas.slice(0, 2).map((area) => areaLabel[area] ?? area).join(', '), detail && !detail.clip ? 'no clip' : '']
											.filter(Boolean)
											.join(' · ')}</span
									>
									{#if exercise.untilHard}<span class="basis">Stop with 1 or 2 reps left.</span>{/if}
									{#if exercise.basis}<span class="basis">{exercise.basis}</span>{/if}
									{#if exercise.lighterLoadNote}<span class="basis">{exercise.lighterLoadNote}</span>{/if}
									{#if others.length}<span class="basis">Back to back with {others.join(' and ')}</span>{/if}
								</span>
								<span class="pc-row__trail pc-num target">
									<span>{setsText(exercise)}</span>
									{#each [load, ...howText({ ...exercise, untilHard: false })].filter(Boolean) as part (part)}<small>{part}</small>{/each}
								</span>
								<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
							</a>
						</li>
					{/each}
				</ol>
				<StopNote />
			</section>
		{:else if data.noExercises}
			<div class="pc-empty" role="status">
				<span class="pc-empty__icon"><Dumbbell size={24} aria-hidden="true" /></span>
				<p class="pc-empty__title">Nothing fits here</p>
				<p class="pc-empty__body">{data.noExercises}</p>
				<div class="pc-actions"><a class="pc-btn" href={gearHref}>Edit gear</a></div>
			</div>
		{:else}
			<div class="pc-empty">
				<span class="pc-empty__icon"><Dumbbell size={24} aria-hidden="true" /></span>
				<p class="pc-empty__title">Workout unavailable</p>
				<p class="pc-empty__body">The workout service didn't answer. Reload to try again.</p>
			</div>
		{/if}

		{#if data.progress}<TrainProgress progress={data.progress} unit={data.plan.units} />{/if}

		<section aria-labelledby="more-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="more-h">More in Train</h2></div>
			<ul class="pc-card is-flush pc-list">
				<li>
					<a class="pc-row" href="/train/exercises">
						<span class="pc-row__body"><span class="pc-row__title">Exercise library</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
				<li>
					<a class="pc-row" href="/train/lessons">
						<span class="pc-row__body"><span class="pc-row__title">Movement lessons</span><span class="pc-row__sub">Hinging and bracing</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
				<li>
					<a class="pc-row" href="/train/plan">
						<span class="pc-row__body"><span class="pc-row__title">My plan</span><span class="pc-row__sub">Goal, days, places, limits</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
				<li>
					<a class="pc-row" href="/train/basis">
						<span class="pc-row__body"><span class="pc-row__title">What the plan looks at</span><span class="pc-row__sub">Your sets, Apple Health, and the studies behind it</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
				<li>
					<a class="pc-row" href="/train/progress">
						<span class="pc-row__body"><span class="pc-row__title">Clips and photos</span><span class="pc-row__sub">Your technique and how you change</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			</ul>
		</section>
</div>

<Sheet id="minutes-sheet" title="Length">
	<div class="pc-chips" role="group" aria-label="Length">
		{#each minuteChoices as m (m)}
			{@render choice(overrideQuery(chosen, { minutes: m }) || '/train', `${m} min`, `${m} min` === minutesText)}
		{/each}
	</div>
	<p class="pc-section-note">Today only.</p>
</Sheet>

<Sheet id="focus-sheet" title="Focus">
	<div class="pc-chips" role="group" aria-label="Focus">
		{@render choice(overrideQuery(chosen, { focus: null }) || '/train', 'Auto', !chosen.focus)}
		{#each focusChoices as focus (focus)}
			{@render choice(overrideQuery(chosen, { focus }), dayTypeLabel[focus], chosen.focus === focus)}
		{/each}
	</div>
	<p class="pc-section-note">Today only. Auto follows your split.</p>
</Sheet>

{#if workout}
	{@const r = workout.rationale}
	<Sheet id="why" title="Why this">
		<PlanChanges id="notes" title="Good to know" changes={notes} unit={data.plan.units} action={answerAction} message={answerProblem} />
		<dl class="pc-card is-flush facts">
			<div class="pc-row is-fact"><dt class="pc-row__meta">Day</dt><dd>{dayTypeLabel[workout.dayType]} · {sourceText(r.dayTypeSource)}</dd></div>
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Last {r.inputs.windowDays} days</dt>
				<dd>
					{#each r.dayTypes as d, i (d.dayType)}{i ? ' · ' : ''}<span class="pc-num">{d.setsInWindow}</span>
						{dayTypeLabel[d.dayType].toLowerCase()}{/each} sets
				</dd>
			</div>
			<div class="pc-row is-fact"><dt class="pc-row__meta">Goal</dt><dd>{goalLabel[r.inputs.goal]} · {experienceLabel[r.inputs.experienceUsed]}</dd></div>
			<div class="pc-row is-fact"><dt class="pc-row__meta">Place</dt><dd>{workout.locationName} · {sourceText(r.inputs.locationSource)}</dd></div>
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Time</dt>
				<dd>About {workout.estimatedMinutes} of {workout.minutes} min{workout.includeWarmup ? ', warm-up included' : ''}</dd>
			</div>
			{#if r.excluded.length}
				<div class="pc-row is-fact">
					<dt class="pc-row__meta">Left out</dt>
					<dd>
						{#each r.excluded as e, i (`${e.reason}${e.region ?? ''}`)}{i ? ' · ' : ''}<span class="pc-num">{e.count}</span>
							{exclusionText(e.reason, e.region)}{/each}
					</dd>
				</div>
			{/if}
			{#if trained.length}
				<div class="pc-row is-fact">
					<dt class="pc-row__meta">Sets by muscle, last {r.inputs.windowDays} days</dt>
					<dd>{#each trained as a, i (a.area)}{i ? ' · ' : ''}{areaLabel[a.area] ?? a.area} <span class="pc-num">{a.sets}</span>{/each}</dd>
				</div>
			{/if}
		</dl>
		<p class="pc-section-note">
			Fixed rules make this from your answers and what you logged. You add reps first, then weight. An exercise that hasn't improved in {data.progress?.loseFat
				? 8
				: 4} sessions is swapped. You can say no to every change. <a href="/train/basis">What the plan looks at, and its sources</a>
		</p>
	</Sheet>
{/if}

<style>
	.places {
		margin-bottom: var(--space-4);
	}
	.session .pc-title {
		margin-top: 2px;
	}
	.stats {
		margin-top: var(--space-4);
	}
	.stats dd {
		margin: 0;
	}
	.mods {
		margin-top: var(--space-4);
	}
	.start {
		display: block;
		margin-top: var(--space-4);
	}
	.shelf-nav {
		display: flex;
		gap: var(--space-2);
	}
	.mini {
		display: block;
		flex: none;
		width: 48px;
		padding: 4px 6px;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
	}
	.pc-musclecard .pc-row__meta {
		margin-top: 2px;
	}
	.gear {
		overflow: hidden;
		max-width: 60%;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.pc-error {
		margin-top: var(--space-2);
	}
	.basis {
		display: block;
		margin-top: 4px;
		color: var(--ink-2);
		font-size: 13px;
		line-height: 18px;
	}
	.target {
		display: grid;
		justify-items: end;
		align-self: start;
		max-width: 7.5rem;
		padding-top: 2px;
		text-align: end;
	}
	.target small {
		color: var(--ink-2);
		font-size: 12px;
		line-height: 16px;
		font-weight: 600;
	}
	.facts dd {
		margin: 0;
	}
	.pc-section-note a {
		color: var(--done);
		font-weight: 600;
	}
	@media (min-width: 60rem) {
		.shelf-nav {
			display: none;
		}
	}
</style>
