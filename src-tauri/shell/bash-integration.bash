# TechJournal command capture — bash integration
# Managed by TechJournal (Settings > Activity). Reinstalling from the
# app rewrites this file; uninstalling removes it and the block that
# sources it from ~/.bashrc (Linux) or ~/.bash_profile (macOS). Do not
# edit the paths below by hand.
#
# What it does: before each prompt, it reads the last history entry
# and appends one JSON line (command text, finish time, working
# directory, exit code) to the queue file. The app drains the queue
# into its database. Terminal output, keystrokes, and clipboard
# contents are never recorded. Collection is opt-in: the hook checks
# the state file first, and records nothing while collection is
# disabled or paused.
#
# Known limits: bash cannot see when a command started, so duration
# is always null. A command containing a raw control character other
# than newline/tab/CR is written as-is and the app rejects that line
# (counted invalid). Commands typed with a leading space are never
# recorded (and with HISTCONTROL=ignorespace they never reach history
# at all). Multiline commands are stored as one history entry.

TECHJOURNAL_INTEGRATION_VERSION=__TECHJOURNAL_INTEGRATION_VERSION__
__TJ_DATA_DIR=__TECHJOURNAL_DATA_DIR_SH__
__TJ_QUEUE_FILE="$__TJ_DATA_DIR/activity-queue/commands.jsonl"
__TJ_STATE_FILE="$__TJ_DATA_DIR/config/shell/collection-state.sh"

# Interactive shells only.
[[ $- == *i* ]] || return 0

