<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronRight } from '@lucide/svelte';
	import {
		equipmentGroups,
		experienceLabel,
		goalLabel,
		placeEquipmentLabel
	} from '#lib/fitness/labels.js';
	import Choices from '#lib/ui/Choices.svelte';
	import { minuteChoices } from '#lib/fitness/overrides.js';
	import {
		setupDays,
		setupExperience,
		setupGoals,
		setupHref,
		setupSteps,
		type SetupAnswers,
		type SetupStep
	} from '#lib/fitness/setup.js';

	/**
	 * First run: one question per card, one tap to answer. Goal and days travel in the URL
	 * (GET forms); the place step saves everything, then session length lands on today's workout.
	 */
	let {
		step,
		answers,
		presets,
		pickGear = false,
		message
	}: {
		step: SetupStep;
		answers: SetupAnswers;
		presets: { id: string; name: string | null; equipment: readonly string[] | null }[];
		/** Place step shows an empty gear checklist instead of the presets. */
		pickGear?: boolean;
		message?: string;
	} = $props();

	const index = $derived(setupSteps.indexOf(step));
	// Posts keep the step in the URL, so a refused save re-renders the same step with its message.
	const stepQuery = $derived(setupHref(step, answers).split('?')[1]);
	const questions: Record<SetupStep, string> = {
		goal: "What's your goal?",
		days: 'How often do you train?',
		place: 'Where do you train?',
		length: 'How long is a session?'
	};
	const fallbackName: Record<string, string> = {
		commercialGym: 'Gym',
		homeGym: 'Home gym',
		bodyweight: 'Anywhere'
	};

	function equipmentText(items: readonly string[] | null) {
		if (!items) return '';
		if (items.length === 0) return 'No equipment';
		if (items.length <= 4) return items.map((id) => placeEquipmentLabel[id] ?? id).join(', ');
		return `${items.length} pieces of equipment`;
	}
</script>

