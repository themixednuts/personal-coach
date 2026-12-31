<script lang="ts">
	import { Minus, Play, Plus, Timer } from '@lucide/svelte';
	import { restLabel } from '#lib/fitness/labels.js';
	import ClockForm from './ClockForm.svelte';
	import { momentText, pauseReason, timer } from './live.js';
	import type { Workout } from './workout.svelte.js';

	/**
	 * What to do now, always in the same place: log the set or the round, be ready after the rest,
	 * or go on after a pause.
	 */
	let { w }: { w: Workout } = $props();
	const rest = $derived(w.stand.rest);
	const pause = $derived(w.stand.pause);
	const over = $derived(!!rest && rest.passed >= rest.seconds);
	/** The suggested length has its mark two thirds along, until the rest is longer than that. */
	const whole = $derived(rest ? Math.max(rest.seconds * 1.5, rest.passed) : 1);
	const share = (seconds: number) => `${(100 * seconds) / whole}%`;
	const STEP = 15;

	/** Probably over: its real end comes first. */
	const endedAt = $derived(pause?.left ? w.lastSetAt : null);
	const logForm = $derived((w.block?.length ?? 0) > 1 ? 'round-form' : `set-${w.toLog[0]?.row.id}`);
	const next = $derived(w.blocks[w.nextBlock]);
	const nextNames = $derived(next?.map((move) => move.name).join(' + '));
	const upNext = $derived(w.toLog.length ? w.nextName : nextNames);
</script>

<div class="dock" role="group" aria-label="Now">
	{#if w.running && pause}
		<div>
			<p class="lead">Paused at {momentText(pause.at, w.now)}</p>
			<p class="pc-callout">{pauseReason(pause)}</p>
		</div>
		<div class="buttons">
			{#if endedAt}
				<form method="POST" action="?/finish&session={w.session.id}" onsubmit={(event) => w.change(event, 'finish')}>
					<input type="hidden" name="workoutSessionId" value={w.session.id} />
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={w.busy}>Finish as of {momentText(endedAt, w.now)}</button>
				</form>
			{/if}
			<ClockForm {w} change="goOn">
				<button class="pc-btn pc-btn--lg" class:pc-btn--primary={!endedAt}><Play size={18} aria-hidden="true" />Go on</button>
			</ClockForm>
		</div>
	{:else if w.running && rest}
		<div class="rest">
			<div>
				<p class="time"><span class="pc-sr">Rest</span><span class="pc-num" role="timer">{timer(rest.passed)}</span></p>
				<p class="pc-footnote">{over ? `Past the suggested ${restLabel(rest.seconds)}` : `Rest about ${restLabel(rest.seconds)}`}</p>
			</div>
			<ClockForm {w} change="length">
				<div class="length">
					<button class="pc-iconbtn is-filled" name="seconds" value={Math.max(15, rest.seconds - STEP)} disabled={rest.seconds <= 15} aria-label="Rest {STEP} seconds less"><Minus size={18} aria-hidden="true" /></button>
					<button class="pc-iconbtn is-filled" name="seconds" value={Math.min(600, rest.seconds + STEP)} disabled={rest.seconds >= 600} aria-label="Rest {STEP} seconds more"><Plus size={18} aria-hidden="true" /></button>
				</div>
			</ClockForm>
		</div>
		<div class="track" class:over aria-hidden="true">
			<i style:width={share(rest.passed)}></i><b style:left={share(rest.seconds)}></b>
		</div>
		<p class="pc-sr" role="status">{over ? 'The suggested rest is over.' : ''}</p>
		<ClockForm {w} change="ready">
			<button class="pc-btn pc-btn--lg pc-btn--primary ready" id="next-step">
				<span>Ready{#if upNext}<small>{upNext}</small>{/if}</span>
			</button>
		</ClockForm>
	{:else if w.toLog.length}
		<div class="buttons side">
			{#if w.running}
				<ClockForm {w} change="rest">
					<button class="pc-btn pc-btn--lg start" aria-label="Start a rest"><Timer size={20} aria-hidden="true" />Rest</button>
				</ClockForm>
			{/if}
			<button class="pc-btn pc-btn--lg pc-btn--primary" form={logForm} disabled={w.toLog.some(({ row }) => row.saving)}>Log {w.nextName}</button>
		</div>
	{:else if next}
		<a class="pc-btn pc-btn--lg pc-btn--primary next" id="next-step" href="{w.url}&ex={encodeURIComponent(next[0].exerciseId)}" onclick={(event) => w.pick(event, w.nextBlock)}
			><span>Next: {nextNames}</span></a
		>
	{:else}
		<a class="pc-btn pc-btn--lg pc-btn--primary" id="next-step" href="#finish-workout">Finish workout</a>
	{/if}
</div>

<style>
	.dock {
		position: sticky;
		bottom: 0;
		z-index: 4;
		display: grid;
		gap: var(--space-3);
		margin: auto calc(var(--space-4) * -1) 0;
		padding: var(--space-3) var(--space-4) max(env(safe-area-inset-bottom, 0px), var(--space-4));
		border-radius: var(--radius-lg) var(--radius-lg) 0 0;
		background: var(--surface);
		box-shadow: var(--shadow-bar);
	}
	.dock :global(.pc-btn--lg) {
		min-width: 0;
	}
	.lead {
		margin: 0;
		font-size: 17px;
		line-height: 24px;
		font-weight: 700;
	}
	.buttons {
		display: grid;
		gap: var(--space-2);
	}
	.buttons.side {
		display: flex;
	}
	/* On the bar's own white, a white button has no edge. */
	.dock .pc-btn:not(:global(.pc-btn--primary)) {
		background: var(--surface-2);
		box-shadow: none;
	}
	.start {
		width: auto;
		flex: none;
	}
	.rest {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.time {
		margin: 0;
		font-size: 34px;
		line-height: 38px;
		font-weight: 700;
	}
	.length {
		display: flex;
		gap: var(--space-2);
	}
	.track {
		position: relative;
		height: 6px;
		margin-block: 2px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	.track i {
		display: block;
		height: 100%;
		border-radius: var(--radius-full);
		background: var(--ink-2);
	}
	.track.over i {
		background: var(--done);
	}
	/* The suggested length: a mark the bar passes. */
	.track b {
		position: absolute;
		top: -4px;
		width: 3px;
		height: 14px;
		margin-left: -1.5px;
		border-radius: 2px;
		background: var(--ink);
		box-shadow: 0 0 0 2px var(--surface);
	}
	.ready {
		height: 60px;
	}
	:is(.next, .ready) span {
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.ready > span {
		text-align: center;
	}
	.ready small {
		display: block;
		overflow: hidden;
		font-size: 13px;
		line-height: 16px;
		font-weight: 600;
		text-overflow: ellipsis;
	}
	.ready small::first-letter {
		text-transform: capitalize;
	}
	/* A phone on its side: the rest beside its button. */
	@media (max-height: 32rem) {
		.dock:has(.rest) {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			align-items: center;
		}
		.track {
			display: none;
		}
	}
	@media (min-width: 48rem) {
		.dock {
			width: min(40rem, 100%);
			margin-inline: 0;
			margin-bottom: var(--space-4);
			bottom: var(--space-4);
			padding: var(--space-4);
			border-radius: var(--radius-lg);
			box-shadow: var(--shadow-float);
		}
	}
</style>
