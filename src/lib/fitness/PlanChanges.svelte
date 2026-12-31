<script lang="ts">
	import { enhance } from '$app/forms';
	import type { PlanChange } from '#lib/server/plan.js';
	import { once } from '#lib/ui/action.js';
	import { answersTo, isNote } from './changes.js';
	import type { LoadUnit } from './units.js';

	/**
	 * What the plan does differently since last time, or what is good to know about it, each in a
	 * sentence with its data. Every change can be kept, changed or refused, with plain forms, so it
	 * works without JavaScript.
	 */
	let {
		id,
		title,
		changes,
		unit,
		action,
		message
	}: { id: string; title: string; changes: readonly PlanChange[]; unit: LoadUnit; action: string; message?: string } = $props();
	const open = $derived(changes.filter((change) => !change.answered));
	/** Read notes are gone; an answer can be taken back. */
	const answered = $derived(changes.filter((change) => change.answered && !isNote(change)));
</script>

{#snippet answer(change: PlanChange, value: string, label: string, look: string)}
	<form method="POST" {action} use:enhance={once()}>
		<input type="hidden" name="key" value={change.key} />
		<input type="hidden" name="answer" {value} />
		<button class="pc-btn pc-btn--sm {look}">{label}<span class="pc-sr">: {change.text}</span></button>
	</form>
{/snippet}

{#if open.length || answered.length}
	<section {id} aria-labelledby="{id}-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="{id}-h">{title}</h2></div>
		{#if message}<p class="pc-error" role="alert">{message}</p>{/if}
		{#if open.length}
			<ul class="pc-card is-flush pc-list">
				{#each open as change (change.key)}
					{@const says = answersTo(change)}
					<li class="change">
						<p>{change.text}</p>
						<div class="answers">
							{@render answer(change, 'accepted', says.yes, change.kind === 'lessToday' ? '' : 'pc-btn--ghost')}
							{#if says.no}{@render answer(change, 'refused', says.no, 'pc-btn--plain')}{/if}
							{#if says.otherLoad}
								<details>
									<summary class="pc-btn pc-btn--sm pc-btn--plain">Other weight</summary>
									<form class="other" method="POST" {action} use:enhance={once()}>
										<input type="hidden" name="key" value={change.key} />
										<input type="hidden" name="answer" value="instead" />
										<input type="hidden" name="unit" value={unit} />
										<label>
											<span class="pc-sr">Weight to use, {unit}</span>
											<input class="pc-num" name="load" inputmode="decimal" autocomplete="off" required placeholder={unit} />
										</label>
										<button class="pc-btn pc-btn--sm">Use it</button>
									</form>
								</details>
							{/if}
						</div>
					</li>
				{/each}
			</ul>
		{/if}
		{#if answered.length}
			<details class="done">
				<summary>{answered.length} answered</summary>
				<ul class="pc-card is-flush pc-list">
					{#each answered as change (change.key)}
						<li class="change">
							<p>{#if !change.applied}<b>Not done.</b>{' '}{/if}{change.text}</p>
							<div class="answers">{@render answer(change, '', 'Undo', 'pc-btn--plain')}</div>
						</li>
					{/each}
				</ul>
			</details>
		{/if}
	</section>
{/if}

<style>
	.change {
		padding: var(--space-3) var(--space-4);
	}
	.change p {
		margin: 0;
		font-size: 15px;
		line-height: 21px;
	}
	.answers {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.answers .pc-btn {
		min-height: var(--tap);
	}
	.pc-btn--plain {
		padding-inline: var(--space-2);
	}
	details > summary {
		list-style: none;
		cursor: pointer;
	}
	details > summary::-webkit-details-marker {
		display: none;
	}
	.answers details[open] {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.other {
		display: flex;
		gap: var(--space-2);
	}
	.other input[name='load'] {
		width: 5.5rem;
		min-height: var(--tap);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-size: 16px;
		font-weight: 600;
	}
	.done > summary {
		display: inline-flex;
		align-items: center;
		min-height: var(--tap);
		padding-inline: var(--space-1);
		color: var(--done);
		font-size: 14px;
		font-weight: 600;
	}
</style>
