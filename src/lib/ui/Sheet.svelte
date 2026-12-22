<script lang="ts">
	import { X } from '@lucide/svelte';
	import type { Snippet } from 'svelte';

	type Props = {
		/** Element id; triggers link to `#id` so the sheet still opens without JavaScript (:target). */
		id: string;
		title: string;
		open?: boolean;
		/** Render already open from the server, e.g. after a rejected submit. */
		initiallyOpen?: boolean;
		/** "Close" shows a round X; any other word (e.g. "Done" after edits that save themselves) a pill. */
		closeLabel?: string;
		children: Snippet;
	};

	let {
		id,
		title,
		open = $bindable(false),
		initiallyOpen = false,
		closeLabel = 'Close',
		children
	}: Props = $props();
	let dialog = $state<HTMLDialogElement>();

	$effect(() => {
		if (!dialog) return;
		if (open && !dialog.matches(':modal')) {
			if (dialog.open) dialog.close();
			dialog.showModal();
		} else if (!open && dialog.open) {
			dialog.close();
		}
	});

	$effect(() => {
		// A server-rendered open sheet becomes a proper modal once hydrated.
		if (initiallyOpen) open = true;
	});

	// Every `#id` trigger link opens the sheet as a modal once hydrated (and still works without JS).
	$effect(() => {
		function onclick(event: MouseEvent) {
			if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey) return;
			const link = (event.target as Element | null)?.closest?.('a[href]');
			if (!link || link.getAttribute('href') !== `#${id}`) return;
			event.preventDefault();
			open = true;
		}
		document.addEventListener('click', onclick);
		return () => document.removeEventListener('click', onclick);
	});

	function close(event?: Event) {
		event?.preventDefault();
		open = false;
	}
</script>

<dialog
	bind:this={dialog}
	{id}
	class="pc-sheet"
	aria-labelledby={`${id}-title`}
	open={initiallyOpen || undefined}
	onclose={() => (open = false)}
	onclick={(event) => {
		if (event.target === dialog) close();
	}}
>
	<div class="pc-sheet__body">
		<span class="pc-sheet__grabber" aria-hidden="true"></span>
		<header class="pc-sheet__head">
			<h2 class="pc-title" id={`${id}-title`}>{title}</h2>
			{#if closeLabel === 'Close'}
				<a class="pc-iconbtn is-filled" href="#top" onclick={close} aria-label="Close"><X size={20} aria-hidden="true" /></a>
			{:else}
				<a class="pc-btn pc-btn--sm pc-btn--primary" href="#top" onclick={close}>{closeLabel}</a>
			{/if}
		</header>
		{@render children()}
	</div>
</dialog>

<style>
	.pc-sheet {
		position: fixed;
		inset: auto 0 0;
		width: 100%;
		max-width: 100%;
		max-height: min(90dvh, 52rem);
		margin: 0;
		padding: 0;
		border: 0;
		border-radius: var(--radius-xl) var(--radius-xl) 0 0;
		background: var(--bg);
		box-shadow: var(--shadow-float);
		color: var(--ink);
		overflow: auto;
		overscroll-behavior: contain;
	}
	.pc-sheet:focus-visible {
		outline: none;
	}
	/*
	 * Without JavaScript the trigger link targets the sheet, or the server opens it (`open`, not
	 * modal). Either way it sits above the tab bar with its own scrim.
	 */
	.pc-sheet:target:not([open]),
	.pc-sheet[open]:not(:modal) {
		display: block;
		z-index: 50;
		box-shadow: 0 0 0 100vmax var(--scrim);
	}
	.pc-sheet::backdrop {
		background: var(--scrim);
	}
	.pc-sheet__body {
		display: grid;
		/* Never wider than the sheet, whatever a field's intrinsic width. */
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
		padding: var(--space-2) var(--space-4) calc(var(--space-6) + env(safe-area-inset-bottom, 0px));
	}
	.pc-sheet__body > :global(.pc-section) {
		margin-top: 0;
	}
	.pc-sheet__grabber {
		justify-self: center;
		width: 36px;
		height: 5px;
		border-radius: var(--radius-full);
		background: var(--line);
	}
	.pc-sheet__head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: 0 var(--space-1);
	}
	@media (min-width: 40rem) {
		.pc-sheet {
			inset: 0;
			width: min(30rem, calc(100% - 2rem));
			height: fit-content;
			margin: auto;
			border-radius: var(--radius-xl);
		}
		.pc-sheet__grabber {
			display: none;
		}
		.pc-sheet__body {
			padding: var(--space-6);
		}
	}
	@media (prefers-reduced-motion: no-preference) {
		.pc-sheet[open] {
			animation: sheet-up 280ms var(--ease);
		}
		.pc-sheet[open]::backdrop {
			animation: fade 280ms var(--ease);
		}
		@keyframes sheet-up {
			from {
				transform: translateY(24px);
				opacity: 0;
			}
		}
		@keyframes fade {
			from {
				opacity: 0;
			}
		}
	}
</style>
