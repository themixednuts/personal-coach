<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { monthDay } from '#lib/dates.js';
	import type { TrainProgress } from '#lib/server/plan.js';
	import { bestText, directionText, fromTo } from './progress.js';
	import { fromLb, type LoadUnit } from './units.js';

	/** Whether the owner gets closer to what they want, from logged sets and weigh-ins only. */
	let { progress, unit }: { progress: TrainProgress; unit: LoadUnit } = $props();
	/** Exercises shown before "All of them". */
	const FIRST = 5;
	const isTarget = (id: string) => progress.targets.some((target) => target.exerciseId === id);
	const others = $derived(progress.exercises.filter((one) => !isTarget(one.exerciseId)));
	const by = (day: string | null) => (day ? ` by ${monthDay(`${day}T12:00`)}` : '');
	const week = $derived(
		[
			`${progress.daysTrained}${progress.daysPlanned ? ` of ${progress.daysPlanned}` : ''} ${(progress.daysPlanned ?? progress.daysTrained) === 1 ? 'day' : 'days'} trained in the last 7`,
			progress.cardioMinutes ? `${progress.cardioMinutes} min of cardio` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);
</script>

{#snippet trend(one: TrainProgress['exercises'][number])}
	<li>
		<a class="pc-row" href="/train/exercises/{one.exerciseId}?from=fitness">
			<span class="pc-row__body">
				<span class="pc-row__title">{one.name}</span>
				<span class="pc-row__sub">{directionText(one, progress)}</span>
			</span>
			<span class="pc-row__trail pc-num trend">{one.direction === 'tooEarly' ? bestText(one.now, one.hold, unit) : fromTo(one, unit)}</span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
	</li>
{/snippet}

<section aria-labelledby="progress-h">
	<div class="pc-sh">
		<h2 class="pc-sh__title" id="progress-h">Getting closer?</h2>
		<span class="pc-sh__meta">{week}</span>
	</div>
	{#if progress.targets.length || progress.weight}
		<ul class="pc-card is-flush pc-list targets">
			{#each progress.targets as target (target.exerciseId)}
				<li>
					<a class="pc-row" href="/train/exercises/{target.exerciseId}?from=fitness">
						<span class="pc-row__body">
							<span class="pc-row__title">{target.name}{target.goal ? `: ${target.goal}${by(target.by)}` : ''}</span>
							<span class="pc-row__sub">{target.text}</span>
							{#if target.share !== null}<span class="pc-bar" aria-hidden="true"><i class="is-good" style:width="{target.share * 100}%"></i></span>{/if}
						</span>
						{#if target.now}<span class="pc-row__trail pc-num"><span class="pc-sr">Best so far: </span>{target.now}</span>{/if}
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			{/each}
			{#if progress.weight}
				{@const weight = progress.weight}
				<li>
					<a class="pc-row" href="/train/body">
						<span class="pc-row__body">
							<span class="pc-row__title">Weight: {fromLb(weight.goalLb, unit)} {unit}{by(weight.by)}</span>
							<span class="pc-row__sub">{weight.text}</span>
						</span>
						{#if weight.nowLb !== null}<span class="pc-row__trail pc-num"><span class="pc-sr">Now: </span>{fromLb(weight.nowLb, unit)}</span>{/if}
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			{/if}
		</ul>
	{/if}
	{#if others.length}
		<ul class="pc-card is-flush pc-list" class:below={progress.targets.length || progress.weight}>
			{#each others.slice(0, FIRST) as one (one.exerciseId)}{@render trend(one)}{/each}
		</ul>
		{#if others.length > FIRST}
			<details>
				<summary>{others.length - FIRST} more</summary>
				<ul class="pc-card is-flush pc-list">
					{#each others.slice(FIRST) as one (one.exerciseId)}{@render trend(one)}{/each}
				</ul>
			</details>
		{/if}
	{:else if !progress.exercises.length}
		<p class="pc-section-note">Nothing logged in the last 4 weeks. After {progress.sessionsToTell} sessions of an exercise, you see here whether it goes up.</p>
	{/if}
</section>

<style>
	.pc-bar {
		margin-top: var(--space-2);
	}
	/* Two lines on a phone, so the name keeps its room. */
	.trend {
		max-width: 35%;
		text-align: end;
		text-wrap: balance;
	}
	.below {
		margin-top: var(--space-3);
	}
	.pc-sh__meta {
		text-align: end;
	}
	summary {
		display: inline-flex;
		align-items: center;
		min-height: var(--tap);
		padding-inline: var(--space-1);
		color: var(--done);
		font-size: 14px;
		font-weight: 600;
		cursor: pointer;
	}
</style>
