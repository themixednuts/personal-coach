<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { cuisines } from '#lib/cuisines.js';
	import { fullDate } from '#lib/dates.js';
	import { goalLabel } from '#lib/fitness/labels.js';
	import { paceSource, weightPace, withFatLoss } from '#lib/fitness/pace.js';
	import { targetText } from '#lib/fitness/targets.js';
	import { foodName } from '#lib/foods-avoided.js';
	import { rangeText } from '#lib/intake.js';
	import { waterText } from '#lib/supplements/known.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/** Everything the owner is working toward, in one place: training, body and food. */
	let { data }: PageProps = $props();
	const goal = $derived(data.profile.goal);
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(n);
	const join = (parts: (string | null | false)[], fallback: string) => parts.filter(Boolean).join(' · ') || fallback;
	const some = (names: string[]) => (names.length > 3 ? `${names.slice(0, 3).join(', ')} +${names.length - 3}` : names.join(', '));

	// Each row says what is set now; tapping it opens one focused screen.
	const rows = $derived([
		{
			href: '/train/setup/goal?from=goals',
			title: 'Main goal',
			detail: join(
				[
					data.trainingGoal ? goalLabel[data.trainingGoal] : 'Unknown',
					goal.loseFat && 'Lose fat',
					goal.weightLb !== null && `${fmt(goal.weightLb)} lb${goal.weightBy ? ` by ${fullDate(`${goal.weightBy}T12:00`)}` : ''}`
				],
				'Not set'
			)
		},
		{
			href: '/goals/exercises',
			title: 'Exercise targets',
			detail: data.targets.length ? data.targets.map((t) => `${t.name}: ${targetText(t)}`).join(' · ') : 'None'
		},
		{
			href: '/goals/targets',
			title: 'Daily food targets',
			detail: goal.foodNumbersOff
				? 'Off'
				: join(
						[
							data.eating?.kcal ? rangeText(data.eating.kcal, 'kcal') : null,
							data.eating?.proteinG != null && `${fmt(data.eating.proteinG)} g protein`,
							goal.fatG !== null && `${fmt(goal.fatG)} g fat`,
							data.profile.carbsG !== null && `${fmt(data.profile.carbsG)} g carbs`
						],
						'Not known yet'
					)
		},
		{
			href: '/goals/foods',
			title: 'Foods',
			detail: join(
				[
					goal.avoidFoods.length > 0 && `No ${some(goal.avoidFoods.map(foodName)).toLowerCase()}`,
					goal.cuisinePreferences.length > 0 &&
						some(cuisines.filter((c) => goal.cuisinePreferences.includes(c.id)).map((c) => c.label))
				],
				'Not set'
			)
		}
	]);

	const pace = $derived(
		goal.loseFat ? weightPace({ now: data.weightNow, target: goal.weightLb, by: goal.weightBy, today: data.today }) : null
	);
	const together = $derived(goal.loseFat ? withFatLoss(data.trainingGoal) : null);
</script>

<svelte:head><title>Goals · Personal Coach</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Goals" back={{ href: '/more', label: 'Settings' }} />

	<ul class="pc-card is-flush pc-list">
		{#each rows as row (row.href)}
			<li>
				<a class="pc-row" href={row.href}>
					<span class="pc-row__body">
						<span class="pc-row__title">{row.title}</span>
						<span class="pc-row__sub">{row.detail}</span>
					</span>
					<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
				</a>
			</li>
		{/each}
	</ul>
	{#if pace}<p class="pc-section-note">{pace.text}{#if pace.fast}&nbsp;<a href={paceSource} rel="noreferrer">CDC</a>{/if}</p>{/if}
	{#if pace && data.water}<p class="pc-section-note">{waterText(data.water)}</p>{/if}
	{#if together}<p class="pc-section-note">{together}</p>{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.pc-row {
		min-height: 3.75rem;
	}
	.pc-section-note a {
		color: var(--done);
	}
</style>
