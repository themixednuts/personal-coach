<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import {
		dayName,
		experienceLabel,
		goalLabel,
		regionLabel,
		restLabel,
		severityLabel,
		splitLabel,
		weekDays
	} from '#lib/fitness/labels.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const plan = $derived(data.plan);

	const join = (parts: (string | null | false)[], fallback: string) =>
		parts.filter(Boolean).join(' · ') || fallback;
	const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

	// Each row says what is set now; tapping it pushes one focused screen.
	const rows = $derived.by(() => {
		const prefs = Object.values(plan.exercisePrefs);
		const preferred = prefs.filter((p) => p === 'prefer').length;
		const excluded = prefs.filter((p) => p === 'exclude').length;
		const places = [...plan.locations].sort((a, b) => Number(b.isDefault) - Number(a.isDefault));
		const limits = plan.limitations.filter((l) => l.active);
		return [
			{ href: '/goals', title: 'Goals', detail: goalLabel[plan.goal] },
			{
				href: '/train/plan/goal',
				title: 'Experience & split',
				detail: join(
					[
						plan.experience && experienceLabel[plan.experience],
						`${splitLabel[plan.splitMode]} split`
					],
					'Not set'
				)
			},
			{
				href: '/train/plan/schedule',
				title: 'Schedule',
				detail: join(
					[
						plan.daysPerWeek !== null && count(plan.daysPerWeek, 'day a week', 'days a week'),
						plan.preferredDays.length > 0 &&
							weekDays
								.filter((d) => plan.preferredDays.includes(d))
								.map((d) => dayName[d])
								.join(', '),
						plan.sessionMinutes !== null && `${plan.sessionMinutes} min`
					],
					'Not set'
				)
			},
			{
				href: '/train/plan/places',
				title: 'Places & equipment',
				detail: places.length
					? places.map((l) => `${l.name} (${l.equipment.length})`).join(', ')
					: 'No places yet'
			},
			{
				href: '/train/plan/limits',
				title: 'Limitations',
				detail: limits.length
					? limits.map((l) => `${regionLabel[l.region]} (${severityLabel[l.severity].toLowerCase()})`).join(', ')
					: 'None'
			},
			{
				href: '/train/plan/exercises',
				title: 'Exercise preferences',
				detail: join(
					[
						preferred > 0 && `${preferred} preferred`,
						excluded > 0 && `${excluded} excluded`
					],
					'None'
				)
			},
			{
				href: '/train/plan/units',
				title: 'Units & rest',
				detail: join(
					[
						plan.units,
						plan.defaultRestSec ? `${restLabel(plan.defaultRestSec)} rest` : 'Rest by goal',
						plan.includeWarmup ? 'Warm-up on' : 'Warm-up off'
					],
					'Not set'
				)
			}
		];
	});
</script>

<svelte:head><title>My plan · Train</title></svelte:head>

<div class="page narrow">
	<PageHeader title="My plan" back={{ href: '/train', label: 'Train' }} />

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
