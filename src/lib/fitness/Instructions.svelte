<script lang="ts">
	/** The library's own steps for an exercise, in view: they are the guide when there is no clip. */
	let { steps, id }: { steps: readonly string[]; id: string } = $props();
</script>

{#if steps.length}
	<section aria-labelledby="{id}-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="{id}-h">How to do it</h2></div>
		<ol class="pc-card is-flush pc-list">
			{#each steps as step, i (i)}
				<li class="pc-row"><span class="number pc-num" aria-hidden="true">{i + 1}</span><span class="pc-row__body">{step}</span></li>
			{/each}
		</ol>
	</section>
{/if}

<style>
	li {
		align-items: baseline;
		min-height: 0;
	}
	.number {
		flex: none;
		width: 1.25rem;
		color: var(--ink-3);
		font-weight: 600;
	}
	.pc-row__body {
		font-size: 15px;
		line-height: 22px;
	}
</style>
