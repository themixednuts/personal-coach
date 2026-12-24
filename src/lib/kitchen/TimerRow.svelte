<script lang="ts">
	/**
	 * The timers: in cook mode's bar, and in a lesson's while one is open. One that is up rings, and
	 * takes the whole width with buttons a wet thumb can hit, until it is stopped.
	 */
	import { BellRing, VolumeX, X } from '@lucide/svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { Alarm } from './alarm.svelte.js';
	import { clock, type CookTimers } from './timers.svelte.js';

	let { timers, alarm, note = false, onstop }: { timers: CookTimers; alarm: Alarm; note?: boolean; onstop?: () => void } = $props();
	const running = $derived(timers.all.filter((t) => t.left));
	function stop(id: string, name: string) {
		const back = timers.stop(id);
		onstop?.();
		showToast(`${name} timer stopped.`, { label: 'Undo', run: back });
	}
</script>

{#if timers.all.length}
	<ul class="timers" aria-label="Timers">
		{#each timers.up as t (t.id)}
			<li class="up">
				<BellRing size={22} aria-hidden="true" />
				<span class="name"><b>{t.name}</b><span class="pc-num">{t.over < 5 ? 'Time’s up' : `Up ${clock(t.over)} ago`}</span></span>
				<button type="button" class="more" aria-label="One more minute for {t.name}" onclick={() => timers.extend(t.id, 60)}>+1 min</button>
				<button
					type="button"
					class="stop"
					aria-label="Stop {t.name} timer"
					onclick={() => {
						timers.stop(t.id);
						onstop?.();
					}}>Stop</button
				>
			</li>
		{/each}
		{#if running.length}
			<li class="running">
				<ul>
					{#each running as t (t.id)}
						<li>
							<span class="name">{t.name}</span>
							<span class="pc-num" role="timer" aria-label={t.name}>{clock(t.left)}</span>
							<button type="button" class="pc-iconbtn" aria-label="Stop {t.name} timer" onclick={() => stop(t.id, t.name)}><X size={18} aria-hidden="true" /></button>
						</li>
					{/each}
				</ul>
			</li>
		{/if}
	</ul>
	{#if alarm.blocked}
		<button type="button" class="sound" onclick={alarm.allow}><VolumeX size={18} aria-hidden="true" />Tap to turn the timer sound on</button>
	{:else if note && !timers.up.length}
		<p class="note">Rings until you stop it. A locked phone or a sleeping tab stays silent until you’re back here.</p>
	{/if}
{/if}
<p class="pc-sr" role="status">{timers.up.map((t) => `${t.name}: time’s up.`).join(' ')}</p>

<style>
	.timers {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.running ul {
		display: flex;
		gap: var(--space-2);
		overflow-x: auto;
		scrollbar-width: none;
	}
	.running li {
		flex: none;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding-left: var(--space-4);
		border-radius: var(--radius-full);
		background: var(--ink);
		color: var(--surface);
		font-size: 14px;
		font-weight: 600;
		white-space: nowrap;
	}
	.running .pc-num {
		font-size: 18px;
		font-weight: 700;
	}
	.pc-iconbtn {
		color: inherit;
	}
	.up {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 72px;
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
		border-radius: var(--radius-lg);
		background: var(--accent);
		color: var(--on-accent);
	}
	.up > :global(svg) {
		flex: none;
	}
	.up .name {
		flex: 1;
		display: grid;
		min-width: 0;
		font-size: 14px;
		line-height: 18px;
	}
	.up .name > * {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.up b {
		font-size: 17px;
		line-height: 22px;
	}
	.up button {
		flex: none;
		height: 56px;
		padding: 0 var(--space-3);
		border: 2px solid currentColor;
		border-radius: var(--radius-md);
		background: none;
		color: inherit;
		font: inherit;
		font-weight: 700;
		cursor: pointer;
	}
	.up .stop {
		padding: 0 var(--space-5);
		border-color: transparent;
		background: var(--on-accent);
		color: var(--accent);
		font-size: 17px;
	}
	.sound {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-2);
		width: 100%;
		min-height: var(--tap);
		margin-top: var(--space-2);
		border: 0;
		border-radius: var(--radius-md);
		background: var(--accent-tint);
		color: var(--ink);
		font: inherit;
		font-size: 14px;
		font-weight: 600;
		cursor: pointer;
	}
	.note {
		margin-top: 6px;
		color: var(--ink-2);
		font-size: 12px;
		line-height: 16px;
	}
</style>
