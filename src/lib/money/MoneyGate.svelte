<script lang="ts">
	/**
	 * Why Money shows no figures (StFinEmpty): the connection's state in the server's words, what
	 * to do next, and the glance cards with the state's word where a figure would be. Never $0.
	 */
	import { Landmark } from '@lucide/svelte';
	import type { Gate } from '#lib/server/money/view.js';
	import { ago, gateTitle, gateWord } from './labels.js';

	let { gate, glance = true }: { gate: Gate; glance?: boolean } = $props();
	const key = $derived(!gate.configured ? 'notConfigured' : gate.status);
	const transient = $derived(gate.status === 'maintenance' || gate.status === 'unreachable');
	const checked = $derived(ago(gate.checkedAt));
	const action = $derived(
		key === 'notConfigured' ? 'Open budget settings' : key === 'notConnected' ? 'Connect budget' : key === 'budgetNotChosen' ? 'Choose a budget' : 'Reconnect'
	);
</script>

<section class="pc-empty gate" aria-labelledby="gate-h" data-gate={key}>
	<span class="pc-empty__icon"><Landmark size={24} aria-hidden="true" /></span>
	<h2 class="pc-empty__title" id="gate-h">{gateTitle[key] ?? gateTitle.notConnected}</h2>
	<p class="pc-empty__body">{gate.message}</p>
	{#if gate.retryAfterSeconds}<p class="pc-row__meta">Try again in about {Math.ceil(gate.retryAfterSeconds / 60)} min.</p>{/if}
	{#if checked && transient}<p class="pc-row__meta">Checked {checked}.</p>{/if}
	<div class="pc-actions">
		{#if transient}
			<a class="pc-btn pc-btn--primary" href="?" data-sveltekit-reload>Try again</a>
		{:else}
			<a class="pc-btn pc-btn--primary" href="/more/budget">{action}</a>
		{/if}
	</div>
</section>

{#if glance}
	<!-- svelte-ignore a11y_no_noninteractive_tabindex (no links in these cards, so the shelf itself takes focus to scroll by keyboard) -->
	<ul class="pc-shelf glance" aria-label="Budget at a glance" tabindex="0">
		{#each [['Ready to assign', 'This month'], ['Bills due', 'Next bills'], ['Envelopes', 'Amounts left']] as [label, note] (label)}
			<li class="pc-glance">
				<span class="pc-glance__label"><span class="pc-dot"></span>{label}</span>
				<span class="pc-glance__value word">{gateWord[key] ?? 'Not connected'}</span>
				<span class="pc-glance__note">{note}</span>
			</li>
		{/each}
	</ul>
{/if}

<style>
	.glance {
		margin-top: var(--space-4);
	}
	.word {
		color: var(--ink-2);
		font-size: 17px;
	}
	@media (min-width: 60rem) {
		.glance {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
		}
		.glance :global(.pc-glance) {
			width: auto;
		}
	}
</style>
