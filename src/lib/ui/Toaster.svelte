<script lang="ts">
	import { fly } from 'svelte/transition';
	import { prefersReducedMotion } from 'svelte/motion';
	import { dismissToast, toast } from './toast.svelte';
</script>

<div class="toaster" role="status" aria-live="polite" aria-atomic="true">
	{#if toast.current}
		{@const current = toast.current}
		{#key current.id}
			<div class="toast" transition:fly={{ y: prefersReducedMotion.current ? 0 : -16, duration: 200 }}>
				<span>{current.message}</span>
				{#if current.action}
					<button
						type="button"
						onclick={() => {
							const { action } = current;
							dismissToast();
							action?.run();
						}}>{current.action.label}</button
					>
				{/if}
			</div>
		{/key}
	{/if}
</div>

<style>
	.toaster {
		position: fixed;
		inset: calc(env(safe-area-inset-top, 0px) + var(--space-2)) 0 auto;
		z-index: 40;
		display: grid;
		justify-items: center;
		padding-inline: var(--gutter);
		pointer-events: none;
	}
	@media (min-width: 60rem) {
		.toaster {
			inset: var(--space-4) 0 auto;
			padding-inline-start: var(--side-w);
		}
	}
	.toast {
		display: flex;
		align-items: center;
		gap: var(--space-4);
		min-height: 3rem;
		max-width: 28rem;
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-6);
		border-radius: var(--radius-full);
		background: var(--ink);
		color: var(--surface);
		font-size: 14px;
		font-weight: 600;
		box-shadow: var(--shadow-float);
		pointer-events: auto;
	}
	/* Nothing to press: a tap goes through to the way back underneath. */
	.toast:not(:has(button)) {
		pointer-events: none;
		padding-inline-end: var(--space-6);
	}
	button {
		min-height: 2.25rem;
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-full);
		background: transparent;
		color: light-dark(#ff8a4c, #c2410c);
		font-weight: 700;
		cursor: pointer;
	}
</style>