# A UUIDv4, from uuidgen when present, else from /dev/urandom via od
# (both exist on macOS and Linux). The app rejects non-UUID ids, so
# the fallback must still produce a real UUID — a "tj-$$-..." string
# would be counted invalid on drain.
__tj_uuid() {
  if command -v uuidgen >/dev/null 2>&1; then
    uuidgen | tr '[:upper:]' '[:lower:]'
    return 0
  fi
  local hex
  hex="$(od -An -tx1 -N16 /dev/urandom 2>/dev/null | tr -d ' \n')"
  if [[ ${#hex} -ne 32 ]]; then
    # Last resort: time + pid based, still UUID-shaped.
    hex="$(printf '%08x%04x%04x%04x%012x' "$EPOCHSECONDS" "$$" "$RANDOM" "$RANDOM" "$RANDOM")"
  fi
  printf '%s-%s-4%s-8%s-%s' "${hex:0:8}" "${hex:8:4}" "${hex:13:3}" "${hex:17:3}" "${hex:20:12}"
}

# One id per shell process, so commands from one terminal group together.
if [[ -z "${TECHJOURNAL_TERMINAL_SESSION_ID:-}" ]]; then
  TECHJOURNAL_TERMINAL_SESSION_ID="$(__tj_uuid)"
  export TECHJOURNAL_TERMINAL_SESSION_ID
fi

# Escape a string for inclusion in a JSON string literal (without the
# surrounding quotes). Order matters: backslash first, then quote,
# then the control characters.
__tj_json_escape() {
  local s="$1"
  s="${s//\\/\\\\}"
  s="${s//\"/\\\"}"
  s="${s//$'\n'/\\n}"
  s="${s//$'\t'/\\t}"
  s="${s//$'\r'/\\r}"
  printf '%s' "$s"
}

# Runs before each prompt (first in PROMPT_COMMAND, so $? is still the
# last command's exit code). The last history entry is the command
# that just finished; its number only changes when a new command was
# run, so pressing Enter on an empty line records nothing.
__tj_prompt_command() {
  local __tj_code=$?
  local __tj_hist __tj_num __tj_cmd
  __tj_hist="$(HISTTIMEFORMAT= history 1)"
  # Strip leading whitespace, then split off the history number.
  __tj_hist="${__tj_hist#"${__tj_hist%%[![:space:]]*}"}"
  __tj_num="${__tj_hist%%[[:space:]]*}"
  __tj_cmd="${__tj_hist#*[[:space:]]}"
  # A command typed with a leading space is private: check BEFORE
  # stripping the command's own leading whitespace (M10) — the strip
  # below would erase the evidence, which is why the old check (after
  # the strip) could never fire. History prints each line as a
  # width-5 number, two spaces, then the command verbatim, and the
  # extraction above removes through the first of those two spaces —
  # so the remainder starts with one separator space, plus one more
  # exactly when the command itself was typed with a leading space.
  case "$__tj_cmd" in '  '*) return 0;; esac
  __tj_cmd="${__tj_cmd#"${__tj_cmd%%[![:space:]]*}"}"
  [[ -n "$__tj_cmd" ]] || return 0
  [[ "$__tj_num" != "${__TJ_LAST_NUM:-}" ]] || return 0
  __TJ_LAST_NUM="$__tj_num"

  # Don't record the line that sources this integration itself.
  # (The trailing * covers the closing quote around the path.)
  case "$__tj_cmd" in
    source\ *bash-integration.bash*|.\ *bash-integration.bash*) return 0;;
  esac

  # Built-in denylist: credential-entry utilities whose arguments or
  # prompts routinely contain secrets. Best-effort only — it cannot
  # guarantee every secret is caught (see the docs).
  case "$__tj_cmd" in
    passwd*|aws\ configure*|gcloud\ auth*|az\ login*|vault\ login*|\
    gh\ auth*|npm\ login*|docker\ login*|security|security\ *) return 0;;
  esac

  # Collection state: defaults are off (fail closed — no state file,
  # no capture). The app rewrites the state file whenever settings
  # change, so pausing/disabling works even while the app is closed.
  # The state file sets these same TECHJOURNAL_* names.
  TECHJOURNAL_COLLECTION_ENABLED=0
  TECHJOURNAL_COLLECTION_PAUSED=0
  TECHJOURNAL_EXCLUDE_COMMANDS=()
  TECHJOURNAL_EXCLUDE_DIRECTORIES=()
  [[ -r "$__TJ_STATE_FILE" ]] && source "$__TJ_STATE_FILE"
  [[ "$TECHJOURNAL_COLLECTION_ENABLED" == "1" ]] || return 0
  [[ "$TECHJOURNAL_COLLECTION_PAUSED" == "1" ]] && return 0

  # User exclusions: substring match on the command, prefix match on
  # the working directory. Excluded text never reaches the queue file.
  local __tj_pat
  for __tj_pat in "${TECHJOURNAL_EXCLUDE_COMMANDS[@]}"; do
    case "$__tj_cmd" in *"$__tj_pat"*) return 0;; esac
  done
  for __tj_pat in "${TECHJOURNAL_EXCLUDE_DIRECTORIES[@]}"; do
    # Directory-boundary match (M7): an exact match or a descendant
    # — a sibling sharing a prefix (secret-project vs secret) must
    # not match. A trailing slash on the pattern is ignored; the
    # root pattern "/" matches every absolute path. Empty patterns
    # never match (the app rejects them, but a hand-edited state
    # file could still carry one).
    [[ -n "$__tj_pat" ]] || continue
    __tj_pat="${__tj_pat%/}"
    if [[ -z "$__tj_pat" ]]; then
      case "$PWD" in /*) return 0;; esac
    else
      case "$PWD" in "$__tj_pat"|"$__tj_pat"/*) return 0;; esac
    fi
  done

  local __tj_now __tj_status __tj_id __tj_host
  __tj_now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  if [[ "$__tj_code" == 0 ]]; then __tj_status="success"; else __tj_status="failed"; fi
  __tj_id="$(__tj_uuid)"
  # Canonical device identity: lowercase, no trailing `.local` —
  # the same form the app registers (see device_detect.rs), so the
  # reported identifier matches the registered device row.
  __tj_host="$(scutil --get LocalHostName 2>/dev/null || hostname)"
  __tj_host="$(printf '%s' "$__tj_host" | tr 'A-Z' 'a-z')"
  __tj_host="${__tj_host%.local}"

  local __tj_queue_dir
  __tj_queue_dir="$(dirname "$__TJ_QUEUE_FILE")"
  [[ -d "$__tj_queue_dir" ]] || mkdir -p "$__tj_queue_dir" 2>/dev/null || return 0
  printf '{"id":"%s","device_identifier":"%s","command_text":"%s","occurred_at":"%s","duration_ms":null,"working_directory":"%s","shell":"bash","shell_version":"%s","exit_code":%s,"status":"%s","terminal_session_id":"%s","source":"bash-hook/%s"}\n' \
    "$__tj_id" \
    "$(__tj_json_escape "$__tj_host")" \
    "$(__tj_json_escape "$__tj_cmd")" \
    "$__tj_now" \
    "$(__tj_json_escape "$PWD")" \
    "$(__tj_json_escape "$BASH_VERSION")" \
    "$__tj_code" \
    "$__tj_status" \
    "$(__tj_json_escape "$TECHJOURNAL_TERMINAL_SESSION_ID")" \
    "$TECHJOURNAL_INTEGRATION_VERSION" >> "$__TJ_QUEUE_FILE" 2>/dev/null || true
  return 0
}

# Run first in PROMPT_COMMAND so $? is the finished command's status,
# and never install twice when the file is sourced again.
case "${PROMPT_COMMAND:-}" in
  *__tj_prompt_command*) ;;
  *) PROMPT_COMMAND="__tj_prompt_command${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
esac
