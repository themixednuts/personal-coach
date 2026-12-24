<script lang="ts">
	/**
	 * The address an iPhone sends Apple Health data to, to copy. The browser's own address is the one
	 * the phone can reach; behind a proxy the server's may not be.
	 */
	import CopyText from '#lib/ui/CopyText.svelte';

	/** `served` is the server's idea of its address, for the first paint. */
	let { served }: { served: string } = $props();
	let origin = $state<string | null>(null);
	$effect(() => {
		origin = location.origin;
	});
	const address = $derived(`${origin ?? served}/v1/health/import`);
	const reachable = $derived(/^https:\/\/(?!localhost|127\.|\[)/.test(address));
</script>

{#if reachable}
	<CopyText label="address" text={address} />
{:else}
	<span class="note">Open this page on your iPhone to see the address. The one this browser uses ({address}) only works on this computer.</span>
{/if}

<style>
	.note {
		display: block;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
		overflow-wrap: anywhere;
	}
</style>
