/**
 * For fields holding names, paths or phrases that must stay exactly as typed.
 * macOS otherwise autocorrects them, so a search for `afplay` became `Apply`.
 */
export const LITERAL_TEXT = {
  autoCapitalize: "off",
  autoCorrect: "off",
  spellCheck: false,
} as const;
