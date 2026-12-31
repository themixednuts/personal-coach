<script lang="ts">
	/**
	 * "Tell the coach": what the coach read from the text (`/v1/coach/parse`), and the action it
	 * proposes, with where each number came from. Nothing is saved until Confirm. When nothing
	 * maps it says so plainly and links the screen the words point to. Agent help (Codex /
	 * Antigravity on the owner's server) is shown, disabled, with its reason.
	 */
	import { enhance } from '$app/forms';
	import { afterNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Sparkles } from '@lucide/svelte';
	import TellField from '#lib/shell/TellField.svelte';
	import { dayLabel } from '#lib/dates.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	// From the mic: the transcript and its reading arrive together (shallow route state).
	const spoken = $derived(page.state.tell);
	const heard = $derived(spoken?.text ?? data.text);
	const outcome = $derived(spoken ? (spoken.outcome as typeof data.outcome) : data.outcome);
	let sending = $state(false);
	// Of several changes in one sentence, the ones confirmed. The page stays until the last.
	let saved = $state<{ of: unknown; done: number[] }>({ of: null, done: [] });
	const done = $derived(saved.of === outcome ? saved.done : []);

	// The answer is where you go on, and is read out from there.
	afterNavigate(() => {
		if (outcome && !page.state.sheet) document.getElementById('result')?.focus({ preventScroll: true });
	});

	const choiceHref = (id: string) => `/tell?text=${encodeURIComponent(heard)}&choice=${encodeURIComponent(id)}`;
	const source = { text: 'said', conversion: 'converted', assumed: 'assumed', stored: 'stored' } as const;
	/**
	 * The server's reason in plain words: no rule id ("Rule D1: …", kept in `data-rule` for
	 * debugging), and nothing when the reason only describes the rule ("a weigh-in word and one
	 * number") rather than the owner's text or data.
	 */
	const plain = (reason: string) => {
		const rest = reason.replace(/^Rule [A-Z0-9]+:\s*/, '');
		if (rest !== reason && !rest.includes('"')) return null;
		return rest.replace(/"([^"]+)"/g, '$1');
	};
	/** Field names as words. */
	const fieldName: Record<string, string> = {
		weightLb: 'Weight (lb)',
		reps: 'Reps',
		durationSec: 'Seconds',
		loadLb: 'Load (lb)',
		loadKg: 'Load (kg)',
		amountCents: 'Amount (cents)',
		quantity: 'Quantity',
		calories: 'Calories',
		proteinG: 'Protein (g)',
		carbsG: 'Carbs (g)',
		fatG: 'Fat (g)',
		nutrition: 'Nutrition',
		weights: 'Weight',
		pullUps: 'Pull-ups',
		pushUps: 'Push-ups',
		name: 'What it was'
	};
	const field = (key: string) => fieldName[key] ?? key;
</script>

<svelte:head><title>Tell the coach · Personal Coach</title></svelte:head>