{#snippet carry(skip: (keyof SetupAnswers)[] = [])}
	{#if answers.goal && !skip.includes('goal')}<input type="hidden" name="goal" value={answers.goal} />{/if}
	{#if answers.experience && !skip.includes('experience')}<input type="hidden" name="experience" value={answers.experience} />{/if}
	{#if answers.days && !skip.includes('days')}<input type="hidden" name="days" value={answers.days} />{/if}
{/snippet}

<section class="first-run" aria-labelledby="setup-h">
	<div class="progress">
		<span class="bar" aria-hidden="true">
			{#each setupSteps as s, i (s)}<span class:done={i <= index}></span>{/each}
		</span>
		<span class="count pc-num">{index + 1} of {setupSteps.length}</span>
	</div>
	<h2 class="pc-title" id="setup-h">{step === 'place' && pickGear ? 'What gear is there?' : questions[step]}</h2>

	{#if step === 'goal'}
		<form method="GET" action="/train">
			<input type="hidden" name="setup" value="days" />
			{@render carry(['goal'])}
			<ul class="pc-card is-flush pc-list">
				{#each setupGoals as goal (goal)}
					<li>
						<button class="pc-row" name="goal" value={goal} aria-pressed={answers.goal === goal}>
							<span class="pc-row__body"><span class="pc-row__title">{goalLabel[goal]}</span></span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</button>
					</li>
				{/each}
			</ul>
		</form>
		<a class="skip" href={setupHref('days', { ...answers, goal: null })}>Skip</a>
	{:else if step === 'days'}
		<form method="GET" action="/train" class="days">
			<input type="hidden" name="setup" value="place" />
			{@render carry(['experience', 'days'])}
			<div class="group">
				<span class="label" id="experience-label">Experience</span>
				<div class="pc-seg wide" role="radiogroup" aria-labelledby="experience-label">
					{#each setupExperience as level (level)}
						<label>
							<input type="radio" name="experience" value={level} defaultChecked={answers.experience === level} />
							{experienceLabel[level]}
						</label>
					{/each}
				</div>
			</div>
			<div class="group">
				<span class="label" id="days-label">Days a week</span>
				<div class="big-choices" role="group" aria-labelledby="days-label">
					{#each setupDays as n (n)}
						<button class="big pc-num" name="days" value={n} aria-pressed={answers.days === n}>{n}</button>
					{/each}
				</div>
			</div>
			<button class="skip" name="days" value="">Skip</button>
		</form>
	{:else if step === 'place' && pickGear}
		<!-- Exactly what's there: nothing is pre-checked. -->
		<form method="POST" action="?/setupPlace&{stepQuery}&gear=1" use:enhance class="gear">
			{@render carry()}
			<input type="hidden" name="preset" value="custom" />
			<div class="pc-card is-flush gear-group">
				<label class="name-row">
					<span>Name</span>
					<input class="name" name="name" value="Home" maxlength="40" required autocomplete="off" />
				</label>
				{#each equipmentGroups as group (group.label)}
					<Choices name="equipment" label={group.label} options={group.items.map((id) => [id, placeEquipmentLabel[id]] as const)} current={[]} multiple />
				{/each}
			</div>
			<p class="pc-section-note">Nothing checked means bodyweight only.</p>
			<button class="pc-btn pc-btn--lg pc-btn--primary">Save place</button>
		</form>
		<a class="skip" href={setupHref('place', answers)}>Use a preset</a>
	{:else if step === 'place'}
		<form method="POST" action="?/setupPlace&{stepQuery}" use:enhance>
			{@render carry()}
			<ul class="pc-card is-flush pc-list">
				{#each presets as preset (preset.id)}
					<li>
						<button class="pc-row" name="preset" value={preset.id}>
							<span class="pc-row__body">
								<span class="pc-row__title">{preset.name ?? fallbackName[preset.id]}</span>
								{#if preset.equipment}<span class="pc-row__sub">{equipmentText(preset.equipment)}</span>{/if}
							</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</button>
					</li>
				{/each}
				<li>
					<a class="pc-row" href="{setupHref('place', answers)}&gear=1">
						<span class="pc-row__body">
							<span class="pc-row__title">Choose my own gear</span>
							<span class="pc-row__sub">Check what you have</span>
						</span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			</ul>
		</form>
		<p class="pc-section-note">Add more places later in My plan.</p>
	{:else}
		<form method="POST" action="?/setupLength" use:enhance>
			<div class="big-choices thirds" role="group" aria-labelledby="setup-h">
				{#each minuteChoices as minutes (minutes)}
					<button class="big wide-label" name="minutes" value={minutes}><span class="pc-num">{minutes}</span> min</button>
				{/each}
			</div>
		</form>
		<a class="skip" href="/train">Skip</a>
	{/if}

	{#if message}<p class="error" role="alert">{message}</p>{/if}
</section>

<style>
	.first-run {
		display: grid;
		gap: var(--space-4);
	}
	.progress {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.bar {
		display: grid;
		grid-template-columns: repeat(4, 1fr);
		gap: 4px;
		flex: 1;
	}
	.bar span {
		height: 4px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	.bar span.done {
		background: var(--done);
	}
	.count {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 600;
	}
	.pc-row {
		min-height: 3.5rem;
	}
	.pc-row[aria-pressed='true'] {
		box-shadow: inset 3px 0 0 var(--ink);
	}
	.pc-row[aria-pressed='true'] .pc-row__title {
		font-weight: 700;
	}
	.days {
		display: grid;
		gap: var(--space-6);
	}
	.group {
		display: grid;
		gap: var(--space-2);
	}
	.label {
		padding-inline: var(--space-1);
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 500;
	}
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
		min-width: 0;
		padding-inline: var(--space-2);
	}
	.big-choices {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		gap: var(--space-2);
	}
	.big-choices.thirds {
		grid-template-columns: repeat(3, minmax(0, 1fr));
	}
	.big {
		min-height: 3.5rem;
		border: 0;
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		color: var(--ink);
		font-size: 18px;
		font-weight: 700;
		text-align: center;
		cursor: pointer;
		transition: transform 120ms var(--ease);
	}
	.big:active {
		transform: scale(0.96);
	}
	.big[aria-pressed='true'] {
		background: var(--ink);
		color: var(--surface);
	}
	.big.wide-label {
		font-size: 16px;
	}
	.skip {
		justify-self: center;
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--tap);
		padding: 0 var(--space-3);
		border: 0;
		background: none;
		color: var(--done);
		font: inherit;
		font-weight: 600;
		text-decoration: none;
		cursor: pointer;
	}
	.gear {
		display: grid;
		gap: var(--space-3);
	}
	.gear-group {
		display: grid;
	}
	.gear-group > :global(*) {
		padding: var(--space-3) var(--space-4);
	}
	.gear-group > :global(* + *) {
		box-shadow: inset 0 1px 0 var(--hairline);
	}
	.gear-group :global(.choice-field) {
		display: grid;
		gap: var(--space-2);
	}
	.name-row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		font-weight: 600;
	}
	.name {
		flex: 1;
		min-width: 0;
		min-height: var(--tap);
		border: 0;
		background: transparent;
		color: var(--ink);
		font-size: 17px;
		text-align: end;
	}
	.name:focus-visible {
		outline: 2.5px solid var(--done);
		border-radius: 8px;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
	@media (prefers-reduced-motion: reduce) {
		.big {
			transition: none;
		}
	}
</style>
