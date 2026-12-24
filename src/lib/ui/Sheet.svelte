<script lang="ts">
	import { browser } from '$app/env';
	import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
	import { X } from '@lucide/svelte';
	import { tick, untrack, type Snippet } from 'svelte';
	import { closeSheet, dropHash, dropRefusal, isOpen, leaveSent, openingOf, openSheet, showSent } from './sheet.svelte.js';
	import { forget, isFilledIn, onLeaving, readBack, writeDown } from './typing.js';

	/**
	 * The one sheet of the app. A link to `#id` opens it, with `data-about` for what it is about;
	 * Back, Escape, the scrim and Close close it. What is typed in it outlives a reload and a link
	 * followed from inside, and is gone once the sheet is closed.
	 */
	type Props = {
		/** Element id; triggers link to `#id` so the sheet still opens without JavaScript (:target). */
		id: string;
		title: string;
		/** Open as the server sends it, e.g. after a rejected submit, or once an answer says so. */
		initiallyOpen?: boolean;
		/** Off for a sheet about something only this visit knows: a reload leaves it closed. */
		reopens?: boolean;
		/** "Close" shows a round X; any other word (e.g. "Done" after edits that save themselves) a pill. */
		closeLabel?: string;
		/** For a page's worth: as tall as a phone allows and wide on a desktop, under a head that stays. */
		wide?: boolean;
		/** Stays in the head of a wide sheet, e.g. running timers. */
		bar?: Snippet;
		children: Snippet;
	};

	let { id, title, initiallyOpen = false, reopens = true, closeLabel = 'Close', wide = false, bar, children }: Props = $props();
	let dialog = $state<HTMLDialogElement>();
	/** The page is live: before that the router takes no steps. */
	let live = $state(false);
	const open = $derived(isOpen(id) && (reopens || live));
	// Only for the server's HTML. In the browser, Svelte would write `open` again whenever another
	// attribute or the title changes, and hide a modal while the page behind it stays blocked.
	const startOpen = $derived(!browser && initiallyOpen ? { open: true } : {});

	// The server's open sheet stays open as the page comes alive.
	if (browser) untrack(() => initiallyOpen && document.getElementById(id)?.hasAttribute('open') && showSent(id));

	/** Leaving the page, not closing the sheet: what is typed is kept for coming back. */
	let leaving = false;
	/** This opening's name while it is open. */
	let opening: string | null = null;
	const write = () => opening && dialog && writeDown(opening, dialog);

	$effect(() => {
		if (!dialog) return;
		const sheet = dialog;
		if (open) {
			const now = openingOf(id);
			if (!sheet.matches(':modal')) {
				// Not `close()`: it would say so a moment later, when the sheet is open again.
				sheet.removeAttribute('open');
				sheet.showModal();
			}
			if (now === opening) return;
			opening = now;
			void tick().then(() => readBack(now, sheet));
		} else {
			if (sheet.open) sheet.close();
			if (opening && !leaving) cancelled(opening, sheet);
			opening = null;
		}
	});
	function cancelled(name: string, sheet: HTMLElement) {
		forget(name);
		for (const form of sheet.querySelectorAll('form')) if (isFilledIn(form)) form.reset();
		if (untrack(() => initiallyOpen)) void dropRefusal();
	}
	$effect(() =>
		onLeaving(
			() => write(),
			() => opening && forget(opening)
		)
	);

	beforeNavigate(({ shallow, willUnload, from, to }) => {
		// After a reload the router goes back to this same page as if it were another.
		if (shallow || (!willUnload && from?.url.pathname === to?.url.pathname)) return;
		write();
		leaving = true;
	});
	let answered = false;
	afterNavigate(({ type, from, to, shallow }) => {
		live = true;
		if (shallow) return;
		leaving = false;
		if (from && from.url.pathname !== to?.url.pathname) leaveSent();
		answered = initiallyOpen;
		if (type === 'enter' && !reopens && isOpen(id)) return void closeSheet();
		if (type === 'popstate') return;
		if (to?.url.hash === `#${id}`) {
			void dropHash();
			void openSheet(id);
		} else if (initiallyOpen) void openSheet(id);
	});
	// An answer that comes without going anywhere: a refused save, a barcode looked up.
	$effect(() => {
		const now = initiallyOpen;
		untrack(() => {
			if (live && now && !answered) void openSheet(id);
			answered = now;
		});
	});

	// Every link to `#id` on this page opens the sheet as a modal once hydrated (and still works
	// without JS). In the capture phase: SvelteKit remembers a clicked hash as the current address
	// and swallows the next click on it, so a closed sheet would never open again.
	const plain = (event: MouseEvent) => event.button === 0 && !event.metaKey && !event.ctrlKey && !event.shiftKey && !event.altKey;
	$effect(() => {
		if (dialog) dialog.dataset.ready = '';
		function onclick(event: MouseEvent) {
			const link = (event.target as Element | null)?.closest?.<HTMLAnchorElement>('a[href]');
			if (!plain(event) || link?.hash !== `#${id}` || link.origin !== location.origin || link.pathname !== location.pathname) return;
			event.preventDefault();
			void openSheet(id, link.dataset.about);
		}
		document.addEventListener('click', onclick, true);
		return () => document.removeEventListener('click', onclick, true);
	});

	function close(event?: Event) {
		event?.preventDefault();
		dialog?.close();
	}
	/** Closed by whichever way: Close, the scrim, Escape, or a Back that got here first. */
	function closed() {
		if (!dialog?.open && isOpen(id)) void closeSheet();
	}
	function onclick(event: MouseEvent) {
		if (event.target === dialog) return close();
		// A choice that takes the place of the page under the sheet, not of the sheet's own step.
		const link = (event.target as Element).closest<HTMLAnchorElement>('a[data-sveltekit-replacestate]');
		if (!link || !plain(event) || event.defaultPrevented) return;
		event.preventDefault();
		void closeSheet().then(() => goto(link.href, { replace: true, reset: false }));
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
	class:is-wide={wide}
	aria-labelledby={`${id}-title`}
	{...startOpen}
	onclose={closed}
	{onclick}
>
	<div class="pc-sheet__body">
		<!-- svelte-ignore a11y_no_static_element_interactions (a touch shortcut; Close and Escape do the same) -->
		<header class="pc-sheet__head" onpointerdown={grab} onpointermove={pull} onpointerup={release} onpointercancel={release}>
			<span class="pc-sheet__grabber" aria-hidden="true"></span>
			<h2 class="pc-title" id={`${id}-title`} tabindex="-1">{title}</h2>
			{#if closeLabel === 'Close'}
				<a class="pc-iconbtn is-filled" href="#top" onclick={close} aria-label="Close"><X size={20} aria-hidden="true" /></a>
			{:else}
				<a class="pc-btn pc-btn--sm pc-btn--primary" href="#top" onclick={close}>{closeLabel}</a>
			{/if}
			{#if bar && open}<div class="bar">{@render bar()}</div>{/if}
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
	.pc-sheet:focus-visible,
	.pc-sheet__head > .pc-title:focus-visible {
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
	.is-wide {
		height: 94dvh;
		max-height: none;
	}
	.is-wide .pc-sheet__head {
		position: sticky;
		top: 0;
		z-index: 1;
		margin: calc(var(--space-2) * -1) calc(var(--space-4) * -1) 0;
		padding: var(--space-2) var(--space-5) var(--space-2);
		border-bottom: 1px solid var(--hairline);
		background: var(--bg);
	}
	/* A line of its own on a phone, and none while there is nothing in it. */
	.bar {
		flex: 1 0 100%;
		min-width: 0;
	}
	.bar:not(:has(li)) {
		display: contents;
	}
	@media (min-width: 40rem) {
		.pc-sheet {
			inset: 0;
			width: min(30rem, calc(100% - 2rem));
			height: fit-content;
			margin: auto;
			border-radius: var(--radius-xl);
		}
		.pc-sheet.is-wide {
			width: min(68rem, calc(100% - 4rem));
			max-height: calc(100dvh - 4rem);
		}
		.is-wide .pc-sheet__head {
			margin: calc(var(--space-6) * -1) calc(var(--space-6) * -1) 0;
			padding: var(--space-3) var(--space-6);
		}
		.bar {
			flex: 0 1 auto;
			order: 0;
		}
		.is-wide .pc-sheet__head:has(.bar) > :global(.pc-iconbtn) {
			order: 1;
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
