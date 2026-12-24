<script lang="ts">
	/**
	 * A lesson over the cook step. Its title, the running timers and Close stay put while the lesson
	 * scrolls under them, and it takes the width a desktop has.
	 */
	import { X } from '@lucide/svelte';
	import type { Snippet } from 'svelte';
	import { lessons, type LessonId } from './index.js';
	import Lesson from './Lesson.svelte';

	let { id, onclose, header }: { id: LessonId; onclose: () => void; header: Snippet } = $props();
	let dialog = $state<HTMLDialogElement>();
	$effect(() => dialog?.showModal());
</script>

<dialog
	bind:this={dialog}
	aria-labelledby="lesson-title"
	{onclose}
	onclick={(event) => {
		if (event.target === dialog) dialog?.close();
	}}
>
	<div class="sheet">
		<header>
			<h2 class="pc-headline" id="lesson-title">{lessons[id].title}</h2>
			<div class="timers">{@render header()}</div>
			<button type="button" class="pc-iconbtn is-filled" aria-label="Close" onclick={() => dialog?.close()}><X size={20} aria-hidden="true" /></button>
		</header>
		<!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolling box needs the keyboard) -->
		<div class="body" tabindex="0" role="region" aria-labelledby="lesson-title"><Lesson {id} level={3} /></div>
	</div>
</dialog>

<style>
	dialog {
		position: fixed;
		inset: auto 0 0;
		width: 100%;
		max-width: 100%;
		height: 94dvh;
		max-height: none;
		margin: 0;
		padding: 0;
		border: 0;
		border-radius: var(--radius-xl) var(--radius-xl) 0 0;
		background: var(--bg);
		box-shadow: var(--shadow-float);
		color: var(--ink);
		overflow: hidden;
	}
	dialog::backdrop {
		background: var(--scrim);
	}
	.sheet {
		display: grid;
		grid-template: auto minmax(0, 1fr) / minmax(0, 1fr);
		height: 100%;
	}
	header {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-3) var(--space-2) var(--space-5);
		border-bottom: 1px solid var(--hairline);
	}
	/* On a phone the timers get a line of their own, and none while nothing runs. */
	.timers {
		order: 1;
		grid-column: 1 / -1;
		min-width: 0;
		margin-left: calc(var(--space-2) * -1);
	}
	.timers:not(:has(li)) {
		display: contents;
	}
	.body {
		padding: var(--space-4) var(--space-4) calc(var(--space-6) + env(safe-area-inset-bottom, 0px));
		overflow: auto;
		overscroll-behavior: contain;
	}
	.body:focus-visible {
		outline: 2.5px solid var(--done);
		outline-offset: -3px;
	}
	@media (min-width: 40rem) {
		dialog {
			inset: 0;
			width: min(68rem, calc(100% - 4rem));
			height: fit-content;
			max-height: calc(100dvh - 4rem);
			margin: auto;
			border-radius: var(--radius-xl);
		}
		.sheet {
			height: auto;
			max-height: calc(100dvh - 4rem);
		}
		header {
			grid-template-columns: minmax(0, 1fr) minmax(0, auto) auto;
			padding: var(--space-3) var(--space-4) var(--space-3) var(--space-6);
		}
		.timers {
			order: 0;
			grid-column: auto;
			margin: 0;
		}
		.body {
			padding: var(--space-4) var(--space-6) var(--space-6);
		}
	}
	@media (prefers-reduced-motion: no-preference) {
		dialog[open] {
			animation: up 280ms var(--ease);
		}
		dialog[open]::backdrop {
			animation: fade 280ms var(--ease);
		}
		@keyframes up {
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
