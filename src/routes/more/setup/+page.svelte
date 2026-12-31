<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { cuisines } from '#lib/cuisines.js';
	import { fullDate } from '#lib/dates.js';
	import { sizesSummary } from '#lib/fitness/gear.js';
	import { dayName, experienceLabel, gearSummary, goalLabel, placeEquipmentLabel, regionLabel, severityLabel, weekDays } from '#lib/fitness/labels.js';
	import { isOpen, nextOpen, screens, stepHref } from '#lib/fitness/setup.js';
	import { foodName } from '#lib/foods-avoided.js';
	import { sleepText } from '#lib/sleep.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/** Everything the owner was asked, as answered, unknown or skipped. Each row opens its question. */
	let { data }: PageProps = $props();
	const plan = $derived(data.plan);
	const goal = $derived(data.goal);
	type Row = { title: string; href: string; value: string | null; state: 'answered' | 'open' | 'skipped' | 'dismissed' };

	const stateOf = (id: string) => data.questions.find((q) => q.id === id)?.state ?? 'open';
	const row = (id: string, title: string, href: string, value: string | null | false, none = 'None'): Row => {
		const state = stateOf(id);
		return { title, href, state, value: value || (state === 'answered' ? none : null) };
	};
	const missing = { answered: '', open: 'Not asked yet', skipped: 'Skipped', dismissed: "Won't ask" };

	const train = $derived.by(() => {
		const limits = plan.limitations.filter((l) => l.active);
		const edit = (step: Parameters<typeof stepHref>[0]['step']) => stepHref({ step }, 'setup');
		const reps = (move: 'pullUps' | 'pushUps') => {
			const known = plan.ability[move];
			return known && (known.reps === null ? 'Not sure, a workout finds out' : `${known.reps} in a row`);
		};
		return [
			row(
				'goal',
				'Main goal',
				edit('goal'),
				stateOf('goal') === 'answered' &&
					[goalLabel[plan.goal], goal.loseFat && 'Lose fat', goal.weightLb !== null && `${goal.weightLb} lb${goal.weightBy ? ` by ${fullDate(`${goal.weightBy}T12:00`)}` : ''}`]
						.filter(Boolean)
						.join(' · ')
			),
			row(
				'days',
				'Days',
				edit('days'),
				plan.preferredDays.length
					? weekDays.filter((d) => plan.preferredDays.includes(d)).map((d) => dayName[d]).join(', ')
					: plan.daysPerWeek !== null && `${plan.daysPerWeek} a week, days vary`
			),
			row('length', 'Session length', edit('length'), plan.sessionMinutes !== null && `${plan.sessionMinutes} min`),
			row('experience', 'Experience', edit('experience'), plan.experience && experienceLabel[plan.experience]),
			...(data.questions.some((q) => q.topic === 'pullUps') ? [row('pullUps', 'Pull-ups', edit('ability'), reps('pullUps') ?? null)] : []),
			row('pushUps', 'Push-ups', edit('ability'), reps('pushUps') ?? null),
			row(
				'limits',
				'Limits',
				edit('limits'),
				limits.map((l) => `${regionLabel[l.region]} (${severityLabel[l.severity].toLowerCase()})`).join(', ')
			)
		];
	});
	const places = $derived(
		plan.locations.map((place) => {
			const sized = data.questions.filter((q) => q.topic === 'sizes' && q.place === place.id);
			return {
				name: place.name,
				rows: [
					{ ...row(`gear@${place.id}`, 'Gear', stepHref({ step: 'gear', place: place.id }, 'setup'), place.equipment.length > 0 && gearSummary(place.equipment, 4), 'No gear') },
					...sized.map((q) =>
						row(q.id, `${placeEquipmentLabel[q.gear ?? ''] ?? q.gear}, weights`, stepHref({ step: 'gear', place: place.id }, 'setup'), sizesSummary(q.gear ?? '', place.sizes))
					)
				]
			};
		})
	);
	const food = $derived([
		row('avoidFoods', 'Leave out', '/goals/foods', goal.avoidFoods.map(foodName).join(', '), 'Nothing'),
		row('cuisines', 'Favorite cuisines', '/goals/foods', cuisines.filter((c) => goal.cuisinePreferences.includes(c.id)).map((c) => c.label).join(', ')),
		{
			title: 'Dinner is for',
			href: '/goals/foods',
			value: goal.eaters === null ? 'One, until you say' : goal.eaters === 1 ? 'Just you' : `${goal.eaters} people`,
			state: 'answered' as const
		},
		row('supplements', 'Shakes & supplements', '/food/supplements', data.supplements.join(', ')),
		// Without numbers for eating, there is nothing to ask about them.
		...(goal.foodNumbersOff
			? [{ title: 'Daily targets', href: '/goals/targets', value: 'Off', state: 'answered' as const }]
			: [
					row(
						'foodTargets',
						'Daily targets',
						'/goals/targets',
						[goal.calories !== null && `${goal.calories.toLocaleString('en-US')} kcal`, goal.proteinG !== null && `${goal.proteinG} g protein`].filter(Boolean).join(' · ')
					),
					row(
						'aboutYou',
						'Height, age and sex',
						'/goals/about',
						[
							goal.heightIn !== null && `${Math.floor(goal.heightIn / 12)} ft ${Math.round((goal.heightIn % 12) * 10) / 10} in`,
							goal.birthYear !== null && `born ${goal.birthYear}`,
							goal.sex
						]
							.filter(Boolean)
							.join(' · ')
					)
				])
	]);
	const sleep = $derived([
		{ ...row('sleep', 'Usual sleep', '/more/setup/sleep', data.sleep && sleepText(data.sleep)), ...(data.sleep ? {} : { value: "Didn't load" }) }
	]);
	const link = (on: boolean | null) => (on === null ? 'Unknown' : on ? 'Connected' : 'Not connected');

	const left = $derived(screens(data.questions));
	const next = $derived(nextOpen(left));
	const count = $derived(left.filter(isOpen).length);
