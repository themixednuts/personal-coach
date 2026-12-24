<script lang="ts">
	import { heats, jobs, onion, readJob, readOnion, type Heat, type Job } from './model.js';
	import Pot from './Pot.svelte';
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';
	import Vegetables from './Vegetables.svelte';

	let { level }: { level: 2 | 3 } = $props();

	const heatName: Record<Heat, string> = { low: 'Low', medium: 'Medium', high: 'High' };
	const flame: Record<Heat, number> = { low: 0.12, medium: 0.5, high: 1 };
	let heat = $state<Heat>('low');
	let time = $state(0);
	const times = [0, 0.4, 0.62, 1];
	const look = (h: Heat, t: number) => ({ show: { heat: h, ...onion(h, t) }, reading: { ...readOnion(h, t), id: `${h}-${readOnion(h, t).id}` } });
	const now = $derived(look(heat, time));

	const jobName: Record<Job, string> = { simmer: 'Simmer soup', saute: 'Sauté onions', stirFry: 'Stir-fry' };
	let job = $state<Job>('simmer');
	let burner = $state(0.95);
	const dials = [0.05, 0.28, 0.6, 0.95];
	/** After a few minutes at this setting. */
	const sauteed = (at: number) => ({ soft: 0.9 - 0.5 * Math.max(0, at - 0.7), brown: Math.max(0, at - 0.38) * (at > 0.78 ? 1.35 : 1.05) });
</script>

<Scene
	title="One onion, three heats"
	{level}
	tint="warm"
	moving
	now={now.show}
	reading={now.reading}
	frames={[look('low', 0), look('low', 1), look('medium', 0.55), look('medium', 1), look('high', 0.5), look('high', 1)].map((f) => ({ ...f, reading: { ...f.reading, word: `${heatName[f.show.heat]}: ${f.reading.word.toLowerCase()}` } }))}
>
	{#snippet picture(now, label, time)}<Vegetables heat={flame[now.heat]} soft={now.soft} brown={now.brown} {time} {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="Burner">
			{#each heats as h (h)}<button type="button" aria-pressed={heat === h} onclick={() => (heat = h)}>{heatName[h]}</button>{/each}
		</div>
		<Scrub bind:value={time} label="Cook the onion" from="Just in" to="Longer" says={now.reading.title} stops={times} seconds={8} />
	{/snippet}
</Scene>

<Scene
	title="Set the burner for the job"
	{level}
	tint="warm"
	moving
	now={{ job, burner }}
	reading={readJob(job, burner)}
	frames={jobs.map((j) => {
		const at = { simmer: 0.28, saute: 0.6, stirFry: 0.95 }[j];
		return { show: { job: j, burner: at }, reading: { ...readJob(j, at), word: `${jobName[j]}: ${readJob(j, at).word.toLowerCase()}` } };
	})}
>
	{#snippet picture(now, label, time)}
		{#if now.job === 'simmer'}<Pot burner={now.burner} heat={Math.min(1, now.burner * 1.55)} {time} {label} />
		{:else if now.job === 'saute'}<Vegetables heat={now.burner} {...sauteed(now.burner)} {time} {label} />
		{:else}<Vegetables kind="mix" heat={now.burner} brown={now.burner * 0.6} toss={now.burner >= 0.78 ? 1 : 0} {time} {label} />{/if}
	{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="What you’re cooking">
			{#each jobs as j (j)}<button type="button" aria-pressed={job === j} onclick={() => (job = j)}>{jobName[j]}</button>{/each}
		</div>
		<Scrub bind:value={burner} label="Burner" from="Low" to="High" says={readJob(job, burner).title} stops={dials} />
	{/snippet}
</Scene>

<section class="pc-card">
	<svelte:element this={`h${level}`} class="pc-headline">For deep brown onions, use two heats</svelte:element>
	<p class="pc-callout">Start on low with the lid on until they’re soft and see-through. Then take the lid off, turn it up to medium, and stir once the bottoms brown.</p>
</section>

<style>
	section p {
		margin-top: 4px;
	}
</style>
