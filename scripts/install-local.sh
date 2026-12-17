#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/install-local.sh [OPTIONS]

Install or upgrade the local Refine stack from this checkout.

Options:
  --no-ui-dev       Do not install/start the desktop UI Vite dev service; disable any existing UI LaunchAgent.
  --no-launchd      Install binaries only; skip macOS LaunchAgents.
  --no-start        Write LaunchAgents but do not start/restart services.
  --token-auth      Require REFINE_API_TOKEN instead of local dev anonymous API access.
  --cognitive-portrait
                    Install the opt-in biweekly cognitive portrait LaunchAgent.
  --cognitive-portrait-root PATH
                    Use PATH as the portrait archive parent (PATH/docs/cognitive-portraits).
                    Runtime files stay in ~/.refine; this does not point REFINE_ROOT at a git worktree.
  --no-cognitive-portrait
                    Disable and remove the cognitive portrait LaunchAgent.
  -h, --help        Show this help.

Defaults:
  - Installs refine, mirror, and refine-server into Cargo's bin directory.
  - Copies unattended runtime scripts into ~/.refine/scripts. LaunchAgents use
    that installed prefix instead of executable paths inside the git checkout.
  - On macOS, writes user LaunchAgents for server, daily ingest, weekly insights,
    and the desktop UI dev service when Bun is available.
  - Uses REFINE_DEV_ANON=1 for loopback-only local dashboard/API access unless
    --token-auth is passed.
  - Cognitive portrait automation is opt-in because it invokes an AI agent
    with workspace write access and persists personal analysis in this repo.
EOF
}

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
refine_dir="${HOME}/.refine"
installed_scripts="${refine_dir}/scripts"
# shellcheck source=scripts/local-ui-contract.sh
source "${repo_root}/scripts/local-ui-contract.sh"
# shellcheck source=scripts/runtime-script-names.sh
source "${repo_root}/scripts/runtime-script-names.sh"
# shellcheck source=scripts/launch-agent-plists.sh
source "${repo_root}/scripts/launch-agent-plists.sh"
launchd_enabled=1
start_services=1
ui_dev_enabled=1
auth_mode="dev-anon"
cognitive_portrait_enabled="auto"
cognitive_portrait_root=""
cognitive_portrait_root_explicit=0
cognitive_portrait_dir=""
portrait_refine_bin=""
portrait_refine_sha256=""
cognitive_portrait_contract_version=2
cognitive_portrait_bundle_schema=2
cognitive_portrait_catalog_schema=2

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-ui-dev)
      ui_dev_enabled=0
      ;;
    --no-launchd)
      launchd_enabled=0
      ;;
    --no-start)
      start_services=0
      ;;
    --token-auth)
      auth_mode="token"
      ;;
    --cognitive-portrait)
      cognitive_portrait_enabled=1
      ;;
    --cognitive-portrait-root)
      shift
      if [[ $# -eq 0 ]]; then
        echo "--cognitive-portrait-root requires a path" >&2
        exit 2
      fi
      cognitive_portrait_root="$1"
      cognitive_portrait_root_explicit=1
      ;;
    --cognitive-portrait-root=*)
      cognitive_portrait_root="${1#*=}"
      cognitive_portrait_root_explicit=1
      ;;
    --no-cognitive-portrait)
      cognitive_portrait_enabled=0
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

log() {
  printf '[install-local] %s\n' "$*"
}

die() {
  printf '[install-local] ERROR: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "missing required command: $1"
}

file_sha256() {
  local path="$1"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$path" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$path" | awk '{print $1}'
  else
    die "missing shasum or sha256sum; cannot write install manifest"
  fi
}

