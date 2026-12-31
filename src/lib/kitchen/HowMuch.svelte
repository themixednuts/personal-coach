<script lang="ts">
	/**
	 * "How much of it did you eat?", for a dish nobody says the servings of. It goes inside the form
	 * that saves it: every answer is a button that sends the form, so it works without JavaScript.
	 * The server's side is `howMuch` in `kitchen-forms.ts`.
	 */
	import { shares, shareText } from '#lib/recipes.js';
	import { unfolded } from '#lib/ui/unfolded.js';

	let {
		usual = null,
		said = null,
		disabled = false
	}: {
		/** What they said the last times. */
		usual?: number | null;
		/** What they said of this one. */
		said?: number | null;
		disabled?: boolean;
	} = $props();

	const uid = $props.id();
	const same = (a: number | null, b: number) => a !== null && Math.abs(a - b) < 0.001;
	const offered = $derived([
		...(usual === null ? [] : [{ share: usual, text: shareText(usual), usual: true }]),
		...shares.filter(([share]) => !same(usual, share)).map(([share, text]) => ({ share, text, usual: false }))
	]);
	const other = $derived(said !== null && !offered.some(({ share }) => same(said, share)));
</script>

<div class="how-much" role="group" aria-labelledby="{uid}-h">
	<!-- Enter presses a form's first button, and that would be the first answer. -->
	<button class="pc-sr" tabindex="-1" aria-hidden="true">Save</button>
	<p id="{uid}-h">How much of it did you eat?</p>
	<div class="shares">
		{#each offered as { share, text, usual } (share)}
			<button name="share" value={share} aria-pressed={said === null ? undefined : same(said, share)} class:is-usual={usual} {disabled}>
				{text}{#if usual}<small>as the last times</small>{/if}
			</button>
		{/each}
	</div>
	<details {...unfolded(other)}>
		<summary>{other && said !== null ? shareText(said) : 'Another amount'}</summary>
		<div class="another">
			<span>I had</span>
			<input class="pc-num" name="had" inputmode="decimal" autocomplete="off" aria-label="Portions you had" defaultValue="1" />
			<span>of</span>
			<input class="pc-num" name="of" inputmode="decimal" autocomplete="off" aria-label="Portions it made" />
			<span>portions</span>
			<button class="pc-btn" {disabled}>Save</button>
		</div>
		<p class="pc-section-note">Had one portion? Then Coach remembers how many it makes.</p>
	</details>
</div>

<style>
	.how-much {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	p {
		margin: 0;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.pc-section-note {
		padding-inline: 0;
		font-weight: 400;
	}
	.shares {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 6px;
	}
	.shares button {
		min-height: 52px;
		padding: var(--space-1);
		border: 0;
		border-radius: var(--radius-md);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-size: 15px;
		line-height: 18px;
		font-weight: 700;
		text-align: center;
		cursor: pointer;
	}
	.shares button:hover {
		background: var(--surface-3);
	}
	.shares .is-usual {
		grid-column: 1 / -1;
	}
	.shares small {
		display: block;
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 500;
	}
	.shares [aria-pressed='true'],
	.shares [aria-pressed='true'] small {
		background: var(--ink);
		color: var(--surface);
	}
	@media (max-width: 22rem) {
		.shares {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
	summary {
		width: fit-content;
		min-height: var(--tap);
		align-content: center;
		color: var(--ink-2);
		font-size: 15px;
		cursor: pointer;
	}
	.another {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.another input {
		width: 56px;
		height: var(--tap);
		border: 1px solid var(--line-strong, var(--line));
		border-radius: var(--radius-sm);
		background: var(--surface);
		color: inherit;
		font: inherit;
		text-align: center;
	}
</style>
