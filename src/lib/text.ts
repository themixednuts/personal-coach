const counted =
	/^(cup|clove|can|tin|slice|pack|package|packet|bag|box|carton|jar|bottle|tub|bunch|head|stalk|sprig|piece|pinch|dash|stick|serving|thigh|breast|leg|fillet|ear|leaf|loaf)$/;
/** `"2 cloves"`, `"1.5 cups"`, `"240 g"`: the unit's word for this many. */
export const unitFor = (n: number, unit: string) =>
	n === 1 || !counted.test(unit)
		? unit
		: /(ch|sh|x)$/.test(unit)
			? `${unit}es`
			: unit === 'leaf' || unit === 'loaf'
				? `${unit.slice(0, -1)}ves`
				: `${unit}s`;

/** "chicken breast" as a title or a list row starts it: "Chicken breast". */
export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
