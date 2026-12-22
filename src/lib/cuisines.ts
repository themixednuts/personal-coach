/**
 * Cuisine ids accepted by `cuisinePreferences` in /v1/goals (max 8). A preference is a soft
 * boost in recipe suggestions, never a filter.
 */
export const cuisines = [
	{ id: 'american', label: 'American' },
	{ id: 'caribbean', label: 'Caribbean' },
	{ id: 'chinese', label: 'Chinese' },
	{ id: 'dominican', label: 'Dominican' },
	{ id: 'french', label: 'French' },
	{ id: 'indian', label: 'Indian' },
	{ id: 'italian', label: 'Italian' },
	{ id: 'japanese', label: 'Japanese' },
	{ id: 'korean', label: 'Korean' },
	{ id: 'mediterranean', label: 'Mediterranean' },
	{ id: 'mexican', label: 'Mexican' },
	{ id: 'middleEastern', label: 'Middle Eastern' },
	{ id: 'thai', label: 'Thai' },
	{ id: 'vietnamese', label: 'Vietnamese' }
] as const;

export const maxCuisines = 8;
