<script lang="ts">
	import { ArrowDownToLine, ArrowLeftRight, BookOpen, ChevronDown, Link, Link2Off, SplitSquareHorizontal, Trash2 } from '@lucide/svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, sheetAbout } from '#lib/ui/sheet.svelte.js';
	import EditForm from './EditForm.svelte';
	import type { Workout } from './workout.svelte.js';

	/** The "…" of one exercise: its guide, sides, superset, swap or remove it. */
	let { w }: { w: Workout } = $props();
	const move = $derived(w.exercises.find((e) => e.exerciseId === (sheetAbout('exercise-actions') ?? w.data.selected)) ?? null);
	const done = $derived(move?.rows.filter((r) => r.done).length ?? 0);
	const grouped = $derived(move ? (w.blocks.find((block) => block.includes(move)) ?? [move]) : []);
	const others = $derived(w.exercises.filter((e) => !grouped.includes(e)));
</script>

<Sheet id="exercise-actions" title={move?.name ?? 'Exercise'}>
	{#if move}
		<ul class="pc-card is-flush pc-list actions">
			<li>
				<a class="pc-row" href="/train/exercises/{move.exerciseId}" onclick={(event) => w.openGuide(event, move)}>
					<span class="pc-row__lead"><BookOpen size={20} aria-hidden="true" /></span>
					<span class="pc-row__title">Exercise guide</span>
				</a>
			</li>
			{#if w.mounted}
				<li>
					<button type="button" class="pc-row" onclick={() => w.toggleSides(move)}>
						<span class="pc-row__lead"><SplitSquareHorizontal size={20} aria-hidden="true" /></span>
						<span class="pc-row__title">{w.splits(move) ? 'Log each side' : 'Log both sides together'}</span>
					</button>
				</li>
			{/if}
			{#if w.mounted && grouped.length > 1}
				<li>
					<button type="button" class="pc-row" onclick={() => {
							w.addWarmup(move);
							void closeSheet();
						}}>
						<span class="pc-row__lead" aria-hidden="true">W</span>
						<span class="pc-row__title">Add a warm-up set</span>
					</button>
				</li>
			{/if}
			{#if w.session.workout.canLower.includes(move.exerciseId)}
				{@const lowering = move.plan.version === 'lowering'}
				<li>
					<EditForm {w} op="lowering" fields={{ exerciseId: move.exerciseId, on: String(!lowering) }}>
						<button class="pc-row" disabled={w.busy}>
							<span class="pc-row__lead"><ArrowDownToLine size={20} aria-hidden="true" /></span>
							<span class="pc-row__body">
								<span class="pc-row__title">{lowering ? 'Whole ones again' : 'Only lower'}</span>
								{#if !lowering}<span class="pc-row__sub">For when you can't do a whole one yet</span>{/if}
							</span>
						</button>
					</EditForm>
				</li>
			{/if}
			{#if grouped.length > 1}
				<li>
					<EditForm {w} op="separate" fields={{ exerciseId: move.exerciseId }}>
						<button class="pc-row" disabled={w.busy}>
							<span class="pc-row__lead"><Link2Off size={20} aria-hidden="true" /></span>
							<span class="pc-row__title">Take out of the superset</span>
						</button>
					</EditForm>
				</li>
			{/if}
			{#if others.length && grouped.length < 4}
				<li>
					<details>
						<summary class="pc-row">
							<span class="pc-row__lead"><Link size={20} aria-hidden="true" /></span>
							<span class="pc-row__title">{grouped.length > 1 ? 'Add to the superset' : 'Superset with…'}</span>
							<ChevronDown class="pc-row__chev" size={18} aria-hidden="true" />
						</summary>
						{#each others as other (other.exerciseId)}
							<EditForm {w} op="superset" fields={{ exerciseIds: [...grouped, other].map((e) => e.exerciseId) }}>
								<button class="pc-row partner" disabled={w.busy}><span class="pc-row__title">{other.name}</span></button>
							</EditForm>
						{/each}
					</details>
				</li>
			{/if}
			{#if !done || move.rows.some((r) => !r.done)}
				<li>
					<a
						class="pc-row"
						href="{w.url}&picker={move.exerciseId}#exercise-picker"
						data-about={move.exerciseId}
					>
						<span class="pc-row__lead"><ArrowLeftRight size={20} aria-hidden="true" /></span>
						<span class="pc-row__title">{done ? 'Swap for the sets left' : 'Swap exercise'}</span>
					</a>
				</li>
				<li>
					<EditForm {w} op="remove" fields={{ exerciseId: move.exerciseId }}>
						<button class="pc-row danger" disabled={w.busy}>
							<span class="pc-row__lead"><Trash2 size={20} aria-hidden="true" /></span>
							<span class="pc-row__title">{done ? 'Skip the sets left' : 'Remove exercise'}</span>
						</button>
					</EditForm>
				</li>
			{/if}
		</ul>
		{#if done}<p class="pc-section-note">The {done === 1 ? 'set' : `${done} sets`} you logged {done === 1 ? 'stays' : 'stay'} in this workout.</p>{/if}
	{/if}
</Sheet>

<style>
	.danger {
		color: var(--danger);
	}
	summary {
		list-style: none;
		cursor: pointer;
	}
	summary::-webkit-details-marker {
		display: none;
	}
	summary :global(.pc-row__chev) {
		margin-left: auto;
	}
	details[open] > summary :global(.pc-row__chev) {
		rotate: 180deg;
	}
	.partner {
		padding-left: 56px;
	}
	.pc-row:disabled {
		opacity: 0.45;
		cursor: default;
	}
</style>
