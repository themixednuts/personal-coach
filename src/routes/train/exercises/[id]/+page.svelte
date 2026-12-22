<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { Dumbbell } from '@lucide/svelte';
	import { Clip } from '#lib/fitness/clip.svelte.js';
	import CueRail from '#lib/fitness/CueRail.svelte';
	import DemoClip from '#lib/fitness/DemoClip.svelte';
	import Instructions from '#lib/fitness/Instructions.svelte';
	import { fromLb } from '#lib/fitness/units.js';
	import { areaLabel, equipmentLabel } from '#lib/fitness/labels.js';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/** An exercise (StCues; StNoClip when there is no 3D clip): clip and cues, targets, last time. */
	let { data }: PageProps = $props();
	const e = $derived(data.exercise);
	const video = $derived(e.media.find((m) => m.kind === 'video3d'));
	const photos = $derived(e.media.filter((m) => m.kind === 'image'));
	const clip = new Clip(
		() => (video?.kind === 'video3d' ? video.url : ''),
		() => (video?.kind === 'video3d' ? video.cues : undefined)
	);
	const names = (list: readonly string[]) => list.map((a) => areaLabel[a] ?? a).join(', ');
	const gear = $derived(e.equipment.map((x) => equipmentLabel[x] ?? x));
	const back = $derived(
		page.url.searchParams.get('from') === 'fitness'
			? { href: '/train', label: 'Train' }
			: { href: '/train/exercises', label: 'Exercises' }
	);

	const day = new Intl.DateTimeFormat('en-US', { weekday: 'short', month: 'short', day: 'numeric' });
	/** "10", "18 s", "8 × 95 lb" or "18 s × 25 lb", loads in the plan's unit. */
	function setText(set: { reps: number | null; durationSec: number | null; loadLb: number | null }) {
		const amount = set.durationSec !== null ? `${set.durationSec} s` : `${set.reps ?? '–'}`;
		return set.loadLb === null ? amount : `${amount} × ${fromLb(set.loadLb, data.units)} ${data.units}`;
	}
	// Recent sets grouped by workout (or by day, for sets logged outside one), newest first.
	const sessions = $derived.by(() => {
		const groups: { key: string; at: string; sets: typeof data.history }[] = [];
		for (const set of data.history) {
			const key = set.workoutSessionId ?? set.performedAt.slice(0, 10);
			const group = groups.find((g) => g.key === key);
			if (group) group.sets.push(set);
			else groups.push({ key, at: set.performedAt, sets: [set] });
		}
		return groups.slice(0, 3).map((g) => ({ ...g, sets: g.sets.toReversed() }));
	});
	const prefLabel = { prefer: 'Preferred.', exclude: 'Excluded from plans.', none: 'Cleared.' } as const;
</script>

<svelte:head><title>{e.name} · Exercises</title></svelte:head>

