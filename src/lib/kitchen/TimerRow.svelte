<script lang="ts">
	/** The running timers, side by side: in cook mode's bar, and in a lesson's while one is open. */
	import { X } from '@lucide/svelte';
	import { clock, type CookTimers } from './timers.svelte.js';

	let { timers, onstop }: { timers: CookTimers; onstop?: () => void } = $props();
</script>

{#if timers.all.length}
	<ul class="timers" aria-label="Timers">
		{#each timers.all as t (t.id)}
			<li class:done={!t.left}>
				<span class="name">{t.name}</span>
				<span class="pc-num" role="timer" aria-label={t.name}>{t.left ? clock(t.left) : 'Time’s up'}</span>
				<button
					type="button"
					class="pc-iconbtn"
					aria-label="Stop {t.name} timer"
					onclick={() => {
						timers.stop(t.id);
						onstop?.();
					}}><X size={18} aria-hidden="true" /></button
				>
			</li>
		{/each}
	</ul>
{/if}
<p class="pc-sr" role="status">{timers.all.filter((t) => !t.left).map((t) => `${t.name}: time’s up.`).join(' ')}</p>

<style>
	.timers {
		display: flex;
		gap: var(--space-2);
		overflow-x: auto;
		scrollbar-width: none;
	}
	li {
		flex: none;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding-left: var(--space-4);
		border-radius: var(--radius-full);
		background: var(--ink);
		color: var(--surface);
		font-size: 14px;
		font-weight: 600;
		white-space: nowrap;
	}
	li.done {
		background: var(--accent);
		color: var(--on-accent);
	}
	.pc-num {
		font-size: 18px;
		font-weight: 700;
	}
	.pc-iconbtn {
		color: inherit;
	}
</style>
