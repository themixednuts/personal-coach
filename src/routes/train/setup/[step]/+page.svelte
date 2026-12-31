<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronRight } from '@lucide/svelte';
	import GearCorrection from '#lib/fitness/GearCorrection.svelte';
	import GearPicker from '#lib/fitness/GearPicker.svelte';
	import LimitPicker from '#lib/fitness/LimitPicker.svelte';
	import { dayName, experienceLabel, goalLabel, weekDays } from '#lib/fitness/labels.js';
	import { minuteChoices } from '#lib/fitness/overrides.js';
	import { paceSource, weightPace, withFatLoss } from '#lib/fitness/pace.js';
	import { stepTitle, type Step } from '#lib/fitness/setup.js';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Stepper from '#lib/ui/Stepper.svelte';
	import type { PageProps } from './$types.js';

	/** One setup question. The answer is saved, then the next open one comes. */
	let { data, form }: PageProps = $props();
	const step = $derived(data.step);
	const plan = $derived(data.plan);

	const questions: Record<Step, string> = {
		place: 'Where do you train?',
		gear: "What's there?",
		goal: 'What do you want most?',
		days: 'Which days do you train?',
		length: 'How long is a session?',
		experience: 'How long have you trained?',
		ability: 'How many in a row?',
		limits: 'Anything to go easy on?'
	};
	const why: Record<Step, string> = {
		place: 'Your plan only uses what is there.',
		gear: 'Tap what you have, then what it weighs.',
		goal: 'Sets your reps, sets and rest.',
		days: 'Workouts show up on these days in Today and Week, and share out your sets.',
		length: 'Decides how many exercises fit.',
		experience: 'Decides how hard the exercises are, and how many sets.',
		ability: 'Picks the version and reps you start with. What you log counts more later.',
		limits: 'Your plan leaves these out or keeps them light.'
	};
	const places = [
		{ id: 'homeGym', title: 'Home', sub: 'With your own gear' },
		{ id: 'commercialGym', title: 'Gym', sub: 'Racks, machines and cables' },
		{ id: 'bodyweight', title: 'Anywhere', sub: 'No gear' }
	];
	const goals = [
		['strength', 'Heavier, fewer reps, longer rest'],
		['muscleGrowth', 'Medium reps, more sets'],
		['general', 'A bit of everything'],
		['endurance', 'Lighter, more reps, short rest']
	] as const;
	const levels = [
		['beginner', 'New, or under 6 months'],
		['intermediate', '6 months to 2 years'],
		['advanced', 'Over 2 years']
	] as const;

	const query = $derived(
		`${data.place ? `&place=${encodeURIComponent(data.place.id)}` : ''}${data.origin ? `&from=${data.origin.from}` : ''}`
	);
	const go = $derived(data.origin ? 'Save' : 'Continue');

	// Losing fat: what the date asks for, while it is typed.
	let picked = $state<string | null>(null);
	const together = $derived(withFatLoss(picked ?? (data.origin ? plan.goal : null)));
	let target = $state<string | null>(null);
	let by = $state<string | null>(null);
	const pace = $derived(
		weightPace({
			now: data.weightNow,
			target: Number(target ?? data.goal?.weightLb ?? 0) || null,
			by: (by ?? data.goal?.weightBy) || null,
			today: data.today
		})
	);
</script>

<svelte:head><title>{stepTitle[step]} · Set up Train</title></svelte:head>

