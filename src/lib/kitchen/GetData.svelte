<script lang="ts">
	import { enhance } from '$app/forms';
	import type { Component, Snippet } from 'svelte';
	import { refreshKitchen, type Changes } from './changes.svelte.js';

	/** Something to download to the owner's own server: what it is, one tap, and how far it is. */
	let {
		id,
		icon: Icon,
		title,
		running,
		done = 0,
		total = null,
		action,
		button,
		requestId,
		changes,
		children
	}: {
		id: string;
		icon: Component<{ size?: number; 'aria-hidden'?: 'true' }>;
		title: string;
		running: boolean;
		done?: number | null;
		total?: number | null;
		action: string;
		button: string;
		requestId: string;
		changes: Changes;
		children: Snippet;
	} = $props();

	// It goes on by itself on the server; the page only looks how far it is.
	$effect(() => {
		if (!running) return;
		const timer = setInterval(() => {
			if (document.visibilityState === 'visible') void refreshKitchen();
		}, 3000);
		return () => clearInterval(timer);
	});
</script>

<section class="pc-card" aria-labelledby={id}>
	<Icon size={22} aria-hidden="true" />
	<div>
		<h2 class="pc-headline" {id}>{title}</h2>
		<p>{@render children()}</p>
		{#if running}
			<progress aria-labelledby={id} max={total ?? undefined} value={total && done ? Math.min(done, total) : undefined}></progress>
		{:else}
			<form method="POST" {action} use:enhance={changes.submit()}>
				<input type="hidden" name="requestId" value={requestId} />
				<button class="pc-btn pc-btn--sm pc-btn--primary">{button}</button>
			</form>
		{/if}
	</div>
</section>

<style>
	section {
		display: flex;
		gap: var(--space-3);
		margin: var(--space-4) 0;
	}
	section > :global(svg) {
		flex: none;
		margin-top: 2px;
		color: var(--ink-3);
	}
	div {
		flex: 1;
		min-width: 0;
	}
	p {
		margin: var(--space-1) 0 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	form {
		margin-top: var(--space-3);
	}
	button {
		min-height: var(--tap);
	}
	progress {
		display: block;
		width: 100%;
		height: 8px;
		margin: var(--space-3) 0 var(--space-1);
		accent-color: var(--positive);
	}
</style>
