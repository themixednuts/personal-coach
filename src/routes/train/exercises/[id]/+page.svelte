<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { ChevronRight, Dumbbell } from '@lucide/svelte';
	import { dayLabel } from '#lib/dates.js';
	import { Clip } from '#lib/fitness/clip.svelte.js';
	import CueRail from '#lib/fitness/CueRail.svelte';
	import DemoClip from '#lib/fitness/DemoClip.svelte';
	import Instructions from '#lib/fitness/Instructions.svelte';
	import { moveLessons } from '#lib/fitness/lessons/index.js';
	import LessonThumb from '#lib/fitness/lessons/LessonThumb.svelte';
	import { setText } from '#lib/fitness/sets.js';
	import { areaLabel, equipmentLabel } from '#lib/fitness/labels.js';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import PhotoPair from '#lib/fitness/PhotoPair.svelte';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/** An exercise (StCues; StNoClip when there is no 3D clip): clip and cues, or two photos and the steps, then targets and last time. */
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

	const text = (set: (typeof data.history)[number]) => (set.kind === 'warmup' ? `Warm-up ${setText(set, data.units)}` : setText(set, data.units));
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

{#snippet targets()}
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
{/snippet}

<div class="page exercise">
	<PageHeader title={e.name} {back} />

	<div class="pc-cols">
		<div>
			{#if video?.kind === 'video3d'}
				<DemoClip {clip} name={e.name} poster={video.posterUrl} />
			{:else if photos.length}
				<PhotoPair {photos} name={e.name} />
			{:else}
				<div class="pc-empty">
					<span class="pc-empty__icon"><Dumbbell size={24} aria-hidden="true" /></span>
					<p class="pc-empty__title">No pictures of this move yet</p>
				</div>
			{/if}

			<div class="pc-tags tags">
				{#each gear.length ? gear : ['Bodyweight'] as g (g)}<span class="pc-pill">{g}</span>{/each}
			</div>

			{#if clip.cues.length}{@render targets()}{:else}<Instructions steps={e.instructions} id="how" />{/if}
		</div>

		<div>
			{#if clip.cues.length}<CueRail {clip} name={e.name} />{:else}{@render targets()}{/if}
			{#if e.lessons.length}
				<ul class="pc-card is-flush pc-list lessons" aria-label="Lessons for this move">
					{#each e.lessons as id (id)}
						<li>
							<a class="pc-row" href="/train/lessons/{id}?exercise={e.id}">
								<LessonThumb {id} />
								<span class="pc-row__body"><span class="pc-row__title">{moveLessons[id].title}</span><span class="pc-row__meta">{moveLessons[id].about}</span></span>
								<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
							</a>
						</li>
					{/each}
				</ul>
			{/if}

			<section aria-labelledby="progress-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="progress-h">Last time</h2>
					{#if sessions[0]}<span class="pc-sh__meta">{dayLabel(sessions[0].at)}</span>{/if}
				</div>
				{#if sessions.length}
					<div class="pc-card">
						<p class="pc-stat__label">Sets</p>
						<p class="pc-title pc-num">{sessions[0].sets.map(text).join(' · ')}</p>
						{#if sessions.length > 1}
							<dl class="before">
								{#each sessions.slice(1) as session (session.key)}
									<div>
										<dt class="pc-row__meta">{dayLabel(session.at)}</dt>
										<dd class="pc-num">{session.sets.map(text).join(' · ')}</dd>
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
					use:enhance={once(({ formData }) => {
						const choice = String(formData.get('pref')) as keyof typeof prefLabel;
						return async ({ result, update }) => {
							await update({ reset: false });
							showToast(result.type === 'success' ? prefLabel[choice] : "Couldn't save. Try again.");
						};
					})}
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
	.lessons {
		margin-top: var(--space-4);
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
