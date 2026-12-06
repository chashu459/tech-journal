# TechJournal command capture — zsh integration
# Managed by TechJournal (Settings > Activity). Reinstalling from the
# app rewrites this file; uninstalling removes it and the block that
# sources it from ~/.zshrc. Do not edit the paths below by hand.
#
# What it does: after each command finishes, it appends one JSON line
# (command text, finish time, working directory, exit code) to the
# queue file. The app drains the queue into its database. Terminal
# output, keystrokes, and clipboard contents are never recorded.
# Collection is opt-in: the hooks check the state file first, and
# record nothing while collection is disabled or paused.
#
# Known limits: a command containing a raw control character other
# than newline/tab/CR is written as-is and the app rejects that line
# (counted invalid). Commands typed with a leading space are never
# recorded. Duration is measured with EPOCHREALTIME (zsh/datetime);
# without that module it falls back to whole-second resolution.

TECHJOURNAL_INTEGRATION_VERSION=__TECHJOURNAL_INTEGRATION_VERSION__
__TJ_DATA_DIR=__TECHJOURNAL_DATA_DIR_SH__
__TJ_QUEUE_FILE="$__TJ_DATA_DIR/activity-queue/commands.jsonl"
__TJ_STATE_FILE="$__TJ_DATA_DIR/config/shell/collection-state.sh"

# Interactive shells only.
[[ -o interactive ]] || return 0

# EPOCHREALTIME (for durations) lives in zsh/datetime; load it when
# available. If it stays empty, preexec falls back to whole seconds.
zmodload zsh/datetime 2>/dev/null || true

autoload -Uz add-zsh-hook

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

# preexec runs before each command: remember what was typed and when.
__tj_preexec() {
  __TJ_CMD="$1"
  if [[ -n "${EPOCHREALTIME:-}" ]]; then
    __TJ_START="$EPOCHREALTIME"
  else
    __TJ_START="$(date +%s)"
  fi
}

# precmd runs before each prompt: the previous command has finished,
# and $? is its exit code. Must capture $? first — anything before it
# would clobber the status.
__tj_precmd() {
  local __tj_code=$?
  [[ -n "${__TJ_CMD:-}" ]] || return 0
  local __tj_cmd="$__TJ_CMD"
  __TJ_CMD=""

  # A command typed with a leading space is private: never record it.
  case "$__tj_cmd" in ' '*) return 0;; esac

  # Don't record the line that sources this integration itself.
  # (The trailing * covers the closing quote around the path.)
  case "$__tj_cmd" in
    source\ *zsh-integration.zsh*|.\ *zsh-integration.zsh*) return 0;;
  esac

  # Built-in denylist: credential-entry utilities whose arguments or
  # prompts routinely contain secrets. Best-effort only — it cannot
  # guarantee every secret is caught (see the docs). First-word and
  # first-two-word matches; the full command is never stored for these.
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

  local __tj_now __tj_dur_ms __tj_status __tj_id __tj_host __tj_end
  __tj_now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  if [[ -n "${EPOCHREALTIME:-}" ]]; then
    __tj_end="$EPOCHREALTIME"
  else
    __tj_end="$(date +%s)"
  fi
  if [[ -n "${__TJ_START:-}" && -n "$__tj_end" ]]; then
    # Float milliseconds; truncate the fraction (there is no int()
    # in zsh arithmetic) and clamp a negative result to zero.
    __tj_dur_ms="$(( (__tj_end - __TJ_START) * 1000 ))"
    __tj_dur_ms="${__tj_dur_ms%.*}"
    (( __tj_dur_ms < 0 )) && __tj_dur_ms=0
  else
    __tj_dur_ms="null"
  fi
  if [[ "$__tj_code" == 0 ]]; then __tj_status="success"; else __tj_status="failed"; fi
  __tj_id="$(__tj_uuid)"
  # Canonical device identity: lowercase, no trailing `.local` —
  # the same form the app registers (see device_detect.rs), so the
  # reported identifier matches the registered device row.
  __tj_host="$(scutil --get LocalHostName 2>/dev/null || hostname)"
  __tj_host="$(printf '%s' "$__tj_host" | tr 'A-Z' 'a-z')"
  __tj_host="${__tj_host%.local}"

  [[ -d "${__TJ_QUEUE_FILE:h}" ]] || mkdir -p "${__TJ_QUEUE_FILE:h}" 2>/dev/null || return 0
  printf '{"id":"%s","device_identifier":"%s","command_text":"%s","occurred_at":"%s","duration_ms":%s,"working_directory":"%s","shell":"zsh","shell_version":"%s","exit_code":%s,"status":"%s","terminal_session_id":"%s","source":"zsh-hook/%s"}\n' \
    "$__tj_id" \
    "$(__tj_json_escape "$__tj_host")" \
    "$(__tj_json_escape "$__tj_cmd")" \
    "$__tj_now" \
    "$__tj_dur_ms" \
    "$(__tj_json_escape "$PWD")" \
    "$(__tj_json_escape "$ZSH_VERSION")" \
    "$__tj_code" \
    "$__tj_status" \
    "$(__tj_json_escape "$TECHJOURNAL_TERMINAL_SESSION_ID")" \
    "$TECHJOURNAL_INTEGRATION_VERSION" >> "$__TJ_QUEUE_FILE" 2>/dev/null || true
  return 0
}

add-zsh-hook preexec __tj_preexec
add-zsh-hook precmd __tj_precmd
