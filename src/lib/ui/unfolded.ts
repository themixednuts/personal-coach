/**
 * For `<details {...unfolded(when)}>`: open to begin with, then the reader's to fold. Svelte writes
 * a plain `open={when}` again whenever anything it reads is refreshed, over what the reader did.
 */
export const unfolded = (when: boolean) => ({ open: when });