<div class="page exercise">
	<PageHeader title={e.name} {back} />

	<div class="pc-cols">
		<div>
			{#if video?.kind === 'video3d'}
				<DemoClip {clip} name={e.name} poster={video.posterUrl} />
			{:else if photos.length}
				<div class="photos">
					{#each photos.slice(0, 2) as photo, i (photo.url)}
						<img src={photo.url} alt="{e.name}, position {i + 1}" loading={i ? 'lazy' : 'eager'} decoding="async" />
					{/each}
				</div>
				<p class="pc-section-note">Photos only: no clip, so no timestamps.</p>
			{:else}
				<div class="pc-empty">
					<span class="pc-empty__icon"><Dumbbell size={24} aria-hidden="true" /></span>
					<p class="pc-empty__title">No 3D clip for this move yet</p>
					<p class="pc-empty__body">The steps below come from the exercise catalog and have no timestamps.</p>
				</div>
			{/if}

			<div class="pc-tags tags">
				{#each gear.length ? gear : ['Bodyweight'] as g (g)}<span class="pc-pill">{g}</span>{/each}
			</div>

			<section aria-labelledby="targets-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="targets-h">Targets</h2></div>
				<div class="pc-card targets">
					<div class="map">
						<MuscleMap
							primary={e.primaryAreas}
							secondary={e.secondaryAreas}
							label="{e.name} muscle map"
							summary="Primary: {names(e.primaryAreas)}.{e.secondaryAreas.length ? ` Secondary: ${names(e.secondaryAreas)}.` : ''}"
						/>
					</div>
					<dl>
						<dt class="pc-stat__label">Primary</dt>
						<dd class="pc-headline">{names(e.primaryAreas) || '—'}</dd>
						{#if e.secondaryAreas.length}
							<dt class="pc-stat__label">Secondary</dt>
							<dd class="pc-body">{names(e.secondaryAreas)}</dd>
						{/if}
					</dl>
				</div>
			</section>
		</div>

		<div>
			{#if clip.cues.length}
				<CueRail {clip} name={e.name} />
			{:else}
				<Instructions steps={e.instructions} id="how" />
			{/if}

			<section aria-labelledby="progress-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="progress-h">Last time</h2>
					{#if sessions[0]}<span class="pc-sh__meta">{day.format(new Date(sessions[0].at))}</span>{/if}
				</div>
				{#if sessions.length}
					<div class="pc-card">
						<p class="pc-stat__label">Sets</p>
						<p class="pc-title pc-num">{sessions[0].sets.map(setText).join(' · ')}</p>
						{#if sessions.length > 1}
							<dl class="before">
								{#each sessions.slice(1) as session (session.key)}
									<div>
										<dt class="pc-row__meta">{day.format(new Date(session.at))}</dt>
										<dd class="pc-num">{session.sets.map(setText).join(' · ')}</dd>
									</div>
								{/each}
							</dl>
						{/if}
					</div>
				{:else}
					<div class="pc-card"><p class="pc-callout">No sets logged yet.</p></div>
				{/if}
			</section>

			<section aria-labelledby="plan-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="plan-h">In my plan</h2></div>
				<form
					method="POST"
					action="?/pref"
					class="pc-seg"
					aria-labelledby="plan-h"
					use:enhance={({ formData }) => {
						const choice = String(formData.get('pref')) as keyof typeof prefLabel;
						return async ({ result, update }) => {
							await update({ reset: false });
							showToast(result.type === 'success' ? prefLabel[choice] : "Couldn't save. Try again.");
						};
					}}
				>
					<button name="pref" value="none" aria-pressed={!data.pref}>Normal</button>
					<button name="pref" value="prefer" aria-pressed={data.pref === 'prefer'}>Prefer</button>
					<button name="pref" value="exclude" aria-pressed={data.pref === 'exclude'}>Exclude</button>
				</form>
			</section>

			<p class="pc-section-note credit">
				{#if video?.kind === 'video3d'}Clip: {video.credit}{video.credit.includes('(') ? '' : ` (${video.license})`} ·
				{/if}<a href={e.source.url} rel="noreferrer">{e.source.attribution || e.source.name}</a>
				(<a href={e.source.licenseUrl} rel="noreferrer">{e.source.license}</a>)
			</p>
		</div>
	</div>
</div>

<style>
	.photos {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2);
	}
	.photos img {
		width: 100%;
		aspect-ratio: 1;
		object-fit: cover;
		border-radius: var(--radius-lg);
		background: var(--surface-2);
	}
	.tags {
		margin-top: var(--space-3);
	}
	.targets {
		display: flex;
		align-items: center;
		gap: var(--space-4);
	}
	.map {
		flex: none;
		width: 7.5rem;
	}
	.targets dd {
		margin: 2px 0 var(--space-3);
	}
	.targets dd:last-child {
		margin-bottom: 0;
	}
	.pc-title {
		margin-top: 2px;
	}
	.before {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-3);
		padding-top: var(--space-3);
		box-shadow: inset 0 1px 0 var(--hairline);
	}
	.before dd {
		margin: 0;
		font-weight: 600;
	}
	.credit {
		margin-top: var(--space-4);
	}
	.credit a {
		color: inherit;
	}
</style>
