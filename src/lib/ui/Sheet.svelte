<script lang="ts">
	import { browser } from '$app/env';
	import { afterNavigate, replaceState } from '$app/navigation';
	import { page } from '$app/state';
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
	// Only for the server's HTML. In the browser, Svelte would write `open` again whenever another
	// attribute or the title changes, and hide a modal while the page behind it stays blocked.
	const startOpen = $derived(!browser && initiallyOpen ? { open: true } : {});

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

	// Every link to `#id` on this page opens the sheet as a modal once hydrated (and still works
	// without JS). In the capture phase: SvelteKit remembers a clicked hash as the current address
	// and swallows the next click on it, so a closed sheet would never open again.
	$effect(() => {
		if (dialog) dialog.dataset.ready = '';
		function onclick(event: MouseEvent) {
			if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
			const link = (event.target as Element | null)?.closest?.<HTMLAnchorElement>('a[href]');
			if (!link || link.hash !== `#${id}` || link.origin !== location.origin || link.pathname !== location.pathname) return;
			event.preventDefault();
			open = true;
		}
		document.addEventListener('click', onclick, true);
		return () => document.removeEventListener('click', onclick, true);
	});
	// A link from another page (`/food#log-food`) arrives with the hash; going on to another page
	// from inside the sheet leaves it behind.
	afterNavigate(({ from, to }) => {
		if (to?.url.hash === `#${id}`) open = true;
		else if (from && to && from.url.pathname !== to.url.pathname) open = false;
	});

	function close(event?: Event) {
		event?.preventDefault();
		open = false;
	}
	function closed() {
		open = false;
		// Else a reload or Back would open it again.
		if (location.hash === `#${id}`) replaceState(location.pathname + location.search, page.state);
	}

	// ---- The grabber: pull the sheet's top down to close it ----
	let from: number | null = null;
	let pulled = 0;
	function shift(by: number) {
		pulled = by;
		if (dialog) dialog.style.transform = by ? `translateY(${by}px)` : '';
	}
	function grab(event: PointerEvent) {
		if (event.pointerType === 'mouse' || (event.target as Element).closest('a, button')) return;
		from = event.clientY;
		(event.currentTarget as Element).setPointerCapture(event.pointerId);
	}
	function pull(event: PointerEvent) {
		if (from !== null) shift(Math.max(0, event.clientY - from));
	}
	function release(event: PointerEvent) {
		if (from !== null && event.type === 'pointerup' && pulled > 80) close();
		from = null;
		shift(0);
	}
</script>

<dialog
	bind:this={dialog}
	{id}
	class="pc-sheet"
	aria-labelledby={`${id}-title`}
	{...startOpen}
	onclose={closed}
	onclick={(event) => {
		if (event.target === dialog) close();
	}}
>
	<div class="pc-sheet__body">
		<!-- svelte-ignore a11y_no_static_element_interactions (a touch shortcut; Close and Escape do the same) -->
		<header class="pc-sheet__head" onpointerdown={grab} onpointermove={pull} onpointerup={release} onpointercancel={release}>
			<span class="pc-sheet__grabber" aria-hidden="true"></span>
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
	.pc-sheet:target:not([open], :global([data-ready])),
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
		flex: none;
		margin: 0 calc(50% - 18px) var(--space-1);
		width: 36px;
		height: 5px;
		border-radius: var(--radius-full);
		background: var(--line);
	}
	.pc-sheet__head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-top: calc(var(--space-2) * -1);
		padding: var(--space-2) var(--space-1) 0;
		touch-action: none;
	}
	.pc-sheet__head > .pc-title {
		flex: 1;
		min-width: 0;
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
