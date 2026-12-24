<script lang="ts" generics="Id extends string">
	/** Lessons to pick from: a picture, what each one shows, and which were opened before. */
	import type { Snippet } from 'svelte';

	type Card = { id: Id; href: string; title: string; about: string; opened: boolean };
	let { cards, picture }: { cards: Card[]; picture: Snippet<[Id]> } = $props();
</script>

<ul>
	{#each cards as card (card.id)}
		<li>
			<a class="pc-card" href={card.href}>
				<span class="picture">{@render picture(card.id)}</span>
				<span class="words">
					<span class="pc-row__title">{card.title}</span>
					<span class="pc-row__meta">{card.about}</span>
					{#if card.opened}<span class="pc-row__meta opened">Opened</span>{/if}
				</span>
			</a>
		</li>
	{/each}
</ul>

<style>
	ul {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 8.5rem), 1fr));
		gap: var(--space-3);
		margin: var(--space-4) 0 0;
		padding: 0;
		list-style: none;
	}
	a {
		display: grid;
		grid-template-rows: auto 1fr;
		height: 100%;
		padding: 0;
		overflow: hidden;
		color: inherit;
		text-decoration: none;
	}
	.picture > :global(.thumb) {
		width: 100%;
		height: auto;
		aspect-ratio: 36 / 25;
		border-radius: 0;
	}
	.words {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding: var(--space-3);
	}
	.words > * {
		text-wrap: balance;
	}
	.opened {
		margin-top: auto;
		padding-top: var(--space-1);
		font-weight: 600;
	}
	@media (min-width: 40rem) {
		ul {
			grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
			gap: var(--space-4);
		}
		.words {
			padding: var(--space-4);
		}
	}
</style>
