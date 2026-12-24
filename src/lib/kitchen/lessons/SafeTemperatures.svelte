<script lang="ts">
	/** How hot the inside has to get. The numbers come from the same place as the lesson's. */
	import { safe } from './model.js';

	const rows = [
		{ food: 'Chicken and other poultry', at: safe.poultry },
		{ food: 'Ground beef, pork or lamb', at: safe.ground },
		{ food: 'Steaks, chops and roasts', at: safe.whole, after: ', then rest 3 min' },
		{ food: 'Fish', at: { f: 145, c: 63 } }
	];
</script>

<dl>
	{#each rows as row (row.food)}
		<div><dt>{row.food}</dt><dd class="pc-num">{row.at.f} °F / {row.at.c} °C{row.after ?? ''}</dd></div>
	{/each}
</dl>

<style>
	dl {
		margin-top: var(--space-2);
	}
	div {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: 0 var(--space-3);
		padding: 8px 0;
		border-top: 1px solid var(--hairline);
		font-size: 14px;
		line-height: 20px;
	}
	div:last-child {
		padding-bottom: 0;
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
</style>
