<script lang="ts">
	/** What the phone is doing with Apple Health data, when it matters: still sending, or unusually quiet. */
	import { Hourglass } from '@lucide/svelte';
	import { dayTime, fullDate } from '#lib/dates.js';
	import type { HealthMail } from '#lib/health.js';
	import { ago } from '#lib/money/labels.js';
	import { notices } from './measures.js';

	let { mail, now }: { mail: HealthMail; now: number } = $props();
	const found = $derived(notices(mail, { day: fullDate, dayTime }));
	const last = $derived(mail.received.map((r) => r.receivedAt).sort().at(-1));
</script>

{#each found as notice (notice.title)}
	<section class="pc-card notice" aria-label={notice.title}>
		<span class="icon"><Hourglass size={20} aria-hidden="true" /></span>
		<div>
			<h2 class="pc-headline">{notice.title}</h2>
			<p class="pc-callout">{notice.text}</p>
			<p class="pc-callout step">{notice.steps}</p>
			{#if last}<p class="pc-footnote">Last received {ago(last, now)}</p>{/if}
		</div>
	</section>
{/each}

<style>
	.notice {
		display: flex;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	.icon {
		color: var(--ink-3);
	}
	.notice > div {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-1);
		overflow-wrap: anywhere;
	}
	.step {
		color: var(--ink);
	}
</style>
