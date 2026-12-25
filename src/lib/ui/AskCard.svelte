<script lang="ts">
	import { enhance } from '$app/forms';
	import { once } from '#lib/ui/action.js';

	/** One question where its answer matters. It stays until it is answered or dismissed for good. */
	let {
		title,
		body,
		answer,
		dismiss
	}: {
		title: string;
		/** What the answer changes. */
		body: string;
		answer: { label: string; href: string };
		/** A form action that ends the question. */
		dismiss: { label: string; action: string };
	} = $props();
</script>

<section class="pc-card ask" aria-labelledby="ask-h">
	<h2 class="pc-headline" id="ask-h">{title}</h2>
	<p>{body}</p>
	<div class="answers">
		<a class="pc-btn pc-btn--sm pc-btn--primary" href={answer.href}>{answer.label}</a>
		<form method="POST" action={dismiss.action} use:enhance={once()}><button class="pc-btn pc-btn--sm pc-btn--plain">{dismiss.label}</button></form>
	</div>
</section>

<style>
	.ask {
		margin-bottom: var(--space-4);
	}
	p {
		margin: var(--space-1) 0 var(--space-3);
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.answers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.answers .pc-btn {
		min-height: var(--tap);
	}
</style>
