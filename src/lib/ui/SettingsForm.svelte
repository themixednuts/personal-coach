<script lang="ts">
	import { enhance } from '$app/forms';
	import type { Snippet } from 'svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';

	/**
	 * A settings sub-screen's form (My plan, Goals). With JavaScript every change saves on its own
	 * (queued so saves never race the version check); without it, Save posts and goes back.
	 */
	let {
		version,
		message,
		failure = "Couldn't save. Try again.",
		action = '?/save',
		check,
		held = $bindable(''),
		children
	}: {
		version: number;
		message?: string;
		/** Toast text when a save fails without a server message. */
		failure?: string;
		action?: string;
		/** What is still missing before these choices can be saved together; '' when nothing is. */
		check?: (form: FormData) => string;
		/** That answer, for the screen to show where it applies. Nothing is sent meanwhile. */
		held?: string;
		children: Snippet;
	} = $props();

	let hydrated = $state(false);
	let saving = $state(false);
	let queued = false;
	let form = $state<HTMLFormElement>();
	$effect(() => {
		hydrated = true;
	});

	function changed(event: Event) {
		if (!hydrated || !form) return;
		if ((event.target as HTMLElement).closest('[data-no-autosave]')) return;
		held = check?.(new FormData(form)) ?? '';
		if (held) queued = false;
		else if (saving) queued = true;
		else form.requestSubmit();
	}
</script>

<form
	class="settings-form"
	method="POST"
	{action}
	bind:this={form}
	onchange={changed}
	use:enhance={() => {
		saving = true;
		return async ({ result, update }) => {
			saving = false;
			if (result.type === 'failure') {
				queued = false;
				showToast(String(result.data?.message ?? failure));
			}
			await update({ reset: false });
			if (queued) {
				queued = false;
				queueMicrotask(() => form?.requestSubmit());
			}
		};
	}}
>
	<input type="hidden" name="version" value={version} />
	{@render children()}
	{#if message && !hydrated}<p class="field-error" role="alert">{message}</p>{/if}
	<p class="status" role="status">{saving ? 'Saving…' : ''}</p>
	{#if !hydrated}<button class="pc-btn pc-btn--lg pc-btn--primary">Save</button>{/if}
</form>

<style>
	.settings-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
	}
	.settings-form :global(.group) {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
	}
	.settings-form :global(.group > * + *) {
		box-shadow: inset 0 1px 0 var(--hairline);
	}
	.settings-form :global(.choice-field) {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4) var(--space-4);
	}
	.settings-form :global(.row-label) {
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 500;
	}
	.settings-form :global(.switch-row) {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: 52px;
		padding: 0 var(--space-4);
		font-size: 16px;
		font-weight: 600;
		cursor: pointer;
	}
	.settings-form :global(.helper) {
		margin: calc(-1 * var(--space-3)) var(--space-1) 0;
		color: var(--ink-3);
		font-size: 12px;
		line-height: 16px;
		font-weight: 500;
	}
	.settings-form :global(.field-error) {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
	.status {
		min-height: 16px;
		margin-top: calc(-1 * var(--space-4));
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 500;
	}
</style>
