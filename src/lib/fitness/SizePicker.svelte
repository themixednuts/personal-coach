<script lang="ts">
	import { Check, Plus } from '@lucide/svelte';
	import Stepper from '#lib/ui/Stepper.svelte';
	import {
		commonSizes,
		sizeKey,
		typedWeights,
		usualCount,
		type Piece,
		type SizedKind,
		type Unit
	} from './gear.js';

	/**
	 * The weights of one kind of gear: tap the common ones, type any other. Both units are always
	 * in the form, and the chosen one shows by CSS, so it works without JavaScript.
	 */
	let {
		kind,
		label,
		pieces,
		unit
	}: { kind: SizedKind; label: string; pieces: readonly Piece[]; unit: Unit } = $props();

	const first = $derived(pieces[0]?.unit ?? unit);
	const count = $derived(usualCount[kind]);
	let added = $state<string[]>([]);
	let own = $state<HTMLInputElement>();
	let wrong = $state(false);

	const sizes = $derived.by(() => {
		const all = new Map<string, { weight: number; unit: Unit; piece?: Piece; mine?: boolean }>();
		for (const each of ['lb', 'kg'] as const)
			for (const weight of commonSizes[kind][each]) all.set(sizeKey({ weight, unit: each }), { weight, unit: each });
		for (const key of added) {
			const [weight, each] = key.split(' ');
			all.set(key, { weight: Number(weight), unit: each as Unit, mine: true });
		}
		for (const piece of pieces) all.set(sizeKey(piece), { weight: piece.weight, unit: piece.unit, piece });
		const list = [...all.entries()].map(([key, size]) => ({ key, ...size }));
		return kind === 'barbell' ? list : list.sort((a, b) => a.weight - b.weight);
	});

	function add() {
		if (!own) return;
		const weights = typedWeights(own.value);
		wrong = !weights;
		if (!weights?.length) return;
		const chosen = own.form?.elements.namedItem(`unit:${kind}`);
		const now = chosen instanceof RadioNodeList && chosen.value === 'kg' ? 'kg' : 'lb';
		const keys = weights.map((weight) => sizeKey({ weight, unit: now }));
		added = [...new Set([...added, ...keys])];
		own.value = '';
		// After the new chips are there: a common one may only need its tick.
		requestAnimationFrame(() => {
			for (const key of keys) {
				const box = own?.form?.querySelector<HTMLInputElement>(`input[name="size:${kind}"][value="${key}"]`);
				if (box) box.checked = true;
			}
			own?.dispatchEvent(new Event('change', { bubbles: true }));
		});
	}
</script>

<fieldset class="sizes">
	<legend class="pc-sr">{label} weights</legend>
	<div class="head">
		<span class="title" aria-hidden="true">{label}</span>
		<div class="pc-seg units" role="radiogroup" aria-label="{label} unit">
			{#each ['lb', 'kg'] as each (each)}
				<label><input type="radio" name="unit:{kind}" value={each} defaultChecked={first === each} />{each}</label>
			{/each}
		</div>
	</div>
	<ul>
		{#each sizes as size (size.key)}
			<li class="size {size.unit}">
				<label>
					<input
						type="checkbox"
						name="size:{kind}"
						value={size.key}
						defaultChecked={!!size.piece || !!size.mine}
					/>
					<span class="tick"><Check size={14} strokeWidth={3} aria-hidden="true" /></span>
					<span class="pc-num">{size.weight} {size.unit}</span>
				</label>
				{#if count}
					<span class="count">
						<Stepper
							small
							name="count:{kind}:{size.key}"
							label="How many {size.key}"
							min={1}
							max={40}
							value={size.piece ? size.piece.count : count}
						/>
					</span>
				{/if}
			</li>
		{/each}
		<li class="own">
			<input
				bind:this={own}
				name="own:{kind}"
				inputmode="decimal"
				autocomplete="off"
				placeholder="Other"
				aria-label="Another {label.toLowerCase()} weight"
				aria-invalid={wrong || undefined}
				data-no-autosave
				onkeydown={(event) => {
					if (event.key !== 'Enter') return;
					event.preventDefault();
					add();
				}}
				onblur={add}
			/>
			<Plus size={16} aria-hidden="true" />
		</li>
	</ul>
	{#if wrong}<p class="pc-error" role="alert">Enter a weight as a number, like 28 or 22.5.</p>{/if}
</fieldset>

<style>
	.sizes {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.title {
		font-size: 16px;
		font-weight: 700;
	}
	.units > label {
		min-width: 3.25rem;
	}
	ul {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.size {
		display: inline-flex;
		align-items: center;
		border-radius: var(--radius-full);
		background: var(--surface-2);
	}
	/* Only the chosen unit's sizes, and any that are picked. */
	.sizes:has(input[value='lb']:checked) .size.kg:not(:has(input[type='checkbox']:checked)),
	.sizes:has(input[value='kg']:checked) .size.lb:not(:has(input[type='checkbox']:checked)) {
		display: none;
	}
	.size > label {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-height: var(--tap);
		padding: 0 var(--space-4);
		border-radius: var(--radius-full);
		font-weight: 600;
		cursor: pointer;
	}
	.size input[type='checkbox'] {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.size:has(input[type='checkbox']:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: 2px;
	}
	.tick,
	.count {
		display: none;
	}
	.size:has(input[type='checkbox']:checked) {
		background: var(--surface);
		box-shadow: inset 0 0 0 2px var(--ink);
	}
	.size:has(input[type='checkbox']:checked) .tick,
	.size:has(input[type='checkbox']:checked) .count {
		display: inline-flex;
	}
	.count :global(.stepper) {
		background: none;
	}
	.own {
		position: relative;
		display: inline-flex;
		align-items: center;
		color: var(--ink-3);
	}
	.own input {
		width: 6.5rem;
		min-height: var(--tap);
		padding: 0 var(--space-3) 0 2.25rem;
		border: 0;
		border-radius: var(--radius-full);
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--hairline);
		color: var(--ink);
		font-size: 16px;
		font-weight: 600;
	}
	.own input::placeholder {
		color: var(--ink-2);
	}
	.own input:focus-visible {
		outline: 2.5px solid var(--done);
	}
	.own > :global(svg) {
		position: absolute;
		left: var(--space-3);
		pointer-events: none;
	}
</style>
