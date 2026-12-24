<script lang="ts">
	import { fly } from 'svelte/transition';
	import { prefersReducedMotion } from 'svelte/motion';
	import { tick } from 'svelte';
	import { dismissToast, holdToast, resumeToast, toast } from './toast.svelte';

	/**
	 * Removing a row by keyboard takes the focused button with it, so Undo takes over the focus.
	 * Only then: a mouse or a finger finds the toast by itself.
	 */
	function takeOver(button: HTMLButtonElement) {
		if (document.activeElement && document.activeElement !== document.body) return;
		button.focus({ preventScroll: true });
		if (!button.matches(':focus-visible')) button.blur();
	}
	/** Keeps the message in the sheet that's open, where it can be pressed and is read out. */
	function followSheet(toaster: HTMLElement) {
		const home = toaster.parentElement!;
		$effect(() => {
			void toast.current;
			const sheets = document.querySelectorAll<HTMLElement>('dialog:modal');
			const place = sheets[sheets.length - 1] ?? home;
			if (toaster.parentElement !== place) place.append(toaster);
			if (place === home) return;
			const back = () => home.append(toaster);
			place.addEventListener('close', back, { once: true });
			return () => place.removeEventListener('close', back);
		});
		return () => home.append(toaster);
	}
	type Action = NonNullable<NonNullable<typeof toast.current>['action']>;
	async function goBack(action: Action) {
		await tick();
		if (!document.activeElement || document.activeElement === document.body) action.back?.()?.focus();
	}
	async function run(action: Action) {
		dismissToast();
		await action.run();
		await goBack(action);
	}
	function escape(event: KeyboardEvent, action: Action) {
		if (event.key !== 'Escape') return;
		(event.currentTarget as HTMLElement).blur();
		dismissToast();
		void goBack(action);
	}
</script>

<!--
	A sheet is a modal dialog: everything outside it is under it, inert and unread. As a popover the
	toaster can be lifted above one, but it stays inert, so with a sheet open it moves into that sheet.
-->
<div class="toaster" role="status" aria-live="polite" aria-atomic="true" {@attach followSheet}>
	{#if toast.current}
		{@const current = toast.current}
		{#key current.id}
			<div class="toast" transition:fly={{ y: prefersReducedMotion.current ? 0 : -16, duration: 200 }}>
				<span>{current.message}</span>
				{#if current.action}
					{@const action = current.action}
					<button
						type="button"
						{@attach takeOver}
						onfocus={(event) => event.currentTarget.matches(':focus-visible') && holdToast()}
						onblur={resumeToast}
						onkeydown={(event) => escape(event, action)}
						onclick={() => run(action)}>{action.label}</button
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
