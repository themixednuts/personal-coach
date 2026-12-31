<script lang="ts">
	/** What the owner is about to see in iOS, as a sketch. The words beside it say the same. */
	let { of }: { of: 'share' | 'sizes' | 'choose' | 'lock' } = $props();
</script>

<svg viewBox="0 0 280 104" aria-hidden="true">
	{#if of === 'share'}
		<rect class="sheet" x="1" y="1" width="278" height="130" rx="18" />
		<rect class="soft" x="16" y="14" width="26" height="26" rx="6" />
		<rect class="soft" x="52" y="18" width="70" height="7" rx="3.5" />
		<rect class="soft" x="52" y="31" width="44" height="6" rx="3" />
		{#each [16, 146, 211] as x (x)}
			<rect class="soft" {x} y="54" width="38" height="38" rx="9" />
		{/each}
		<rect class="here" x="81" y="54" width="38" height="38" rx="9" />
		<rect class="ring" x="76" y="49" width="48" height="48" rx="13" />
		<path class="mark" d="M93 67l-6 6 6 6M107 67l6 6-6 6" />
	{:else if of === 'sizes'}
		<rect class="here" x="24" y="33" width="38" height="38" rx="9" />
		<path class="mark" d="M36 46l-6 6 6 6M50 46l6 6-6 6" />
		<rect class="sheet" x="82" y="-20" width="180" height="116" rx="14" />
		<rect class="soft" x="98" y="10" width="84" height="7" rx="3.5" />
		<rect class="soft" x="98" y="30" width="60" height="7" rx="3.5" />
		<path class="rule" d="M82 48h180" />
		<rect class="ring" x="92" y="54" width="160" height="36" rx="10" />
		<rect class="line" x="106" y="63" width="18" height="18" rx="4" />
		<rect class="line" x="144" y="63" width="36" height="18" rx="4" />
		<rect class="line" x="200" y="59" width="26" height="26" rx="4" />
	{:else if of === 'choose'}
		<rect class="sheet" x="1" y="1" width="278" height="130" rx="18" />
		<rect class="soft" x="16" y="14" width="26" height="26" rx="6" />
		<text class="strong" x="52" y="32">Scriptable</text>
		<rect class="row" x="12" y="52" width="256" height="38" rx="10" />
		<text x="26" y="76">Script</text>
		<text class="pick" x="254" y="76" text-anchor="end">Coach</text>
	{:else}
		<rect class="sheet" x="70" y="1" width="140" height="150" rx="22" />
		<rect class="line" x="112" y="16" width="56" height="6" rx="3" />
		<rect class="soft" x="92" y="28" width="96" height="26" rx="8" />
		<rect class="ring" x="86" y="62" width="108" height="34" rx="10" />
		<rect class="here" x="92" y="68" width="22" height="22" rx="11" />
		<rect class="soft" x="122" y="70" width="60" height="6" rx="3" />
		<rect class="soft" x="122" y="82" width="42" height="6" rx="3" />
	{/if}
</svg>

<style>
	svg {
		display: block;
		width: 100%;
		max-width: 280px;
		aspect-ratio: 280 / 104;
		border-radius: var(--radius-md);
		background: var(--surface-2);
	}
	.sheet {
		fill: var(--surface);
		stroke: var(--hairline);
	}
	.soft {
		fill: var(--surface-3);
	}
	.row {
		fill: var(--surface-2);
	}
	.line {
		fill: var(--ink-3);
	}
	.here {
		fill: var(--accent);
	}
	.ring {
		fill: none;
		stroke: var(--accent);
		stroke-width: 2;
	}
	.rule {
		stroke: var(--hairline);
	}
	.mark {
		fill: none;
		stroke: var(--on-accent);
		stroke-width: 2.5;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	text {
		fill: var(--ink);
		font: 500 13px var(--font-sans);
	}
	.strong {
		font-weight: 700;
	}
	.pick {
		fill: var(--accent);
		font-weight: 700;
	}
</style>
