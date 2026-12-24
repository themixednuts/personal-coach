/**
 * The categories an entry can be filed under. What is set aside for a card or a loan isn't one: the
 * budget refuses it, because paying a card is a transfer to it.
 */
type Category = { id: string; name: string; kind: string; hidden: boolean };
export type CategoryGroup = { name: string; categories: { id: string; name: string }[] };

const takesEntries = (category: Category) => !category.hidden && category.kind === 'spending';
const named = ({ id, name }: Category) => ({ id, name });

/** From a month's plan. */
export const entryCategories = (
	groups: readonly { name: string; hidden: boolean; categories: readonly Category[] }[]
): CategoryGroup[] =>
	groups
		.filter((group) => !group.hidden)
		.map((group) => ({
			name: group.name,
			categories: group.categories.filter(takesEntries).map(named)
		}))
		.filter((group) => group.categories.length > 0);

/** From an account's register, which lists them flat. */
export const registerCategories = (
	categories: readonly (Category & { groupName: string })[]
): CategoryGroup[] => {
	const groups = Map.groupBy(categories.filter(takesEntries), (category) => category.groupName);
	return [...groups].map(([name, list]) => ({ name, categories: list.map(named) }));
};
