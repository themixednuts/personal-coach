<script lang="ts">
	import { Check, TriangleAlert } from '@lucide/svelte';
	import { cubicOut } from 'svelte/easing';
	import { prefersReducedMotion, Tween } from 'svelte/motion';
	import { readOil, readSear, sear, type SearHeat } from './model.js';
	import Pan from './Pan.svelte';
	import Scene from './Scene.svelte';
	import Scrub from './Scrub.svelte';

	let { level }: { level: 2 | 3 } = $props();

	let oil = $state(0.08);
	const oilStops = [0.08, 0.45, 0.7, 0.95];

	// ---- Which pan is ready ----
	const pans = [
		{ name: 'Pan 1', heat: 0.95, look: 'Gray wisps rise from the oil' },
		{ name: 'Pan 2', heat: 0.12, look: 'The oil sits in one thick blob' },
		{ name: 'Pan 3', heat: 0.7, look: 'Thin oil covers the pan, with fine bright ripples' }
	];
	let picked = $state<number | null>(null);
	const verdict = $derived(picked === null ? null : readOil(pans[picked].heat));

	// ---- The crust ----
	const heats: readonly { id: SearHeat; name: string; flame: number }[] = [
		{ id: 'low', name: 'Low', flame: 0.12 },
		{ id: 'medium', name: 'Medium-high', flame: 0.62 },
		{ id: 'high', name: 'Highest', flame: 1 }
	];
	let heat = $state<SearHeat>('medium');
	let time = $state(0.06);
	let lifted = $state(false);
	const timeStops = [0.06, 0.32, 0.62, 1];
	const look = $derived(sear(heat, time));
	const lift = Tween.of(() => (lifted ? (look.grips ? 0.42 : 1) : 0), { duration: 260, easing: cubicOut });
	const flame = (id: SearHeat) => heats.find((h) => h.id === id)?.flame ?? 0;
	const covered = $derived(
		heat === 'low'
			? { id: 'quiet', tone: 'early' as const, word: 'Too quiet', title: 'Hardly any sizzle', text: 'Food should sizzle as soon as it touches the pan. Lift an edge to see what low heat does.' }
			: { id: 'covered', tone: 'early' as const, word: 'Leave it', title: 'The crust forms where you can’t see it', text: 'Let it sizzle without moving it. Then lift an edge to check.' }
	);
	const peek = (id: SearHeat, at: number, up: number) => ({ show: { heat: flame(id), meat: { ...sear(id, at), lift: up } }, reading: readSear(id, at) });
</script>

<section class="pc-card">
	<svelte:element this={`h${level}`} class="pc-headline">Before you start</svelte:element>
	<ul class="pc-callout before">
	<li>Use a steel or cast-iron pan. Most nonstick pans aren’t made for this much heat.</li>
	<li>Pat the food dry. Water on the surface turns to steam and stops it browning.</li>
	<li>Leave about an inch between pieces. A crowded pan steams.</li>
	</ul>
</section>

<Scene
	title="Wait for the oil"
	{level}
	tint="warm"
	moving
	now={oil}
	reading={readOil(oil)}
	frames={oilStops.map((at) => ({ show: at, reading: readOil(at) }))}