</script>

<svelte:head><title>Your setup · Settings</title></svelte:head>

{#snippet list(rows: Row[])}
	<ul class="pc-card is-flush pc-list">
		{#each rows as { title, href, value, state } (title)}
			<li>
				<a class="pc-row" {href}>
					<span class="pc-row__body">
						<span class="pc-row__title">{title}</span>
						<span class="pc-row__sub" class:pc-unknown={!value}>{value ?? missing[state]}</span>
					</span>
					<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
				</a>
			</li>
		{/each}
	</ul>
{/snippet}

<div class="page narrow">
	<PageHeader title="Your setup" back={{ href: '/more', label: 'Settings' }} />

	{#if next}
		<a class="pc-btn pc-btn--lg pc-btn--primary" href={stepHref(next)}>{count === 1 ? 'Answer the last question' : `Answer ${count} questions`}</a>
	{/if}

	<section aria-labelledby="train-h">
		<h2 class="pc-sh" id="train-h">Training</h2>
		{@render list(train)}
	</section>
	{#each places as place (place.name)}
		<section aria-label={place.name}>
			<h2 class="pc-sh">{place.name}</h2>
			{@render list(place.rows)}
		</section>
	{/each}
	<a class="pc-btn add" href="/train/plan/places">{places.length ? 'Places' : 'Add a place'}</a>
	<section aria-labelledby="food-h">
		<h2 class="pc-sh" id="food-h">Food</h2>
		{@render list(food)}
	</section>
	<section aria-labelledby="sleep-h">
		<h2 class="pc-sh" id="sleep-h">Sleep</h2>
		{@render list(sleep)}
	</section>
	<section aria-labelledby="links-h">
		<h2 class="pc-sh" id="links-h">Connections</h2>
		<ul class="pc-card is-flush pc-list">
			{#each [['/more/budget', 'Budget', link(data.budget)], ['/more/health', 'Apple Health', link(data.health)]] as [href, title, value] (href)}
				<li>
					<a class="pc-row" {href}>
						<span class="pc-row__body"><span class="pc-row__title">{title}</span><span class="pc-row__sub">{value}</span></span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			{/each}
		</ul>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.pc-row {
		min-height: 3.75rem;
	}
	.add {
		margin-top: var(--space-3);
	}
</style>
