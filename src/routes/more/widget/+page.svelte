<script lang="ts">
	/**
	 * Settings > iPhone widget: hands the script to the free app Scriptable, says where to tap next,
	 * and says when the widget has asked for the first time.
	 *
	 * The file holds a key, a secret coach-server sends once. It stays in this component and goes only
	 * to the share sheet or the clipboard the owner asked for.
	 */
	import { Check, LayoutGrid } from '@lucide/svelte';
	import { clockTime, dayTime, isoDay } from '#lib/dates.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { copySoon } from '#lib/ui/copy.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { unfolded } from '#lib/ui/unfolded.js';
	import Drawing from '#lib/widget/Drawing.svelte';
	import { scriptName } from '#lib/widget/name.js';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const path = '/more/widget/script';

	const lastRead = $derived(
		data.keys?.reduce<string | null>((last, { lastUsedAt: at }) => (at && (!last || at > last) ? at : last), null) ?? null
	);
	const waiting = $derived(!lastRead && !!data.keys?.length);
	const reachable = $derived(data.origin.startsWith('https://'));

	// The owner comes back from Scriptable to see whether it worked.
	$effect(() => {
		const check = () => {
			if (document.visibilityState === 'visible') void refreshQuietly('coach:widget');
		};
		const poll = waiting ? setInterval(check, 4000) : undefined;
		document.addEventListener('visibilitychange', check);
		return () => {
			clearInterval(poll);
			document.removeEventListener('visibilitychange', check);
		};
	});

	let file = $state.raw<File | null>(null);
	let busy = $state(false);
	let again = $state(false);
	let said = $state('');
	let failure = $state('');

	const named = (text: string) => new File([text], `${scriptName}.scriptable`, { type: 'application/octet-stream' });
	const canShare = () => !!navigator.canShare?.({ files: [named('{}')] });

	/** One file for this visit: every new one has another key in it. */
	async function make() {
		if (file) return file;
		const response = await fetch(path, { method: 'POST' }).catch(() => null);
		if (!response) throw new Error("Couldn't reach the server. Try again.");
		if (!response.ok) throw new Error(await response.text());
		return (file = named(await response.text()));
	}

	async function send(event: SubmitEvent) {
		// Without a share sheet for it the form saves the file.
		if (!canShare()) return;
		event.preventDefault();
		busy = true;
		failure = said = '';
		try {
			const ready = await make();
			await navigator.share({ files: [ready] });
			said = 'Handed over. Now turn it into a widget.';
			again = false;
		} catch (error) {
			const { name, message } = error as Error;
			// Making it took too long for iOS to still count the tap, so it takes another.
			if (name === 'NotAllowedError') again = true;
			else if (name !== 'AbortError') failure = message;
		}
		busy = false;
		await refreshQuietly('coach:widget');
	}

	async function copy() {
		busy = true;
		failure = said = '';
		const made = make();
		const script = made.then(async (ready) => String(JSON.parse(await ready.text()).script));
		const copied = await copySoon(script);
		try {
			await made;
			if (copied) said = 'Copied. Paste it in Scriptable.';
			else failure = "This browser didn't copy it. Use Send to Scriptable instead.";
		} catch (error) {
			failure = (error as Error).message;
		}
		busy = false;
		await refreshQuietly('coach:widget');
	}
</script>

<svelte:head><title>iPhone widget · Settings</title></svelte:head>

