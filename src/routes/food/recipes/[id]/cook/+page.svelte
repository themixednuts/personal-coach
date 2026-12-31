<script lang="ts">
	import CookMode from '#lib/kitchen/CookMode.svelte';
	import { useWebMcp } from '#lib/webmcp/use.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const asked = $derived(form && 'complete' in form ? form.complete : null);
	const problem = $derived(asked?.message ?? (form && 'message' in form && typeof form.message === 'string' ? form.message : null));
	// WebMCP: "I cooked this" for this recipe (the owner confirms in the app).
	useWebMcp(
		() => ['complete_recipe_cook'],
		() => ({ recipeId: data.recipe.id })
	);
</script>

<CookMode recipe={data.recipe} requestId={data.requestId} done={data.done} message={problem} already={asked?.already ?? null} answered={asked?.answered ?? null} />
