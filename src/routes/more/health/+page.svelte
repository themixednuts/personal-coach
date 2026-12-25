<script lang="ts">
	/**
	 * Settings > Apple Health: what an iPhone last sent, and the steps to set it up with the App Store
	 * app Actually Free Health Data. The app can't be set up by a link, a code or a file (1.0.0), so
	 * the address and the key are copied over. Its labels are quoted from its source.
	 *
	 * The key is a secret that coach-server sends once: it stays in this component, out of the URL,
	 * the title and every tool. Creating it copies it at once, because iOS may drop this page while
	 * the owner is in the other app.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { Activity, Check, ChevronRight, Dumbbell, Flame, Footprints, Heart, HeartPulse, Moon, Scale, Timer, Workflow } from '@lucide/svelte';
	import { tick, untrack } from 'svelte';
	import { dayTime, fullDate } from '#lib/dates.js';
	import { lastUsed } from '#lib/devices.js';
	import { healthKinds, inWords, latestProblem, type HealthKind } from '#lib/health.js';
	import HealthNotices from '#lib/health/HealthNotices.svelte';
	import ImportAddress from '#lib/health/ImportAddress.svelte';
	import { ago } from '#lib/money/labels.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { copySoon } from '#lib/ui/copy.js';
	import CopyText from '#lib/ui/CopyText.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { unfolded } from '#lib/ui/unfolded.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();

	/** Each kind's icon, and where Coach shows it: Health, when nothing else is said. */
	const looks: Record<HealthKind, { icon: typeof Scale; where?: string; use: string }> = {
		weight: { icon: Scale, where: '/train/body', use: 'Your weight trend in Body, and how close you are to a target weight.' },
		workout: { icon: Dumbbell, where: '/train/history', use: 'Your training history. One you also logged in Train counts once. After an hour of running or riding, Train asks if you want a lighter leg day.' },
		sleep_analysis: { icon: Moon, use: 'How long you slept each night, with stages when your watch tells them apart. After three nights far below your usual, Train asks if you want to do less.' },
		heart_rate: { icon: Heart, use: 'The lowest, average and highest of each day. It also tells which device you wore, so steps count once.' },
		resting_heart_rate: { icon: HeartPulse, use: 'Each day beside your own usual range.' },
		heart_rate_variability: { icon: Activity, use: 'Each day beside your own usual range.' },
		step_count: { icon: Footprints, use: 'Your total for each day.' },
		active_energy: { icon: Flame, use: 'What you burned by moving, each day.' },
		apple_exercise_time: { icon: Timer, use: 'Your exercise minutes for each day.' }
	};
	const names = (kinds: readonly HealthKind[]) => inWords(kinds.map((kind) => healthKinds[kind]));
	const here = $derived(data.mail?.received ?? []);
	const absent = $derived((Object.keys(healthKinds) as HealthKind[]).filter((kind) => !here.some((r) => r.kind === kind)));
	const again = $derived(here.filter((r) => r.sendAgain).map((r) => r.kind));
	const later = $derived(data.mail?.later.map(({ kind }) => kind) ?? []);
	const arrived = $derived(!!data.mail?.received.length);
	/** The test, until something real arrives after it. */
	const test = $derived.by(() => {
		const at = data.mail?.test?.receivedAt;
		return at && !data.mail?.received.some((r) => r.receivedAt > at) ? at : null;
	});

	// The owner comes back from the app to see whether it worked, or has this page open on the PC.
	$effect(() => {
		const check = () => {
			if (document.visibilityState === 'visible') void refreshQuietly('coach:health');
		};
		const poll = arrived ? undefined : setInterval(check, 5000);
		document.addEventListener('visibilitychange', check);
		return () => {
			clearInterval(poll);
			document.removeEventListener('visibilitychange', check);
		};
	});

	let key = $state<string | null>(untrack(() => form?.key ?? null));
	let copied = $state(false);
	let busy = $state(false);
	let failure = $state<string | null>(untrack(() => form?.message ?? null));
	let keyHeading = $state<HTMLElement>();
	const createKey: SubmitFunction = () => {
		busy = true;
		failure = null;
		const made = Promise.withResolvers<string>();
		const copying = copySoon(made.promise);
		return async ({ result }) => {
			busy = false;
			if (result.type !== 'success') {
				made.reject();
				const said = result.type === 'failure' ? result.data?.message : null;
				failure = typeof said === 'string' ? said : "Couldn't reach the server. Try again.";
				return;
			}
			key = String(result.data?.key);
			made.resolve(`Bearer ${key}`);
			copied = await copying;
			await refreshQuietly('coach:health');
			await tick();
			keyHeading?.focus();
		};
	};
