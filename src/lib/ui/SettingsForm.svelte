<script lang="ts">
	import { enhance } from '$app/forms';
	import type { Snippet } from 'svelte';
	import { problemText } from '#lib/ui/action.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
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
	let saved = $state(false);
	/** Why the last change isn't saved. It stays until one is: the fields still show what was typed. */
	let problem = $state('');
	let queued = false;
	let form = $state<HTMLFormElement>();
	$effect(() => {
		hydrated = true;
	});

	function changed(event: Event) {
		if (!hydrated || !form) return;
		if ((event.target as HTMLElement).closest('[data-no-autosave]')) return;
		saved = false;
		held = check?.(new FormData(form)) ?? '';
		if (held) queued = false;
		else if (saving) queued = true;
		else form.requestSubmit();
	}
</script>

<form
	class="settings-form"
	data-autosave
	method="POST"
	{action}
	bind:this={form}
	onchange={changed}
	use:enhance={() => {
		saving = true;
		return async ({ result, update }) => {
			if (result.type === 'success' || result.type === 'redirect') {
				await update({ reset: false });
				problem = '';
				saved = true;
			} else {
				queued = false;
				// Brings the version a change in another tab made, so saving again can work.
				const fresh = await refreshQuietly('all');
				problem =
					result.type === 'failure' && result.status === 409 && fresh
						? 'This was changed somewhere else. Your change here isn\'t saved yet.'
						: // The fields still show the change, and the version check makes sending it again safe.
							fresh && !(result.type === 'failure' && result.status < 500)
							? failure
							: problemText(result, fresh, failure);
				showToast(problem);
			}
			saving = false;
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
	{#if problem && !held}
		<div class="problem">
			<p class="field-error">{problem}</p>
			<button class="pc-btn pc-btn--sm" disabled={saving}>Save again</button>
		</div>
	{/if}
	<p class="status" role="status">{saving ? 'Saving…' : saved && !problem ? 'Saved' : ''}</p>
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
	.problem {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
	}
	.problem > p {
		flex: 1 1 12rem;
	}
	.status {
		min-height: 16px;
		margin-top: calc(-1 * var(--space-4));
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 500;
	}
</style>
