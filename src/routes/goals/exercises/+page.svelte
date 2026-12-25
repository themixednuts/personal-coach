<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronRight, Search, X } from '@lucide/svelte';
	import { commonTargets, targetText } from '#lib/fitness/targets.js';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/** A number to reach on one exercise, and a day to reach it by. Both are optional. */
	let { data, form }: PageProps = $props();
	const chosen = $derived(data.chosen);
	const measure = $derived(chosen?.target?.measure ?? null);
	const kind = $derived(chosen?.target ? (measure?.kind ?? 'none') : chosen?.bodyweight ? 'reps' : 'load');
	const common = $derived(commonTargets.filter((c) => !data.targets.some((t) => t.exerciseId === c.id)));
	const wrote = $derived(data.profile.goal.exercise.trim());
	const href = (id: string) => `/goals/exercises?exercise=${encodeURIComponent(id)}`;
	const kinds = [
		['reps', 'Reps'],
		['load', 'Weight'],
		['seconds', 'Time'],
		['none', 'No number']
	] as const;
</script>

<svelte:head><title>Exercise targets · Goals</title></svelte:head>

<div class="page narrow">
	{#if chosen}
		<PageHeader title={chosen.name} back={{ href: '/goals/exercises', label: 'Exercise targets' }} />
		<form class="target" method="POST" action="?/save&exercise={encodeURIComponent(chosen.id)}" use:enhance={once()}>
			<input type="hidden" name="exerciseId" value={chosen.id} />
			<div class="pc-seg wide" role="radiogroup" aria-label="Target">
				{#each kinds as [value, label] (value)}
					<label><input type="radio" name="kind" {value} defaultChecked={kind === value} />{label}</label>
				{/each}
			</div>
			<div class="pc-card is-flush pc-list">
				<label class="pc-field for-reps"
					><span>In a row</span><input name="reps" class="pc-num" inputmode="numeric" autocomplete="off" placeholder="10" defaultValue={measure?.kind === 'reps' ? measure.reps : ''} /></label
				>
				<label class="pc-field for-load"
					><span>Weight, {data.units}</span><input name="weight" class="pc-num" inputmode="decimal" autocomplete="off" placeholder="135" defaultValue={measure?.kind === 'load' ? measure.weight : ''} /></label
				>
				<label class="pc-field for-load"
					><span>Reps</span><input name="loadReps" class="pc-num" inputmode="numeric" autocomplete="off" defaultValue={measure?.kind === 'load' ? measure.reps : 5} /></label
				>
				<input type="hidden" name="unit" value={measure?.kind === 'load' ? measure.unit : data.units} />
				<label class="pc-field for-seconds"
					><span>Seconds</span><input name="seconds" class="pc-num" inputmode="numeric" autocomplete="off" placeholder="60" defaultValue={measure?.kind === 'seconds' ? measure.seconds : ''} /></label
				>
				<label class="pc-field"><span>By, optional</span><input name="by" type="date" min={data.today} defaultValue={chosen.target?.by ?? ''} /></label>
			</div>
			{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
			<button class="pc-btn pc-btn--lg pc-btn--primary">Save</button>
		</form>
	{:else}
		<PageHeader title="Exercise targets" back={{ href: '/goals', label: 'Goals' }} />
		{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
		{#if data.targets.length}
			<ul class="pc-card is-flush pc-list">
				{#each data.targets as target (target.exerciseId)}
					<li class="row">
						<a class="pc-row" href={href(target.exerciseId)}>
							<span class="pc-row__body"><span class="pc-row__title">{target.name}</span><span class="pc-row__sub">{targetText(target)}</span></span>
						</a>
						<form method="POST" action="?/remove" use:enhance={once()}>
							<input type="hidden" name="exerciseId" value={target.exerciseId} />
							<button class="pc-iconbtn" aria-label="Remove {target.name}"><X size={18} aria-hidden="true" /></button>
						</form>
					</li>
				{/each}
			</ul>
		{/if}

		<section aria-labelledby="add-h">
			<h2 class="pc-sh" id="add-h">Add one</h2>
			<form class="pc-search" method="GET" role="search">
				<Search size={18} aria-hidden="true" />
				<label class="pc-sr" for="target-q">Search exercises</label>
				<input id="target-q" type="search" name="q" placeholder={wrote || 'Search exercises'} autocomplete="off" defaultValue={data.q} />
			</form>
			{#if data.found}
				<ul class="pc-card is-flush pc-list found">
					{#each data.found as exercise (exercise.id)}
						<li>
							<a class="pc-row" href={href(exercise.id)}>
								<span class="pc-row__body"><span class="pc-row__title">{exercise.name}</span></span>
								<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
							</a>
						</li>
					{:else}
						<li class="pc-row"><span class="pc-row__body">Nothing by that name.</span></li>
					{/each}
				</ul>
			{:else}
				<div class="pc-chips common">
					{#if wrote}<a class="pc-chip" href="/goals/exercises?q={encodeURIComponent(wrote)}">{wrote}</a>{/if}
					{#each common as exercise (exercise.id)}<a class="pc-chip" href={href(exercise.id)}>{exercise.name}</a>{/each}
				</div>
			{/if}
		</section>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.target {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
		min-width: 0;
		padding-inline: var(--space-1);
	}
	.for-reps,
	.for-load,
	.for-seconds {
		display: none;
	}
	.target:has(input[value='reps']:checked) .for-reps,
	.target:has(input[value='load']:checked) .for-load,
	.target:has(input[value='seconds']:checked) .for-seconds {
		display: flex;
	}
	.pc-field {
		border-radius: 0;
		background: none;
		box-shadow: none;
	}
	.row {
		display: flex;
		align-items: center;
		padding-inline-end: var(--space-2);
	}
	.row .pc-row {
		flex: 1;
		min-width: 0;
	}
	.found,
	.common {
		margin-top: var(--space-3);
	}
</style>