</script>

<svelte:head><title>Apple Health · Settings</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Apple Health" back={{ href: '/more', label: 'Settings' }} />
	<p class="pc-sr" role="status">{test ? 'Test received.' : ''}</p>

	{#if again.length}
		<section aria-labelledby="again-h">
			<div class="pc-card stack">
				<h2 class="pc-headline" id="again-h">Send your older data once more</h2>
				<p class="pc-callout">
					Coach didn't keep {names(again)} before its last update. All of it is still in Apple Health.
				</p>
				<ol class="again">
					<li>In Actually Free Health Data, tap <b>Destinations</b>, then <b>Webhook</b>.</li>
					<li>To go back further, change <b>Send history from</b> to an earlier day.</li>
					<li>Tap <b>Send everything again</b>, then <b>Send again</b>. Keep the app open and the iPhone unlocked.</li>
					<li>When it stops, open <b>Sync</b> and tap <b>Sync now</b>. A long history comes in parts, so repeat this until it says “Up to date” or sends only a few records.</li>
				</ol>
				<p class="pc-callout">Nothing shows twice. This message goes away once older data of each kind starts to arrive.</p>
			</div>
		</section>
	{/if}

	{#if data.mail}<HealthNotices mail={data.mail} now={data.now} />{/if}

	<section aria-labelledby="arrived-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="arrived-h">What arrived</h2></div>
		{#if data.mail}
			<ul class="pc-card is-flush pc-list">
				{#if test}
					<li class="pc-row top">
						<span class="pc-row__lead ok"><Check size={20} strokeWidth={2.5} aria-hidden="true" /></span>
						<span class="pc-row__body">
							<span class="pc-row__title">Test received</span>
							<span class="pc-row__sub">{ago(test, data.now)}, {dayTime(test)}</span>
							<span class="pc-row__meta">The address and the key work.{arrived ? '' : ' Now tap Save in the app.'}</span>
						</span>
					</li>
				{/if}
				{#each here as last (last.kind)}
					{@const { icon: Icon, where = '/train/health' } = looks[last.kind]}
					{@const problem = latestProblem(last, data.now)}
					<li>
						<a class="pc-row top" href={where}>
							<span class="pc-row__lead"><Icon size={20} aria-hidden="true" /></span>
							<span class="pc-row__body">
								<span class="pc-row__title">{healthKinds[last.kind]}</span>
								<span class="pc-row__sub">Last received {ago(last.receivedAt, data.now)}, {dayTime(last.receivedAt)}</span>
								<span class="pc-row__meta">
									{last.oldestAt && last.newestAt ? `From ${fullDate(last.oldestAt)}, newest ${dayTime(last.newestAt)}` : 'None of it is here now'}
								</span>
								{#if problem}<span class="pc-error">{dayTime(problem.at)}: {problem.text}</span>{/if}
							</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</a>
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__body"><span class="pc-row__sub">Nothing received yet</span></span></li>
				{/each}
			</ul>
			{#if here.length && absent.length}
				<p class="pc-section-note">Nothing received yet: {names(absent)}.</p>
			{/if}
			{#if later.length}
				<p class="pc-section-note">
					The app also sent something new to Coach: {later.join(', ')}. It's kept, without any places in it, until an update of Coach can use it.
				</p>
			{/if}
		{:else}
			<div class="pc-card">
				<p class="pc-callout">Your coach server didn't answer, so what arrived is unknown. <a href="/more/health" data-sveltekit-reload>Try again</a></p>
			</div>
		{/if}
	</section>

	<section aria-labelledby="setup-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="setup-h">Set up</h2></div>
		<div class="pc-card stack">
			<details id="steps" {...unfolded(!arrived || !!form)}>
				<summary><span class="pc-headline">{arrived ? 'The steps again' : 'On your iPhone, about 5 minutes'}</span></summary>
				<ol class="steps">
					<li>
						<h3>Get the free app</h3>
						<a class="pc-btn pc-btn--lg" class:pc-btn--primary={!arrived && !key} href="https://apps.apple.com/app/id6847408042" target="_blank" rel="noreferrer">Actually Free Health Data</a>
						<p>Open it and tap <b>Get started</b>.</p>
						<p class="aside">It's by Elijah Murray and has no account. In its published code, your data goes only to the address you paste below.</p>
					</li>
					<li>
						<h3>Pick your data</h3>
						<p>Leave every type on. Leave <b>Include GPS routes</b> off: Coach never keeps those.</p>
						<p>Tap <b>Allow Health access</b>, then turn on everything iOS lists and allow it.</p>
					</li>
					<li>
						<h3>Paste the address</h3>
						<ImportAddress served={data.origin} />
						<p>In the app, tap <b>Destinations</b>, then <b>Webhook</b>. Paste it under <b>URL</b>.</p>
					</li>
					<li id="key">
						<h3 tabindex="-1" bind:this={keyHeading}>{copied ? 'Key copied. Paste it now' : 'Paste the key'}</h3>
						{#if key}
							<CopyText label="key" text="Bearer {key}" secret />
							<p>In the app, under <b>Headers</b>, tap the box that says <b>Bearer</b> and paste.</p>
							<p class="aside">The key is shown only now. If you lose it, create another one here.</p>
						{:else}
							<form method="POST" action="?/key#key" use:enhance={createKey}>
								<button class="pc-btn pc-btn--lg" disabled={busy}>Create and copy {data.keys?.length ? 'another' : 'the key'}</button>
							</form>
							{#if data.keys?.length}
								<p class="aside">
									You have {data.keys.length === 1 ? 'a key' : `${data.keys.length} keys`}. {data.keys.map((k) => lastUsed(k, data.now)).join('. ')}. You need
									another only if you lost it. <a href="/more/devices">Remove a key</a>
								</p>
							{/if}
							<p>In the app, under <b>Headers</b>, tap the box that says <b>Bearer</b> and paste.</p>
						{/if}
						{#if failure}<p class="pc-error" role="alert">{failure}</p>{/if}
					</li>
					<li>
						<h3>Test it</h3>
						<p>Tap <b>Send test</b>. The app shows <b>HTTP 200</b> in green, and this page says “Test received”.</p>
					</li>
					<li>
						<h3>Save</h3>
						<p>
							<b>Send history from</b> starts 30 days back. Pick an earlier day if you want more, then tap <b>Save</b> at the top. Your data
							starts to arrive. Years of it take a while, so keep the app open.
						</p>
					</li>
				</ol>
			</details>

			<details id="trouble">
				<summary><span class="pc-headline">If something goes wrong</span></summary>
				<dl class="trouble">
					<div>
						<dt>It can't connect, times out, or shows HTTP 502</dt>
						<dd>Check that Tailscale is on, and that the PC running Personal Coach is awake. The app tries again by itself and skips nothing.</dd>
					</div>
					<div>
						<dt>HTTP 401</dt>
						<dd>The key was removed or not pasted whole. Create another one above, clear the box in the app and paste it in.</dd>
					</div>
					<div>
						<dt>HTTP 413</dt>
						<dd>GPS routes make it too big. In the app, tap About, then Data types, and turn off Include GPS routes.</dd>
					</div>
					<div>
						<dt>“Up to date”, but nothing arrives here</dt>
						<dd>
							The app may not be allowed to read Apple Health. On the iPhone, open Settings, Health, Data Access &amp; Devices, Actually Free Health
							Data, and turn on what's listed.
						</dd>
					</div>
					<div>
						<dt>“Health data is locked while the phone is locked”</dt>
						<dd>That's normal. It's sent after you unlock the iPhone.</dd>
					</div>
				</dl>
			</details>
		</div>
	</section>

	<section aria-labelledby="use-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="use-h">What Coach does with it</h2></div>
		<div class="pc-card stack">
			<dl class="trouble">
				{#each Object.entries(looks) as [kind, { use }] (kind)}
					<div><dt>{healthKinds[kind as HealthKind]}</dt><dd>{use}</dd></div>
				{/each}
			</dl>
			<p class="aside">
				All of it is in <a href="/train/health">Health</a> and on the page <a href="/train/health/doctor">for a doctor's visit</a>. Train only
				ever asks: your workout stays the same unless you say yes. Heart rate and its variability change nothing in it, and your food plans don't use
				any of it yet. Coach makes no health score and no diagnosis from it, and sends it nowhere.
			</p>
		</div>
	</section>

	<section aria-labelledby="know-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="know-h">Good to know</h2></div>
		<ul class="pc-card know">
			<li>New data comes by itself when iOS lets the app run, and Tailscale has to be on. To send it right away, open the app.</li>
			<li>What you delete in Apple Health goes away here too. What you log in Coach yourself never does.</li>
			<li>A weight or workout you remove here stays removed. Apple Health keeps its own copy.</li>
			<li>A workout you also logged in Train shows with that session and counts once.</li>
			<li>Coach keeps every type the app sends, but never GPS routes.</li>
		</ul>
	</section>

	<section aria-labelledby="other-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="other-h">Another way</h2></div>
		<div class="pc-card is-flush">
			<a class="pc-row" href="/more/health/shortcuts">
				<span class="pc-row__lead"><Workflow size={20} aria-hidden="true" /></span>
				<span class="pc-row__body">
					<span class="pc-row__title">Apple's Shortcuts app</span>
					<span class="pc-row__sub">For weight without another app. You build it by hand.</span>
				</span>
				<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
			</a>
		</div>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	section + section {
		margin-top: var(--space-6);
	}
	.stack {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.top {
		align-items: flex-start;
	}
	.ok {
		color: var(--positive);
	}
	.pc-row .pc-error {
		display: block;
		margin-top: var(--space-1);
		overflow-wrap: anywhere;
	}
	details + details {
		padding-top: var(--space-3);
		border-top: 1px solid var(--hairline);
	}
	summary {
		min-height: var(--tap);
		align-content: center;
		cursor: pointer;
	}
	summary .pc-headline {
		margin-left: var(--space-1);
	}
	details > :global(* + *) {
		margin-top: var(--space-3);
	}

	/* Each step: its number beside what to do. */
	.steps {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-5);
		padding: 0;
		list-style: none;
		counter-reset: step;
	}
	.steps li {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		padding-left: 40px;
		counter-increment: step;
		font-size: 15px;
		line-height: 22px;
	}
	.steps li::before {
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
	.steps h3 {
		font-size: 16px;
		line-height: 28px;
		font-weight: 700;
	}
	.steps h3:focus {
		outline: none;
	}
	.steps .pc-btn {
		justify-self: start;
		max-width: 100%;
	}
	.aside {
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.trouble {
		display: grid;
		gap: var(--space-3);
		margin-bottom: 0;
	}
	.trouble dt {
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.trouble dd {
		margin: 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.again {
		display: grid;
		list-style: decimal;
		gap: var(--space-2);
		padding-left: var(--space-5);
		font-size: 15px;
		line-height: 22px;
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