<div class="page tell">
	<PageHeader title="Tell the coach" back={{ href: '/', label: 'Today' }} />

	<TellField value={heard} id="tell-page-text" titled />

	{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>
	{:else if data.unread && !spoken}<p class="pc-error" role="alert">The coach couldn't read that right now. Nothing was saved. Check it again in a moment.</p>{/if}

	{#if outcome}
		<section class="pc-card result" id="result" tabindex="-1" aria-labelledby="heard-h">
			<p class="pc-stat__label" id="heard-h" data-rule={outcome.rule ?? undefined}>You said</p>
			<p class="pc-headline heard">“{outcome.transcript}”</p>
			{#if outcome.status !== 'noMatch' && plain(outcome.reason)}<p class="pc-row__meta">{plain(outcome.reason)}</p>{/if}

			{#if outcome.status === 'match'}
				{#each outcome.proposals as proposal, i (i)}
					<form
						class="proposal"
						method="POST"
						action="?/run"
						use:enhance={() => {
							sending = true;
							return async ({ result, update }) => {
								sending = false;
								if (result.type === 'success' && result.data) {
									showToast(String(result.data.message ?? 'Done.'));
									saved = { of: outcome, done: [...done, i] };
									if (saved.done.length < (outcome?.proposals.length ?? 0)) return;
									await goto(String(result.data.href ?? '/'), { refreshAll: true });
								} else await update();
							};
						}}
					>
						<p class="pc-title">{proposal.line}</p>
						{#if proposal.savedAs}<p class="pc-body">Saved as {dayLabel(proposal.savedAs.day)}{proposal.savedAs.time ? `, ${proposal.savedAs.time}` : ''}</p>{/if}
						{#each proposal.numbers as n, k (k)}
							<p class="pc-row__meta">{field(n.field)}: {n.value} · {source[n.source]}{n.detail && n.detail !== 'said' ? ` (${n.detail})` : ''}</p>
						{/each}
						{#each proposal.assumptions as assumption, k (k)}<p class="pc-row__meta">{assumption}</p>{/each}
						<input type="hidden" name="tool" value={proposal.tool} />
						<input type="hidden" name="input" value={JSON.stringify(proposal.input)} />
						<input type="hidden" name="text" value={heard} />
						{#if done.includes(i)}
							<p class="pc-row__meta" role="status">Saved</p>
						{:else}
							<div class="pc-actions">
								<a class="pc-btn" href="/">Cancel</a>
								<button class="pc-btn pc-btn--primary" disabled={sending}>{sending ? 'Saving…' : 'Confirm'}</button>
							</div>
						{/if}
					</form>
				{/each}
				{#if outcome.screen}<p class="pc-row__meta">Details: <a href={outcome.screen.href}>{outcome.screen.label}</a></p>{/if}
			{:else if outcome.status === 'ambiguous'}
				<p class="pc-body">{outcome.choices[0]?.kind === 'day' ? 'Which day?' : 'Which one?'}</p>
				<div class="pc-actions">
					{#each outcome.choices as choice (choice.id)}
						<a class="pc-btn" href={choiceHref(choice.id)}>{choice.label}{choice.inSession ? ' · in this workout' : ''}</a>
					{/each}
				</div>
			{:else if outcome.status === 'incomplete'}
				{#if outcome.missing.length}<p class="pc-body">Missing: {outcome.missing.map(field).join(', ')}. The coach doesn't guess it.</p>{/if}
				{#if outcome.screen}<div class="pc-actions"><a class="pc-btn pc-btn--primary" href={outcome.screen.href}>{outcome.screen.label}</a></div>{/if}
			{:else}
				<!-- No screen on a no-match: a screen picked from loose words would be a guess. -->
				<p class="pc-body">The coach couldn't turn this into an action. Nothing was saved.</p>
			{/if}
		</section>

		{#if outcome.status === 'noMatch'}
			<section class="pc-card agent" aria-labelledby="agent-h">
				<h2 class="pc-title" id="agent-h">Ask an agent</h2>
				<div class="pc-actions">
					<button class="pc-btn" type="button" aria-disabled="true" aria-describedby="agent-why"
						><Sparkles size={16} aria-hidden="true" />Ask Codex</button
					>
					<button class="pc-btn" type="button" aria-disabled="true" aria-describedby="agent-why"
						><Sparkles size={16} aria-hidden="true" />Ask Antigravity</button
					>
				</div>
				<p class="pc-row__meta" id="agent-why">
					Agent help needs the coach server's agent runner (not set up yet). It would only suggest an action for you to confirm.
				</p>
			</section>
		{/if}
	{/if}
</div>

<style>
	.tell > :global(.pc-head ~ * + *) {
		margin-top: var(--space-4);
	}
	.result,
	.agent {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-4);
	}
	.result:focus {
		outline: none;
	}
	.heard {
		overflow-wrap: anywhere;
	}
	.proposal {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	[aria-disabled='true'] {
		opacity: 0.5;
		cursor: not-allowed;
	}
</style>