>
	{#snippet picture(at, label, time)}<Pan heat={at} {time} {label} />{/snippet}
	{#snippet controls()}
		<Scrub bind:value={oil} label="Heat the pan" from="Cold" to="Too hot" says={readOil(oil).title} stops={oilStops} seconds={7} />
	{/snippet}
</Scene>

<section class="pc-card pick">
	<svelte:element this={`h${level}`} class="pc-headline">Which pan is ready for the food?</svelte:element>
	<div class="pans">
		{#each pans as pan, i (pan.name)}
			{@const r = readOil(pan.heat)}
			<button type="button" aria-pressed={picked === i} class:good={picked === i && r.tone === 'right'} onclick={() => (picked = i)}>
				<Pan heat={pan.heat} label={pan.look} />
				<span>{pan.name}</span>
			</button>
		{/each}
	</div>
	<div class="verdict" aria-live="polite">
		{#if verdict}
			<p>
				<span class="pc-pill" class:pc-pill--good={verdict.tone === 'right'} class:pc-pill--soon={verdict.tone === 'over'}
					>{#if verdict.tone === 'right'}<Check size={13} strokeWidth={3} aria-hidden="true" />{:else if verdict.tone === 'over'}<TriangleAlert size={13} aria-hidden="true" />{/if}{verdict.word}</span
				>
				<b>{verdict.title}.</b>
				{verdict.text}
			</p>
		{:else}
			<p class="hint">Look at how the oil sits in each one, then tap a pan.</p>
		{/if}
	</div>
	<noscript><p class="pc-callout">Pan 3. Its oil has spread thin and shimmers. Pan 1 is smoking, and pan 2 is still cold.</p></noscript>
</section>

<Scene
	title="Let the crust form"
	{level}
	tint="warm"
	moving
	now={{ heat: flame(heat), meat: { ...look, lift: prefersReducedMotion.current ? lift.target : lift.current } }}
	reading={lifted ? readSear(heat, time) : covered}
	frames={[peek('medium', 0.06, 0.42), peek('medium', 0.62, 1), peek('high', 0.8, 1), peek('low', 0.8, 0.42)]}
>
	{#snippet picture(now, label, time)}<Pan heat={now.heat} meat={now.meat} {time} {label} />{/snippet}
	{#snippet controls()}
		<button type="button" class="pc-btn pc-btn--lg lift" aria-pressed={lifted} onclick={() => (lifted = !lifted)}>{lifted ? 'Lay it back down' : 'Lift an edge'}</button>
		<Scrub bind:value={time} label="Time in the pan" from="Just in" to="Too long" says={(lifted ? readSear(heat, time) : covered).title} stops={timeStops} seconds={9} />
		<div>
			<p class="name" id="sear-heat">Burner</p>
			<div class="pc-seg" role="group" aria-labelledby="sear-heat">
				{#each heats as h (h.id)}<button type="button" aria-pressed={heat === h.id} onclick={() => (heat = h.id)}>{h.name}</button>{/each}
			</div>
		</div>
	{/snippet}
</Scene>

<section class="pc-card safe">
	<svelte:element this={`h${level}`} class="pc-headline">Brown outside doesn’t mean done inside</svelte:element>
	<p class="pc-callout">Color and texture can’t tell you it’s safe. Check the thickest part with a food thermometer. These are the FDA’s safe minimums:</p>
	<dl>
		<div><dt>Chicken and other poultry</dt><dd>165 °F</dd></div>
		<div><dt>Ground beef or pork</dt><dd>160 °F</dd></div>
		<div><dt>Steaks, chops and roasts</dt><dd>145 °F, then rest 3 min</dd></div>
		<div><dt>Fish</dt><dd>145 °F</dd></div>
	</dl>
</section>

<style>
	.before {
		display: grid;
		gap: 6px;
		margin-top: 6px;
		padding-left: var(--space-5);
		list-style: disc;
	}
	.before li::marker {
		color: var(--ink-3);
	}
	.pick {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.pans {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-2);
	}
	.pans button {
		display: grid;
		gap: 2px;
		padding: var(--space-2) 4px;
		border: 0;
		border-radius: var(--radius-md);
		background: var(--accent-tint);
		color: var(--ink);
		font-size: 13px;
		line-height: 18px;
		font-weight: 600;
		cursor: pointer;
	}
	.pans button[aria-pressed='true'] {
		box-shadow: 0 0 0 3px var(--ink);
	}
	.pans button.good {
		box-shadow: 0 0 0 3px var(--positive);
	}
	.verdict {
		min-height: 66px;
		font-size: 14px;
		line-height: 21px;
	}
	.verdict .pc-pill {
		margin-right: 4px;
		vertical-align: 1px;
	}
	.hint {
		color: var(--ink-2);
	}
	@media (scripting: none) {
		.verdict {
			display: none;
		}
	}
	.lift {
		background: var(--surface-2);
	}
	.name {
		margin-bottom: 6px;
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.safe p {
		margin-top: 4px;
	}
	dl {
		margin-top: var(--space-2);
	}
	dl div {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: 0 var(--space-3);
		padding: 8px 0;
		border-top: 1px solid var(--hairline);
		font-size: 14px;
		line-height: 20px;
	}
	dl div:last-child {
		padding-bottom: 0;
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
</style>
