/**
 * Groups of foods to leave out of suggestions, by the ids `coach_core::diet` knows. Any other
 * entry in `avoidFoods` is a food in the owner's words.
 */
export const foodGroups = [
	{ id: 'peanuts', label: 'Peanuts' },
	{ id: 'treeNuts', label: 'Tree nuts' },
	{ id: 'milk', label: 'Milk' },
	{ id: 'eggs', label: 'Eggs' },
	{ id: 'fish', label: 'Fish' },
	{ id: 'shellfish', label: 'Shellfish' },
	{ id: 'gluten', label: 'Gluten' },
	{ id: 'soy', label: 'Soy' },
	{ id: 'sesame', label: 'Sesame' },
	{ id: 'meat', label: 'Meat' },
	{ id: 'pork', label: 'Pork' },
	{ id: 'beef', label: 'Beef' },
	{ id: 'alcohol', label: 'Alcohol' }
] as const;

export const isGroup = (id: string) => foodGroups.some((group) => group.id === id);

export const foodName = (id: string) => foodGroups.find((group) => group.id === id)?.label ?? id;
