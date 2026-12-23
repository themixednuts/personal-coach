const counted =
	/^(cup|clove|can|slice|pack|package|jar|bottle|bunch|head|stalk|sprig|piece|pinch|dash|stick)$/;
/** `"2 cloves"`, `"1.5 cups"`, `"240 g"`: the unit's word for this many. */
export const unitFor = (n: number, unit: string) =>
	n === 1 || !counted.test(unit) ? unit : /(ch|sh)$/.test(unit) ? `${unit}es` : `${unit}s`;

/** "chicken breast" as a title or a list row starts it: "Chicken breast". */
export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
