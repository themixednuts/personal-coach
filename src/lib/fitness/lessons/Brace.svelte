<script lang="ts">
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';
	import HingeFigure from './HingeFigure.svelte';
	import { lift, readBelly, readBreath, type Belly, type Breath } from './model.js';
	import Trunk from './Trunk.svelte';

	let { level }: { level: 2 | 3 } = $props();

	const bellyName: Record<Belly, string> = { brace: 'Brace', suck: 'Suck it in' };
	let belly = $state<Belly>('brace');
	let tight = $state(0);

	const breathName: Record<Breath, string> = { breathe: 'Breathe', hold: 'Hold it' };
	let breath = $state<Breath>('breathe');
	let rep = $state(0);
</script>

<Scene
	title="Stiffen all the way round"
	{level}
	tint="blue"
	now={{ way: belly, t: tight }}
	reading={readBelly(belly, tight)}
	frames={[
		{ show: { way: 'brace' as Belly, t: 0 }, reading: readBelly('brace', 0) },
		{ show: { way: 'brace' as Belly, t: 0.55 }, reading: readBelly('brace', 0.55) },
		{ show: { way: 'brace' as Belly, t: 1 }, reading: readBelly('brace', 1) },
		{ show: { way: 'suck' as Belly, t: 1 }, reading: readBelly('suck', 1) }
	]}
>
	{#snippet picture(now, label)}<Trunk way={now.way} t={now.t} label="Your middle, seen from above. {label}" />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="What your stomach does">
			{#each ['brace', 'suck'] as const as w (w)}<button type="button" aria-pressed={belly === w} onclick={() => (belly = w)}>{bellyName[w]}</button>{/each}
		</div>
		<Scrub bind:value={tight} label="Tighten" from="Relaxed" to="Tight" says={readBelly(belly, tight).title} stops={[0, 0.55, 1]} seconds={2.5} />
	{/snippet}
</Scene>

<Scene
	title="Keep breathing"
	{level}
	tint="blue"
	now={{ way: breath, t: rep }}
	reading={readBreath(breath, rep)}
	frames={[
		{ show: { way: 'breathe' as Breath, t: 0.3 }, reading: readBreath('breathe', 0.3) },
		{ show: { way: 'breathe' as Breath, t: 0.72 }, reading: readBreath('breathe', 0.72) },
		{ show: { way: 'hold' as Breath, t: 0.7 }, reading: readBreath('hold', 0.7) }
	]}
>
	{#snippet picture(now, label)}<HingeFigure {...lift(now.way, now.t)} weight {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="Your breath">
			{#each ['breathe', 'hold'] as const as w (w)}<button type="button" aria-pressed={breath === w} onclick={() => (breath = w)}>{breathName[w]}</button>{/each}
		</div>
		<Scrub bind:value={rep} label="One lift" from="Lower" to="Lift" says={readBreath(breath, rep).title} stops={[0, 0.3, 0.72, 1]} seconds={5} />
	{/snippet}
</Scene>
