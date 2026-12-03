// "[feat] add ui module" or "feat(exchange): fold clients into one".
// Types from history, plus fix.

module.exports = {
  parserPreset: {
    parserOpts: {
      headerPattern: /^\[?([a-z]+)(?:\(([^)]+)\))?!?[:\]] ([^ ].+)$/,
      headerCorrespondence: ["type", "scope", "subject"],
    },
  },
  rules: {
    "type-enum": [2, "always", ["chore", "feat", "fix"]],
    "type-case": [2, "always", "lower-case"],
    "type-empty": [2, "never"],
    "subject-case": [2, "always", "lower-case"],
    "subject-empty": [2, "never"],
    "subject-full-stop": [2, "never", "."],
  },
};
