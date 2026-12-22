<script lang="ts">
	/**
	 * `ActionConfirmModal` (tech-design-voice §2.5): the owner's confirmation before a `confirm`
	 * action runs, whoever asked. It shows exactly what will change and who asked. Confirm counts
	 * only from a real click or key press in this dialog (`isTrusted` + user activation), so a
	 * script or an agent can't press it.
	 */
	import type { ConfirmRequest } from './executor.js';

	let { request, onanswer }: { request: ConfirmRequest; onanswer: (ok: boolean) => void } = $props();
	let dialog: HTMLDialogElement;

	$effect(() => {
		dialog.showModal();
		return () => dialog.close();
	});

	const trusted = (event: Event) =>
		event.isTrusted && (navigator as Navigator & { userActivation?: { isActive: boolean } }).userActivation?.isActive !== false;
</script>

<dialog
	bind:this={dialog}
	class="confirm"
	aria-labelledby="action-confirm-title"
	oncancel={(event) => {
		event.preventDefault();
		onanswer(false);
	}}
>
	<p class="pc-stat__label">{request.origin}</p>
	<h2 class="pc-title" id="action-confirm-title">{request.title}</h2>
	{#if request.lines.length}
		<ul class="lines">
			{#each request.lines as line, i (i)}<li>{line}</li>{/each}
		</ul>
	{/if}
	<div class="pc-actions">
		<button type="button" class="pc-btn" onclick={() => onanswer(false)}>Cancel</button>
		<button type="button" class="pc-btn pc-btn--primary" onclick={(event) => trusted(event) && onanswer(true)}
			>{request.action}</button
		>
	</div>
</dialog>

<style>
	.confirm {
		max-width: min(28rem, calc(100vw - 2rem));
		padding: 20px;
		border: 0;
		border-radius: var(--radius-lg);
		background: var(--surface);
		color: var(--ink);
		box-shadow: var(--shadow-float);
	}
	.confirm::backdrop {
		background: rgb(0 0 0 / 0.4);
	}
	.lines {
		margin: 12px 0 16px;
		padding: 0;
		list-style: none;
		display: grid;
		gap: 6px;
		overflow-wrap: anywhere;
	}
	.pc-actions {
		justify-content: flex-end;
	}
</style>
