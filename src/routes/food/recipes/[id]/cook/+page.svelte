<script lang="ts">
	import CookMode from '#lib/kitchen/CookMode.svelte';
	import { useWebMcp } from '#lib/webmcp/use.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	// WebMCP: "I cooked this" for this recipe (the owner confirms in the app).
	useWebMcp(
		() => ['complete_recipe_cook'],
		() => ({ recipeId: data.recipe.id })
	);
</script>

<CookMode recipe={data.recipe} requestId={data.requestId} receipt={form?.receipt ?? null} message={form?.complete?.message ?? null} />
