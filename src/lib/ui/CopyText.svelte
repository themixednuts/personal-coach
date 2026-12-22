<script lang="ts">
	/**
	 * Text to paste somewhere else, with a Copy button once JavaScript runs. Without it, or when
	 * the browser won't copy, one tap or click selects all of it.
	 */
	import { Check, Copy } from '@lucide/svelte';

	/** `label` names what is copied. A `secret` is kept out of password managers' and translators' way. */
	let { label, text, secret = false }: { label: string; text: string; secret?: boolean } = $props();
	let ready = $state(false);
	let said = $state('');
	let box = $state<HTMLElement>();
	$effect(() => {
		ready = 'clipboard' in navigator;
	});

	async function copy() {
		try {
			await navigator.clipboard.writeText(text);
			said = 'Copied';
			setTimeout(() => (said = ''), 2500);
		} catch {
			if (box) getSelection()?.selectAllChildren(box);
			said = 'Selected: copy it now';
		}
	}
</script>

<span class="copy">
	<code bind:this={box} translate="no" data-1p-ignore={secret || undefined}>{text}</code>
	{#if ready}
		<button type="button" class="pc-btn pc-btn--sm" onclick={copy}>
			{#if said === 'Copied'}<Check size={14} aria-hidden="true" />{:else}<Copy size={14} aria-hidden="true" />{/if}
			Copy<span class="pc-sr"> {label}</span>
		</button>
	{/if}
	<span class="pc-sr" role="status">{said}</span>
</span>

<style>
	.copy {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2);
		border-radius: var(--radius-sm);
		background: var(--surface-2);
	}
	code {
		flex: 1;
		min-width: 0;
		padding-inline: var(--space-1);
		color: var(--ink);
		font-size: 13px;
		line-height: 18px;
		font-weight: 600;
		overflow-wrap: anywhere;
		user-select: all;
	}
	button {
		flex: none;
		background: var(--surface);
	}
</style>
