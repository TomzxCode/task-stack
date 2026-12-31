#!/usr/bin/env bash
# Install a user-local desktop entry for this checkout, without root privileges.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: ./init.sh [--dry-run] [--project-dir PATH]

Set up the Python environment and install Task Stack in the Linux application menu.
Run inside Distrobox to launch through that container, or on Linux directly.

  --project-dir PATH  Python project directory (defaults to this script's directory)
  --dry-run           Show the proposed changes without writing files
  -h, --help          Show this help
HELP
}

fail() { printf 'Error: %s\n' "$*" >&2; exit 1; }

script_dir=$(dirname -- "$(realpath -- "$0")")
project=$script_dir
dry_run=false
while (($#)); do
    case "$1" in
        --dry-run) dry_run=true ;;
        --project-dir) (($# >= 2)) || fail "Missing project directory"; project=$2; shift ;;
        -h|--help) usage; exit 0 ;;
        *) fail "Unknown argument: $1" ;;
    esac
    shift
done

[[ $(uname -s) == Linux ]] || fail "This launcher is for Linux."
project=$(realpath -e -- "$project")
[[ -f $project/src/task_stack/qt/application.py && -f $project/uv.lock ]] ||
    fail "Expected the Task Stack python directory: $project"
uv_path=$(type -P uv) || fail "Install uv first: https://docs.astral.sh/uv/"
uv_path=$(realpath -- "$uv_path")
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
[[ $data == /* ]] || fail "XDG_DATA_HOME must be absolute."
desktop=$data/applications/task-stack.desktop
icon=$data/icons/hicolor/scalable/apps/task-stack.svg
prefix=()
host=()
if [[ -n ${DISTROBOX_ENTER_PATH:-} ]]; then
    [[ -n ${CONTAINER_ID:-} ]] || fail "Cannot determine the Distrobox name."
    [[ -x /run/host/usr/bin/distrobox ]] || fail "Cannot find /usr/bin/distrobox on the host."
    prefix=(/usr/bin/distrobox enter "$CONTAINER_ID" --)
    host=(distrobox-host-exec)
    # Distrobox may have a separate session bus at /run/user/$UID/bus.
    # Use the host socket when it is mounted inside the container.
    host_bus=/run/host/run/user/$(id -u)/bus
    if [[ -S $host_bus ]]; then
        prefix+=(/usr/bin/env "DBUS_SESSION_BUS_ADDRESS=unix:path=$host_bus")
    fi
fi

# Desktop Exec is parsed by the desktop environment, not by a shell.
# Escape reserved characters for both desktop string and argument parsing.
desktop_arg() {
    local value=$1
    [[ $value != *[$'\r\n\t']* ]] || fail "Unsupported control character in launcher argument."
    if [[ $value =~ ^[a-zA-Z0-9_./+:=-]+$ ]]; then
        printf '%s' "$value"
    else
        value=${value//%/%%}
        value=${value//\\/\\\\}
        value=${value//\"/\\\"}
        value=${value//\$/\\\$}
        value=${value//\`/\\\`}
        printf '"%s"' "${value//\\/\\\\}"
    fi
}

runtime=$data/task-stack/venv
command_line=
for arg in "${prefix[@]}" "$runtime/bin/task-stack" --show; do
    quoted=$(desktop_arg "$arg")
    command_line+="${command_line:+ }$quoted"
done
entry=$(while IFS= read -r line; do
    if [[ $line == Exec=* ]]; then
        printf 'Exec=%s\n' "$command_line"
    else
        printf '%s\n' "$line"
    fi
done < "$script_dir/packaging/task-stack.desktop")

printf 'Source: %s\nEnvironment: %s (non-editable install)\n' "$project" "$runtime"
printf 'Launcher: %s\n%s\nIcon: %s\n' "$desktop" "$entry" "$icon"
if "$dry_run"; then
    printf 'Dry run. No files or desktop caches changed.\n'
    exit 0
fi

UV_PROJECT_ENVIRONMENT="$runtime" "$uv_path" sync --directory "$project" --locked \
    --no-editable --no-dev --inexact --reinstall-package task-stack
test -x "$runtime/bin/task-stack" || fail "No launcher in $runtime"
mkdir -p -- "$(dirname -- "$desktop")" "$(dirname -- "$icon")"
temp=$(mktemp -d)
trap 'rm -f -- "$temp/task-stack.desktop"; rmdir -- "$temp"' EXIT
printf '%s\n' "$entry" > "$temp/task-stack.desktop"
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$temp/task-stack.desktop"
fi
install -C -m 644 -- "$script_dir/packaging/task-stack.svg" "$icon"
install -C -m 644 -- "$temp/task-stack.desktop" "$desktop"
if ! "${host[@]}" sh -c 'if command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6; elif command -v kbuildsycoca5 >/dev/null; then kbuildsycoca5; fi'; then
    echo "Could not refresh the KDE application cache." >&2
fi
echo "Installed. Search for Task Stack in the application menu."
