<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { cuisines } from '#lib/cuisines.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const goal = $derived(data.profile.goal);
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(n);
	const join = (parts: (string | null | false)[], fallback: string) =>
		parts.filter(Boolean).join(' · ') || fallback;

	// Each row says what is set now; tapping it pushes one focused screen.
	const rows = $derived.by(() => {
		const chosen = cuisines.filter((c) => goal.cuisinePreferences.includes(c.id)).map((c) => c.label);
		return [
			{
				href: '/goals/body',
				title: 'Body',
				detail: join(
					[
						goal.weightLb !== null && `Target ${fmt(goal.weightLb)} lb`,
						goal.heightIn !== null && `${fmt(goal.heightIn)} in tall`,
						goal.exercise.trim() && goal.exercise.trim()
					],
					'Not set'
				)
			},
			{
				href: '/goals/targets',
				title: 'Targets',
				detail: join(
					[
						goal.calories !== null && `${fmt(goal.calories)} kcal`,
						goal.proteinG !== null && `${fmt(goal.proteinG)} g protein`,
						goal.fatG !== null && `${fmt(goal.fatG)} g fat`,
						data.profile.carbsG !== null && `${fmt(data.profile.carbsG)} g carbs`
					],
					'Not set'
				)
			},
			{
				href: '/goals/cuisines',
				title: 'Cuisines',
				detail: chosen.length
					? chosen.length > 3
						? `${chosen.slice(0, 3).join(', ')} +${chosen.length - 3}`
						: chosen.join(', ')
					: 'None'
			}
		];
	});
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
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.pc-row {
		min-height: 3.75rem;
	}
</style>