<div class="page narrow">
	<PageHeader title="iPhone widget" back={{ href: '/more', label: 'Settings' }} />

	<section class="pc-card state" aria-label="Status" role="status">
		<span class="lead" class:ok={lastRead}>
			{#if lastRead}<Check size={20} strokeWidth={2.5} aria-hidden="true" />{:else}<LayoutGrid size={20} aria-hidden="true" />{/if}
		</span>
		<div>
			{#if !data.keys}
				<p class="pc-headline">Can't tell if it's connected</p>
				<p class="pc-callout">Your coach server didn't answer. <a href="/more/widget" data-sveltekit-reload>Try again</a></p>
			{:else if lastRead}
				<p class="pc-headline">Connected</p>
				<p class="pc-callout">Last read {isoDay(lastRead) === isoDay(Date.now()) ? clockTime(lastRead) : dayTime(lastRead)}. iOS decides when it reads again.</p>
			{:else if waiting}
				<p class="pc-headline">Waiting for the widget</p>
				<p class="pc-callout">This says “Connected” as soon as it has read something.</p>
			{:else}
				<p class="pc-headline">Your day without opening Coach</p>
				<p class="pc-callout">Your workout, protein and energy so far, and what's next today. On the Home Screen and the Lock Screen.</p>
			{/if}
		</div>
	</section>

	<section aria-labelledby="setup-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="setup-h">Set up</h2></div>
		<div class="pc-card">
			{#if !reachable}
				<p class="pc-callout computer">Open this page on your iPhone. The address this browser uses only works on this computer.</p>
			{/if}
			<details {...unfolded(!lastRead)}>
				<summary><span class="pc-headline">{lastRead ? 'The steps again' : 'On your iPhone, once'}</span></summary>
				<ol class="steps">
					<li>
						<h3>Get the free app Scriptable</h3>
						<a class="pc-btn pc-btn--lg" href="https://apps.apple.com/app/id1405459188" target="_blank" rel="noreferrer">Scriptable in the App Store</a>
						<p class="aside">It draws the widget on your iPhone. It has no account, and nothing goes through its maker.</p>
					</li>
					<li>
						<h3>Send it the widget</h3>
						<form method="POST" action={path} onsubmit={send}>
							<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={busy}>{again ? 'Ready. Tap to send' : 'Send to Scriptable'}</button>
						</form>
						{#if said}<p class="said" role="status"><Check size={16} strokeWidth={2.5} aria-hidden="true" />{said}</p>{/if}
						{#if failure}<p class="pc-error" role="alert">{failure}</p>{/if}
						<Drawing of="share" />
						<p>Tap <b>Scriptable</b>, then <b>Add to My Scripts</b> and <b>Done</b>.</p>
						<noscript><p>This saves a file. Open it from the Files app with Scriptable.</p></noscript>
						<details>
							<summary>Scriptable isn't in the list?</summary>
							<p>Swipe the row of apps to the left and tap <b>More</b>. Or copy the script: in Scriptable tap <b>+</b>, paste, and tap <b>Done</b>.</p>
							<button type="button" class="pc-btn copy" disabled={busy} onclick={copy}>Copy the script</button>
						</details>
					</li>
					<li>
						<h3>Turn Scriptable's icon into a widget</h3>
						<Drawing of="sizes" />
						<p>Hold the <b>Scriptable</b> icon on the Home Screen. At the bottom of the menu, tap the size you want.</p>
						<p class="aside">The widget takes the icon's place. The app stays in your App Library.</p>
						<details>
							<summary>No Scriptable icon there?</summary>
							<p>Hold an empty spot on the Home Screen and tap <b>Edit</b>, then <b>Add Widget</b>. Search for <b>Scriptable</b> and pick a size.</p>
						</details>
					</li>
					<li>
						<h3>Choose {scriptName}</h3>
						<Drawing of="choose" />
						<p>Hold the new widget and tap <b>Edit Widget</b>. Tap <b>Script</b>, then <b>{scriptName}</b>. Leave the rest as it is. This page then says “Connected”.</p>
					</li>
					<li>
						<h3>And on the Lock Screen, if you like</h3>
						<Drawing of="lock" />
						<p>
							Hold the Lock Screen and tap <b>Customize</b>, then <b>Add Widgets</b> under the clock. Tap <b>Scriptable</b> and a shape. Tap the new
							widget and choose <b>{scriptName}</b> as its script.
						</p>
					</li>
				</ol>
			</details>
		</div>
	</section>

	<section aria-labelledby="know-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="know-h">Good to know</h2></div>
		<ul class="pc-card know">
			<li>It always says from when it is. While your PC or Tailscale is off, it keeps what it had.</li>
			<li>iOS draws it again every 15 minutes or so, sometimes later. For a running workout, use the <a href="/more/devices#live-timer">live timer</a>.</li>
			<li>A tap opens Coach in your browser.</li>
			<li>It can read this and nothing else, and change nothing. On the Lock Screen, anyone who sees your iPhone can read it. Bills never show their amount.</li>
			<li>{#if data.keys?.length}To stop it, remove <b>Widget</b> in <a href="/more/devices">Devices</a>.{:else}You can stop it at any time in <a href="/more/devices">Devices</a>.{/if}</li>
		</ul>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.state {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 76px;
	}
	.lead {
		display: grid;
		place-items: center;
		flex: none;
		width: 40px;
		height: 40px;
		border-radius: var(--radius-full);
		background: var(--surface-2);
		color: var(--ink-2);
	}
	.lead.ok {
		background: var(--positive-tint);
		color: var(--positive);
	}
	.computer {
		padding-bottom: var(--space-3);
	}
	summary {
		min-height: var(--tap);
		align-content: center;
		cursor: pointer;
	}
	summary .pc-headline {
		margin-left: var(--space-1);
	}
	.steps {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
		margin-top: var(--space-3);
		padding: 0;
		list-style: none;
		counter-reset: step;
	}
	.steps > li {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		padding-left: 40px;
		counter-increment: step;
		font-size: 15px;
		line-height: 22px;
	}
	.steps > li::before {
		content: counter(step);
		position: absolute;
		top: 0;
		left: 0;
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border-radius: var(--radius-full);
		background: var(--surface-2);
		font-size: 14px;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	h3 {
		font-size: 16px;
		line-height: 28px;
		font-weight: 700;
	}
	.steps .pc-btn {
		justify-self: start;
		max-width: 100%;
	}
	.steps details {
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.copy {
		margin-top: var(--space-3);
	}
	.said {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--positive);
		font-weight: 600;
	}
	.said :global(svg) {
		flex: none;
	}
	.aside {
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.know {
		display: grid;
		gap: var(--space-2);
		padding-left: calc(var(--space-4) + var(--space-5));
		list-style: disc;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
</style>
