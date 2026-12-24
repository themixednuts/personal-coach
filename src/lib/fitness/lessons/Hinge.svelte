<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';
	import HingeFigure from './HingeFigure.svelte';
	import { lower, reachBack, readLower, readReach, type Flex, type Way } from './model.js';

	let { level }: { level: 2 | 3 } = $props();

	const wayName: Record<Way, string> = { hips: 'Hips back', knees: 'Knees forward' };
	let way = $state<Way>('hips');
	let back = $state(0);

	const flexName: Record<Flex, string> = { stiff: 'Stiff legs', loose: 'Flexible legs' };
	let flex = $state<Flex>('stiff');
	let low = $state(0);
	const lows = $derived(flex === 'stiff' ? [0, 0.25, 0.48, 1] : [0, 0.4, 0.78, 1]);

	const uses = [
		{ id: 'barbell-deadlift', name: 'Deadlift' },
		{ id: 'bent-over-barbell-row', name: 'Bent-over row' },
		{ id: 'one-arm-kettlebell-swings', name: 'Kettlebell swing' }
	];
</script>

<Scene
	title="Start with your hips"
	{level}
	tint="blue"
	now={{ way, t: back }}
	reading={readReach(way, back)}
	frames={[
		{ show: { way: 'hips' as Way, t: 0 }, reading: readReach('hips', 0) },
		{ show: { way: 'hips' as Way, t: 0.5 }, reading: readReach('hips', 0.5) },
		{ show: { way: 'hips' as Way, t: 1 }, reading: readReach('hips', 1) },
		{ show: { way: 'knees' as Way, t: 1 }, reading: readReach('knees', 1) }
	]}
>
	{#snippet picture(now, label)}<HingeFigure pose={reachBack(now.way, now.t)} wall {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="What moves first">
			{#each ['hips', 'knees'] as const as w (w)}<button type="button" aria-pressed={way === w} onclick={() => (way = w)}>{wayName[w]}</button>{/each}
		</div>
		<Scrub bind:value={back} label="Bend" from="Standing" to="Down" says={readReach(way, back).title} stops={[0, 0.5, 1]} seconds={2.5} />
	{/snippet}
</Scene>

<Scene
	title="Stop before your back rounds"
	{level}
	tint="blue"
	now={{ flex, t: low }}
	reading={readLower(flex, low)}
	frames={[
		{ show: { flex: 'stiff' as Flex, t: 0 }, reading: readLower('stiff', 0) },
		{ show: { flex: 'stiff' as Flex, t: 0.48 }, reading: { ...readLower('stiff', 0.48), word: 'Stiff legs' } },
		{ show: { flex: 'loose' as Flex, t: 0.78 }, reading: { ...readLower('loose', 0.78), word: 'Flexible legs' } },
		{ show: { flex: 'stiff' as Flex, t: 1 }, reading: readLower('stiff', 1) }
	]}
>
	{#snippet picture(now, label)}<HingeFigure pose={lower(now.flex, now.t)} withStick {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="The backs of your thighs">
			{#each ['stiff', 'loose'] as const as f (f)}<button type="button" aria-pressed={flex === f} onclick={() => (flex = f)}>{flexName[f]}</button>{/each}
		</div>
		<Scrub bind:value={low} label="Go lower" from="Standing" to="Lower" says={readLower(flex, low).title} stops={lows} seconds={4} />
	{/snippet}
</Scene>

<section>
	<div class="pc-sh"><svelte:element this={`h${level}`} class="pc-sh__title">Where you’ll use it</svelte:element></div>
	<ul class="pc-card is-flush pc-list">
		{#each uses as use (use.id)}
			<li><a class="pc-row" href="/train/exercises/{use.id}"><span class="pc-row__body"><span class="pc-row__title">{use.name}</span></span><ChevronRight class="pc-row__chev" size={18} aria-hidden="true" /></a></li>
		{/each}
	</ul>
</section>
