/**
 * Command-token prefix matching for the Ignore list — a TypeScript
 * mirror of `tokenize_command` / `matches_token_prefix` /
 * `command_matches_ignore` in the Rust backend (`src-tauri/src/db.rs`).
 * The backend is the authority for filtering; this module exists so
 * the UI can preview what a pattern would hide and mark ignored rows
 * when "Show ignored" is on, using the same rule. Keep the two in
 * sync: split on ASCII whitespace, a single- or double-quoted segment
 * is one token with the quotes removed, an unmatched quote runs to
 * the end, backslashes are kept literally, no `sudo` / environment
 * stripping, case-sensitive, and a pattern only ever matches the
 * first command in a pipeline or `&&` chain.
 */

/** Split a command (or pattern) into tokens. */
export function tokenizeCommand(text: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let inToken = false;
  let quote: string | null = null;
  for (const ch of text) {
    if (quote !== null) {
      if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
    } else if (ch === "'" || ch === '"') {
      quote = ch;
      inToken = true;
    } else if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r") {
      if (inToken) {
        tokens.push(current);
        current = "";
        inToken = false;
      }
    } else {
      current += ch;
      inToken = true;
    }
  }
  if (inToken) tokens.push(current);
  return tokens;
}

/** Whether the pattern's tokens match the beginning of the command's
 * tokens, token for token, case-sensitively. An empty pattern never
 * matches. `git fetch` matches `git fetch origin` but not `git pull`
 * or `git fetch-all`; `ls` matches `ls -la` but not `gls`. */
export function matchesTokenPrefix(commandText: string, pattern: string): boolean {
  const patternTokens = tokenizeCommand(pattern);
  if (patternTokens.length === 0) return false;
  const commandTokens = tokenizeCommand(commandText);
  if (commandTokens.length < patternTokens.length) return false;
  return patternTokens.every((p, i) => commandTokens[i] === p);
}

/** Whether a command is hidden by any ignore pattern. */
export function commandMatchesIgnore(
  commandText: string,
  ignoreCommands: string[],
): boolean {
  return ignoreCommands.some((p) => matchesTokenPrefix(commandText, p));
}

/** The first token of a command — the executable — used as the
 * prefill for the "Ignore similar commands" action. Empty when the
 * command has no tokens. */
export function firstCommandToken(commandText: string): string {
  return tokenizeCommand(commandText)[0] ?? "";
}

/** Directory-boundary match (M7), mirroring
 * `matches_directory_pattern` in the Rust backend: an exact match
 * or a descendant — a sibling sharing a prefix must not match. A
 * trailing slash on the pattern is ignored; "/" matches every
 * absolute path. Case-sensitive, like the hooks. */
export function matchesDirectoryPattern(dir: string, pattern: string): boolean {
  if (pattern === "") return false;
  const pat = pattern.endsWith("/") ? pattern.slice(0, -1) : pattern;
  if (pat === "") return dir.startsWith("/");
  return dir === pat || dir.startsWith(`${pat}/`) || dir.startsWith(`${pat}\\`);
}