portrait_skill_tree_sha256() {
  local root="$1" path relative hash
  local paths=()
  [[ -z "$(find "$root" -type l -print -quit)" ]] || return 1
  while IFS= read -r path; do
    paths+=("$path")
  done < <(find "$root" -type f -print | LC_ALL=C sort)
  [[ ${#paths[@]} -gt 0 ]] || return 1
  {
    for path in "${paths[@]}"; do
      relative="${path#${root}/}"
      [[ "$relative" != "$path" && "$relative" != *$'\n'* ]] || return 1
      hash="$(file_sha256 "$path")" || return 1
      printf '%s\t%s\n' "$relative" "$hash"
    done
  } | if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 | awk '{print $1}'
  else
    sha256sum | awk '{print $1}'
  fi
}

xml_escape() {
  sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g'
}

write_file() {
  local path="$1"
  local tmp
  tmp="$(mktemp "${path}.tmp.XXXXXX")"
  cat > "$tmp"
  if [[ -L "$path" && -d "$path" ]]; then
    rm -f "$tmp"
    die "destination is a symlink to a directory: ${path}"
  elif [[ -e "$path" && ! -f "$path" && ! -L "$path" ]]; then
    rm -f "$tmp"
    die "destination is not a regular file: ${path}"
  elif [[ ! -L "$path" && -f "$path" ]] && cmp -s "$tmp" "$path"; then
    rm -f "$tmp"
    log "unchanged $path"
  else
    mv "$tmp" "$path"
    log "wrote $path"
  fi
}

install_runtime_scripts() {
  local name
  local runtime_scripts=("${REFINE_RUNTIME_SCRIPTS[@]}")

  if [[ -L "$installed_scripts" ]]; then
    die "runtime scripts directory is a symlink and was rejected: ${installed_scripts}"
  fi
  mkdir -p "$installed_scripts"
  chmod 700 "$installed_scripts" || die "cannot secure runtime scripts directory: ${installed_scripts}"

  for name in "${runtime_scripts[@]}"; do
    [[ -f "${repo_root}/scripts/${name}" ]] || die "missing runtime script: ${repo_root}/scripts/${name}"
    write_file "${installed_scripts}/${name}" < "${repo_root}/scripts/${name}"
    chmod 700 "${installed_scripts}/${name}" || die "cannot secure runtime script: ${installed_scripts}/${name}"
  done
  log "installed unattended runtime scripts in ${installed_scripts}"
}

install_portrait_skill_tree() {
  local src="${repo_root}/skills/cognitive-portrait"
  local dest="${refine_dir}/skills/cognitive-portrait"
  [[ -f "${src}/SKILL.md" ]] || die "missing source cognitive portrait skill: ${src}/SKILL.md"
  [[ ! -L "${refine_dir}/skills" && ! -L "$dest" ]] \
    || die "cognitive portrait skill destination must not be a symlink"
  mkdir -p "${refine_dir}/skills"
  chmod 700 "${refine_dir}/skills" || die "cannot secure skills directory: ${refine_dir}/skills"
  rm -rf "$dest"
  mkdir -p "$dest"
  cp -R "${src}/." "$dest/"
  if find "$dest" \( -type l -o -type f -links +1 \) -print -quit | grep -q .; then
    die "installed cognitive portrait skill tree contains a symlink or hard link: ${dest}"
  fi
  chmod 700 "$dest"
  log "installed cognitive portrait skill tree in ${dest}"
}

install_portrait_binary() {
  local src="${cargo_bin}/refine"
  local dest="${refine_dir}/bin/refine-portrait"
  [[ -f "$src" && -x "$src" && ! -L "$src" ]] \
    || die "installed refine CLI is missing or unsafe: ${src}"
  [[ ! -L "${refine_dir}/bin" ]] || die "portrait binary directory is a symlink: ${refine_dir}/bin"
  mkdir -p "${refine_dir}/bin"
  chmod 700 "${refine_dir}/bin" || die "cannot secure portrait binary directory: ${refine_dir}/bin"
  [[ ! -d "$dest" ]] || die "portrait binary destination is a directory: ${dest}"
  local candidate candidate_sha256
  candidate="$(mktemp "${dest}.tmp.XXXXXX")" || die "cannot stage dedicated portrait binary: ${dest}"
  if ! cp -p "$src" "$candidate"; then
    rm -f "$candidate"
    die "cannot copy dedicated portrait binary candidate: ${dest}"
  fi
  if ! chmod 700 "$candidate"; then
    rm -f "$candidate"
    die "cannot secure dedicated portrait binary candidate: ${dest}"
  fi
  if ! "$candidate" cognitive-portrait --help 2>/dev/null | grep -q collect; then
    rm -f "$candidate"
    die "dedicated portrait binary lacks cognitive-portrait collect: ${dest}"
  fi
  if ! candidate_sha256="$(file_sha256 "$candidate")"; then
    rm -f "$candidate"
    die "cannot hash dedicated portrait binary candidate: ${dest}"
  fi
  if ! mv -f "$candidate" "$dest"; then
    rm -f "$candidate"
    die "cannot promote dedicated portrait binary candidate: ${dest}"
  fi
  portrait_refine_bin="$dest"
  portrait_refine_sha256="$candidate_sha256"
  log "installed dedicated portrait binary ${dest}"
}

write_server_token_file() {
  local path="$1"

  [[ -n "${REFINE_API_TOKEN:-}" ]] || die "--token-auth requires REFINE_API_TOKEN in the current environment"
  [[ "$REFINE_API_TOKEN" != *[[:cntrl:]]* ]] \
    || die '--token-auth requires a single-line REFINE_API_TOKEN without control characters'
  [[ "$REFINE_API_TOKEN" != [[:space:]]* && "$REFINE_API_TOKEN" != *[[:space:]] ]] \
    || die '--token-auth requires REFINE_API_TOKEN without leading or trailing whitespace'
  LC_ALL=C grep -Eq '^[!-~]+$' <<< "$REFINE_API_TOKEN" \
    || die '--token-auth requires REFINE_API_TOKEN containing visible ASCII characters only'
  write_file "$path" <<EOF
${REFINE_API_TOKEN}
EOF
  chmod 600 "$path"
}

load_plist() {
  local path="$1"
  local label="$2"
  local kickstart="${3:-0}"
  local domain
  domain="gui/$(id -u)"

  launchctl bootout "$domain" "$path" >/dev/null 2>&1 || true
  launchctl bootstrap "$domain" "$path"
  if [[ "$kickstart" == "1" ]]; then
    launchctl kickstart -k "${domain}/${label}" >/dev/null 2>&1 || true
  fi
}

disable_plist() {
  local path="$1"
  local label="$2"
  local domain
  domain="gui/$(id -u)"

  launchctl bootout "$domain" "$path" >/dev/null 2>&1 || true
  launchctl bootout "${domain}/${label}" >/dev/null 2>&1 || true
  if [[ -e "$path" || -L "$path" ]]; then
    rm -f "$path"
    log "removed $path"
  else
    log "not installed $path"
  fi
}

need_cmd cargo

if [[ -L "$refine_dir" ]]; then
  die "Refine directory is a symlink and was rejected: ${refine_dir}"
fi
mkdir -p "$refine_dir"
chmod 700 "$refine_dir" || die "cannot secure Refine directory: ${refine_dir}"

print_llm_setup_hint() {
  if ! canonical_llm_env_ready; then
    log "WARNING: LLM credentials are not configured for LaunchAgents; review then run: bash ${repo_root}/scripts/configure-llm-env.sh --check"
  fi
}

canonical_llm_env_ready() {
  env -i \
    HOME="$HOME" \
    PATH='/usr/bin:/bin:/usr/sbin:/sbin' \
    /bin/bash -c '
      source "$1"
      load_refine_llm_env
    ' install-local "${repo_root}/scripts/load-llm-env.sh" >/dev/null 2>&1
}

guard_legacy_project_env_upgrade() {
  local project_env="${repo_root}/.env" preflight quoted_project_env

  canonical_llm_env_ready && return 0
  [[ -e "$project_env" || -L "$project_env" ]] || return 0
  [[ ! -L "$project_env" && -f "$project_env" ]] \
    || die "legacy repository LLM env is not a regular non-symlink file: ${project_env}"

  if ! preflight="$(env -i \
    HOME="$HOME" \
    PATH='/usr/bin:/bin:/usr/sbin:/sbin' \
    /bin/bash -c '
      source "$1"
      load_refine_llm_env_optional "$2"
      printf "%s" "${REFINE_LLM_ENV_SOURCE:-none}"
    ' install-local "${repo_root}/scripts/load-llm-env.sh" "$project_env" 2>&1)"; then
    die "legacy repository LLM env is invalid; no LaunchAgents were changed: ${preflight}"
  fi
  if [[ "$preflight" == 'project-env' ]]; then
    printf -v quoted_project_env '%q' "$project_env"
    die "legacy repository .env credentials require explicit migration before this upgrade; no LaunchAgents were changed. Run: bash ${repo_root}/scripts/configure-llm-env.sh --from-file ${quoted_project_env}"
  fi
}

log "repo root: $repo_root"
source_commit="$(git -C "$repo_root" rev-parse HEAD 2>/dev/null || printf 'unknown')"
[[ "$source_commit" != "unknown" ]] || die "install source is not a Git checkout"
[[ -z "$(git -C "$repo_root" status --porcelain 2>/dev/null || true)" ]] \
  || die "install source must be clean; commit or stash changes first"
[[ ! -L "${HOME}/.refine/install-manifest" ]] \
  || die "install manifest is a symlink and was rejected: ${HOME}/.refine/install-manifest"
if [[ "$cognitive_portrait_enabled" != "0" \
  && -L "${HOME}/Library/LaunchAgents/com.lifcc.refine-cognitive-portrait.plist" ]]; then
  die "enabled cognitive portrait plist is a symlink and was rejected: ${HOME}/Library/LaunchAgents/com.lifcc.refine-cognitive-portrait.plist"
fi

if [[ "$launchd_enabled" == "1" && "$(uname -s)" == "Darwin" ]]; then
  guard_legacy_project_env_upgrade
fi

resolve_cognitive_portrait_setting() {
  if [[ "$cognitive_portrait_enabled" != "auto" ]]; then
    return
  fi
  local portrait_plist="${HOME}/Library/LaunchAgents/com.lifcc.refine-cognitive-portrait.plist"
  if [[ -f "$portrait_plist" ]]; then
    cognitive_portrait_enabled=1
  else
    cognitive_portrait_enabled=0
  fi
}

plist_value() {
  local path="$1"
  local key="$2"
  if [[ -x /usr/libexec/PlistBuddy ]]; then
    /usr/libexec/PlistBuddy -c "Print :${key}" "$path" 2>/dev/null || true
  elif command -v python3 >/dev/null 2>&1; then
    python3 - "$path" "$key" <<'PY' 2>/dev/null || true
import plistlib
import sys

try:
    with open(sys.argv[1], "rb") as handle:
        value = plistlib.load(handle)
    for component in sys.argv[2].split(":"):
        value = value[int(component)] if isinstance(value, list) else value[component]
    print(value)
except (IndexError, KeyError, OSError, ValueError):
    pass
PY
  fi
}

validate_cognitive_portrait_archive() {
  local dir="$1"
  [[ -n "$dir" ]] || die "cognitive portrait archive directory is empty"
  [[ "$dir" == /* ]] || die "cognitive portrait archive directory must be absolute: ${dir}"
  [[ "$dir" != *$'\n'* && "$dir" != *$'\r'* && "$dir" != *$'\t'* ]] \
    || die "cognitive portrait archive directory must not contain control characters"
  [[ ! -L "$dir" && -d "$dir" && -f "${dir}/INDEX.md" && ! -L "${dir}/INDEX.md" ]] \
    || die "cognitive portrait archive is missing INDEX.md: ${dir}"
}

manifest_field() {
  local path="$1"
  local key="$2"
  [[ -f "$path" ]] || return 0
  awk -F= -v key="$key" '$1 == key {sub(/^[^=]*=/, ""); print; exit}' "$path"
}

resolve_cognitive_portrait_root() {
  [[ "$cognitive_portrait_enabled" == "1" ]] || {
    cognitive_portrait_root=""
    cognitive_portrait_dir=""
    return
  }

  local install_manifest="${HOME}/.refine/install-manifest"
  local portrait_plist="${HOME}/Library/LaunchAgents/com.lifcc.refine-cognitive-portrait.plist"
  local preserved_dir=""
  [[ ! -L "$install_manifest" ]] \
    || die "install manifest is a symlink and cannot preserve a portrait archive: ${install_manifest}"
  [[ ! -L "$portrait_plist" ]] \
    || die "legacy cognitive portrait plist is a symlink and cannot be preserved: ${portrait_plist}"

  if [[ "$cognitive_portrait_root_explicit" == "1" ]]; then
    [[ ! -L "$cognitive_portrait_root" && -d "$cognitive_portrait_root" ]] \
      || die "cognitive portrait archive parent must be an existing non-symlink directory: ${cognitive_portrait_root}"
    cognitive_portrait_dir="${cognitive_portrait_root}/docs/cognitive-portraits"
  else
    preserved_dir="$(manifest_field "$install_manifest" cognitive_portrait_dir)"
    if [[ -z "$preserved_dir" && -f "$portrait_plist" ]]; then
      plutil -lint "$portrait_plist" >/dev/null 2>&1 \
        || die "legacy cognitive portrait plist is invalid and cannot be preserved: ${portrait_plist}"
      preserved_dir="$(plist_value "$portrait_plist" 'EnvironmentVariables:REFINE_PORTRAIT_DIR')"
      if [[ -z "$preserved_dir" ]]; then
        local plist_root
        plist_root="$(plist_value "$portrait_plist" 'EnvironmentVariables:REFINE_ROOT')"
        if [[ -n "$plist_root" && -f "${plist_root}/docs/cognitive-portraits/INDEX.md" ]]; then
          preserved_dir="${plist_root}/docs/cognitive-portraits"
        fi
      fi
    fi
    if [[ -z "$preserved_dir" ]]; then
      local legacy_root
      legacy_root="$(manifest_field "$install_manifest" cognitive_portrait_root)"
      if [[ -n "$legacy_root" && -f "${legacy_root}/docs/cognitive-portraits/INDEX.md" ]]; then
        preserved_dir="${legacy_root}/docs/cognitive-portraits"
      fi
    fi
    if [[ -z "$preserved_dir" ]]; then
      die "cognitive portrait archive is unknown; pass --cognitive-portrait-root pointing at the archive parent"
    fi
    cognitive_portrait_dir="$preserved_dir"
  fi
  validate_cognitive_portrait_archive "$cognitive_portrait_dir"
  cognitive_portrait_root="$refine_dir"
}

if [[ "$launchd_enabled" == "1" && "$(uname -s)" == "Darwin" ]]; then
  resolve_cognitive_portrait_setting
  resolve_cognitive_portrait_root
else
  cognitive_portrait_enabled=0
  cognitive_portrait_root=""
  cognitive_portrait_dir=""
fi

log "installing Rust binaries"
cargo install --locked --path "${repo_root}/apps/cli"
cargo install --locked --path "${repo_root}/apps/mirror"
cargo install --locked --path "${repo_root}/apps/server"

cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
path_env="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:${cargo_bin}"

write_install_manifest() {
  [[ -z "$(git -C "$repo_root" status --porcelain 2>/dev/null || true)" ]] \
    || die "installation changed tracked source files; refusing a clean-source manifest"
  mkdir -p "${HOME}/.refine"
  local install_manifest="${HOME}/.refine/install-manifest"
  local portrait_collector="" portrait_collector_sha256="" portrait_skill_tree_sha256=""
  local portrait_validator="" portrait_validator_sha256=""
  if [[ -f "${installed_scripts}/collect-cognitive-portrait.sh" ]]; then
    portrait_collector="${installed_scripts}/collect-cognitive-portrait.sh"
    portrait_collector_sha256="$(file_sha256 "$portrait_collector")"
  fi
  if [[ -f "${installed_scripts}/validate-cognitive-portrait.sh" ]]; then
    portrait_validator="${installed_scripts}/validate-cognitive-portrait.sh"
    portrait_validator_sha256="$(file_sha256 "$portrait_validator")"
  fi
  if [[ "$cognitive_portrait_enabled" == "1" ]]; then
    portrait_skill_tree_sha256="$(portrait_skill_tree_sha256 "${refine_dir}/skills/cognitive-portrait")" \
      || die "cannot hash cognitive portrait v2 skill tree"
    [[ -n "$portrait_refine_bin" && -n "$portrait_refine_sha256" ]] \
      || die "dedicated portrait binary was not installed"
  fi
  write_file "$install_manifest" <<EOF
source_root=${repo_root}
source_commit=${source_commit}
source_dirty=0
refine_sha256=$(file_sha256 "${cargo_bin}/refine")
mirror_sha256=$(file_sha256 "${cargo_bin}/mirror")
refine_server_sha256=$(file_sha256 "${cargo_bin}/refine-server")
refine_bin=${cargo_bin}/refine
mirror_bin=${cargo_bin}/mirror
refine_server_bin=${cargo_bin}/refine-server
installed_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
cognitive_portrait_enabled=${cognitive_portrait_enabled}
cognitive_portrait_root=${cognitive_portrait_root}
cognitive_portrait_dir=${cognitive_portrait_dir}
cognitive_portrait_agent=${portrait_agent_bin:-}
cognitive_portrait_collector=${portrait_collector}
cognitive_portrait_collector_sha256=${portrait_collector_sha256}
cognitive_portrait_validator=${portrait_validator}
cognitive_portrait_validator_sha256=${portrait_validator_sha256}
cognitive_portrait_contract_version=${cognitive_portrait_contract_version}
cognitive_portrait_bundle_schema=${cognitive_portrait_bundle_schema}
cognitive_portrait_catalog_schema=${cognitive_portrait_catalog_schema}
cognitive_portrait_skill_tree_sha256=${portrait_skill_tree_sha256}
cognitive_portrait_refine_bin=${portrait_refine_bin}
cognitive_portrait_refine_sha256=${portrait_refine_sha256}
cognitive_portrait_refine_source_commit=${source_commit}
EOF
}

if [[ "$launchd_enabled" != "1" || "$(uname -s)" != "Darwin" ]]; then
  write_install_manifest
  print_llm_setup_hint
  if [[ "$launchd_enabled" != "1" ]]; then
    log "launchd disabled; binaries installed only"
  else
    log "launchd is only supported on macOS; binaries installed only"
  fi
  exit 0
fi

if [[ "$ui_dev_enabled" == "1" && -d "${repo_root}/apps/desktop/ui" ]]; then
  if command -v bun >/dev/null 2>&1; then
    log "installing desktop UI dependencies"
    (cd "${repo_root}/apps/desktop/ui" && bun install --frozen-lockfile)
    [[ -x "${repo_root}/apps/desktop/ui/node_modules/.bin/vite" ]] \
      || die "desktop UI install completed without an executable Vite binary"
    log "verifying desktop UI build"
    (cd "${repo_root}/apps/desktop/ui" && bun run build)
  else
    log "Bun not found; skipping desktop UI dev service"
    ui_dev_enabled=0
  fi
fi

need_cmd launchctl
need_cmd plutil

install_runtime_scripts
if [[ "$cognitive_portrait_enabled" == "1" ]]; then
  install_portrait_skill_tree
  install_portrait_binary
fi

launch_agents="${HOME}/Library/LaunchAgents"
mkdir -p "$launch_agents" "${HOME}/Library/Logs"

server_plist="${launch_agents}/com.lifcc.refine-server.plist"
daily_plist="${launch_agents}/com.lifcc.refine-daily-ingest.plist"
weekly_plist="${launch_agents}/com.lifcc.refine-weekly-insights.plist"
catch_up_plist="${launch_agents}/com.lifcc.refine-catch-up.plist"
ui_plist="${launch_agents}/com.lifcc.refine-ui-dev.plist"
portrait_plist="${launch_agents}/com.lifcc.refine-cognitive-portrait.plist"

write_server_plist "$server_plist" "$cargo_bin" "$path_env"
write_calendar_plist "$daily_plist" "com.lifcc.refine-daily-ingest" "${installed_scripts}/daily-refresh.sh" "${HOME}/Library/Logs/refine-daily-ingest.log" 8 0
write_calendar_plist "$weekly_plist" "com.lifcc.refine-weekly-insights" "${installed_scripts}/weekly-insights.sh" "${HOME}/Library/Logs/refine-insights.log" 9 0 0
write_catch_up_plist "$catch_up_plist" "${installed_scripts}/catch-up.sh" "${HOME}/Library/Logs/refine-catch-up.log"
if [[ "$ui_dev_enabled" == "1" ]]; then
  write_ui_plist "$ui_plist" "$(command -v bun)" "$path_env"
fi
if [[ "$cognitive_portrait_enabled" == "1" ]]; then
  need_cmd codex
  portrait_agent_bin="$(command -v codex)"
  if command -v realpath >/dev/null 2>&1; then
    portrait_agent_bin="$(realpath "$portrait_agent_bin")"
  fi
  portrait_node_bin="$(command -v node || true)"
  if [[ -n "$portrait_node_bin" ]] && command -v realpath >/dev/null 2>&1; then
    portrait_node_bin="$(realpath "$portrait_node_bin")"
  fi
  # Only prepend node's dirname when it resolves to a non-empty absolute path.
  # dirname "" is ".", which would put WorkingDirectory (~/.refine) first on PATH.
  portrait_path_env="$path_env"
  if [[ -n "$portrait_node_bin" && "$portrait_node_bin" == /* ]]; then
    portrait_path_env="$(dirname "$portrait_node_bin"):${path_env}"
  fi
  write_portrait_plist "$portrait_plist" "$portrait_agent_bin" "$portrait_path_env"
fi

for plist in "$server_plist" "$daily_plist" "$weekly_plist" "$catch_up_plist"; do
  plutil -lint "$plist" >/dev/null
done
if [[ "$ui_dev_enabled" == "1" ]]; then
  plutil -lint "$ui_plist" >/dev/null
else
  disable_plist "$ui_plist" "com.lifcc.refine-ui-dev"
fi
if [[ "$cognitive_portrait_enabled" == "1" ]]; then
  plutil -lint "$portrait_plist" >/dev/null
else
  disable_plist "$portrait_plist" "com.lifcc.refine-cognitive-portrait"
fi

if [[ "$start_services" == "1" ]]; then
  log "loading LaunchAgents"
  load_plist "$server_plist" "com.lifcc.refine-server" 1
  load_plist "$daily_plist" "com.lifcc.refine-daily-ingest" 0
  load_plist "$weekly_plist" "com.lifcc.refine-weekly-insights" 0
  load_plist "$catch_up_plist" "com.lifcc.refine-catch-up" 0
  if [[ "$ui_dev_enabled" == "1" ]]; then
    load_plist "$ui_plist" "com.lifcc.refine-ui-dev" 1
  fi
  if [[ "$cognitive_portrait_enabled" == "1" ]]; then
    load_plist "$portrait_plist" "com.lifcc.refine-cognitive-portrait" 0
  fi
fi

write_install_manifest
print_llm_setup_hint
log "done"
log "Run scripts/doctor-local.sh to verify the local stack."