<div class="page narrow" class:wide={step === 'gear'}>
	<PageHeader title={questions[step]} subtitle={data.place && step === 'gear' ? data.place.name : undefined} back={data.back} />

	{#if !data.origin}
		<div class="progress">
			<span class="bar" aria-hidden="true">
				{#each data.progress.asked as done, i (i)}<span class:done={done && i !== data.progress.index} class:now={i === data.progress.index}></span>{/each}
			</span>
			<span class="left pc-num">{data.progress.left === 1 ? 'Last one' : `${data.progress.left} left`}</span>
		</div>
	{/if}

	<div class="correction">
		<GearCorrection offer={data.offer} leave={{ href: data.leave, label: 'Leave them' }} answer={form} />
	</div>

	{#key `${step}${data.place?.id ?? ''}`}
		<form class="question" method="POST" action="?/save{query}" use:enhance={once()}>
			<p class="why">{why[step]}</p>

			{#if step === 'place'}
				<ul class="pc-card is-flush pc-list">
					{#each places as place (place.id)}
						<li>{@render option('preset', place.id, place.title, place.sub, false)}</li>
					{/each}
				</ul>
				<p class="pc-section-note">{plan.locations.length ? 'You can add more places later.' : 'Skip it and your plan uses no gear. You can add places later.'}</p>
			{:else if step === 'gear' && data.place}
				<GearPicker place={data.place} unit={plan.units} />
			{:else if step === 'goal'}
				<div class="pc-card is-flush pc-list" role="radiogroup" aria-label="Goal" onchange={(event) => (picked = (event.target as HTMLInputElement).value)}>
					{#each goals as [id, sub] (id)}
						<label class="pc-row pick">
							<input type="radio" name="goal" value={id} required defaultChecked={plan.goal === id && (id !== 'general' || !!data.origin)} />
							<span class="pc-row__body"><span class="pc-row__title">{goalLabel[id]}</span><span class="pc-row__sub">{sub}</span></span>
						</label>
					{/each}
				</div>
				<div class="pc-card is-flush fat">
					<label class="switch">
						<span class="pc-row__body"><span class="pc-row__title">Lose fat too</span><span class="pc-row__sub">Alongside your training goal</span></span>
						<input class="pc-switch" type="checkbox" role="switch" name="loseFat" defaultChecked={data.goal?.loseFat ?? false} />
					</label>
					<div class="aim">
						<p class="pace" aria-live="polite">{together}</p>
						<label
							><span>Target weight, lb</span><input
								class="pc-num"
								name="weightLb"
								inputmode="decimal"
								autocomplete="off"
								placeholder="Optional"
								defaultValue={data.goal?.weightLb ?? ''}
								oninput={(event) => (target = event.currentTarget.value)}
							/></label
						>
						<label
							><span>By</span><input
								class="pc-num"
								type="date"
								name="weightBy"
								min={data.today}
								defaultValue={data.goal?.weightBy ?? ''}
								oninput={(event) => (by = event.currentTarget.value)}
							/></label
						>
						<p class="pace" aria-live="polite">
							{#if pace}{pace.text}{#if pace.fast}&nbsp;<a href={paceSource} rel="noreferrer">CDC</a>{/if}{/if}
						</p>
					</div>
				</div>
			{:else if step === 'days'}
				<div class="week" role="group" aria-label="Days">
					{#each weekDays as day (day)}
						<label class="day"><input type="checkbox" name="day" value={day} defaultChecked={plan.preferredDays.includes(day)} />{dayName[day]}</label>
					{/each}
				</div>
				<div class="vary">
					<span id="vary">Or it varies, this many a week</span>
					<div class="pc-chips" role="radiogroup" aria-labelledby="vary">
						{#each [1, 2, 3, 4, 5, 6] as n (n)}
							<label class="pc-chip"
								><input type="radio" name="days" value={n} defaultChecked={!plan.preferredDays.length && plan.daysPerWeek === n} />{n}</label
							>
						{/each}
					</div>
				</div>
			{:else if step === 'length'}
				<div class="lengths">
					{#each minuteChoices as minutes (minutes)}
						<button class="big" name="minutes" value={minutes} aria-pressed={plan.sessionMinutes === minutes}><span class="pc-num">{minutes}</span> min</button>
					{/each}
				</div>
			{:else if step === 'experience'}
				<ul class="pc-card is-flush pc-list">
					{#each levels as [id, sub] (id)}
						<li>{@render option('experience', id, experienceLabel[id], sub, plan.experience === id)}</li>
					{/each}
				</ul>
			{:else if step === 'ability'}
				<div class="pc-card is-flush pc-list">
					{#if data.hasBar}
						<div class="count"><span class="pc-row__title">Pull-ups</span><Stepper name="pullUps" label="Pull-ups in a row" max={500} start={5} placeholder="Not sure" value={plan.ability.pullUps?.reps ?? null} /></div>
					{/if}
					<div class="count"><span class="pc-row__title">Push-ups</span><Stepper name="pushUps" label="Push-ups in a row" max={500} start={10} placeholder="Not sure" value={plan.ability.pushUps?.reps ?? null} /></div>
				</div>
				<p class="pc-section-note">Not sure? Leave it, and a workout finds out. 0 is fine too.</p>
			{:else if step === 'limits'}
				<LimitPicker limitations={plan.limitations} />
			{/if}

			{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
			{#if !['place', 'length', 'experience'].includes(step)}
				<button class="pc-btn pc-btn--lg pc-btn--primary">
					{#if step === 'limits'}<span class="none">No limits</span><span class="some">{go}</span>{:else}{go}{/if}
				</button>
			{/if}
		</form>
	{/key}

	{#if !data.origin}
		<div class="leave">
			<form method="POST" action="?/skip{query}" use:enhance={once()}><button class="pc-btn pc-btn--plain">Skip</button></form>
			{#if plan.locations.length}<a class="pc-btn pc-btn--plain" href="/train">Finish later</a>{/if}
		</div>
	{/if}
</div>

{#snippet option(name: string, value: string, title: string, sub: string, current: boolean)}
	<button class="pc-row" {name} {value} aria-pressed={current}>
		<span class="pc-row__body"><span class="pc-row__title">{title}</span><span class="pc-row__sub">{sub}</span></span>
		<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
	</button>
{/snippet}

<style>
	.narrow {
		max-width: 42rem;
	}
	/* Gear and what it weighs, side by side. The rest keeps to the first column. */
	@media (min-width: 80rem) {
		.wide {
			max-width: 66rem;
		}
		.wide :is(.progress, .leave, .question > button) {
			max-width: calc(50% - var(--space-5) / 2);
		}
		.wide .question > button {
			width: 100%;
		}
	}
	.progress {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	.bar {
		display: flex;
		gap: 4px;
		flex: 1;
	}
	.bar span {
		flex: 1;
		height: 4px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	.bar span.done {
		background: var(--done);
	}
	.bar span.now {
		background: var(--ink);
	}
	.left {
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 600;
	}
	.correction:has(:global(section)) {
		margin-bottom: var(--space-4);
	}
	.question {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	.why {
		margin: 0;
		color: var(--ink-2);
	}
	.pc-row {
		min-height: 3.75rem;
	}
	.pc-row[aria-pressed='true'],
	.pick:has(input:checked) {
		box-shadow: inset 3px 0 0 var(--ink);
	}
	.pick {
		cursor: pointer;
	}
	.pick input {
		flex: none;
		width: 20px;
		height: 20px;
		margin: 0;
		accent-color: var(--ink);
	}
	.switch {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 3.75rem;
		padding: var(--space-2) var(--space-4);
		cursor: pointer;
	}
	.aim {
		display: none;
		grid-template-columns: repeat(auto-fit, minmax(8.5rem, 1fr));
		gap: var(--space-3);
		padding: 0 var(--space-4) var(--space-4);
	}
	.fat:has(input[name='loseFat']:checked) .aim {
		display: grid;
	}
	.aim label {
		display: grid;
		gap: var(--space-1);
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 500;
	}
	.aim input {
		width: 100%;
		min-width: 0;
		min-height: var(--tap);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-size: 16px;
		font-weight: 600;
	}
	.pace {
		grid-column: 1 / -1;
		margin: 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.pace:empty {
		display: none;
	}
	.pace a {
		color: var(--done);
	}
	.week {
		display: grid;
		grid-template-columns: repeat(7, minmax(0, 1fr));
		gap: 6px;
	}
	.day {
		position: relative;
		display: grid;
		place-items: center;
		min-height: 3.5rem;
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		font-size: 14px;
		font-weight: 700;
		cursor: pointer;
	}
	.day input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.day:has(input:checked) {
		background: var(--ink);
		color: var(--surface);
	}
	.day:has(input:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: 2px;
	}
	.vary {
		display: grid;
		gap: var(--space-2);
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 500;
	}
	.question:has(.day input:checked) .vary {
		display: none;
	}
	.lengths {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(6.5rem, 1fr));
		gap: var(--space-2);
	}
	.big {
		min-height: 3.5rem;
		border: 0;
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		color: var(--ink);
		font: inherit;
		font-weight: 700;
		text-align: center;
		cursor: pointer;
	}
	.big[aria-pressed='true'] {
		background: var(--ink);
		color: var(--surface);
	}
	.count {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: 4rem;
		padding: 0 var(--space-3) 0 var(--space-4);
	}
	.question:has(:global(input[name='region']:checked)) .none,
	.question:not(:has(:global(input[name='region']:checked))) .some {
		display: none;
	}
	.leave {
		display: flex;
		justify-content: center;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
</style>
