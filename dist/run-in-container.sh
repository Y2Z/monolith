#!/bin/sh
# Run monolith inside a Docker or Podman container without exposing $PWD or $HOME.
#
# Outputs are written inside the container's /out directory, extracted via
# `docker cp` / `podman cp` after exit, and moved to the host destination
# without overwriting existing files or following symlinks.
#
# Explicitly passed host input files (-a/--archive, -c/--config, -C/--cookie-file,
# and existing local target files) are bind-mounted individually read-only.
#
# Environment variables:
#   DOCKER            Container engine override (default: podman if installed, else docker)
#   DOCKER_IMAGE      Image name/tag (default: y2z/monolith)
#   DOCKER_MOUNT_OPTS Extra mount options for read-only inputs (e.g. ",z" for SELinux)

set -eu

if [ -z "${DOCKER:-}" ]; then
    if command -v podman >/dev/null 2>&1; then
        DOCKER=podman
    else
        DOCKER=docker
    fi
fi

ORG_NAME=y2z
PROG_NAME=monolith
IMAGE="${DOCKER_IMAGE:-$ORG_NAME/$PROG_NAME}"

# POSIX-safe single-quoting into SHQUOTED (no bash arrays, no subshell overhead)
shquote() {
    _sq_in="$1"
    SHQUOTED="'"
    while :; do
        case "$_sq_in" in
            *"'"*)
                SHQUOTED="${SHQUOTED}${_sq_in%%"'"*}'\\''"
                _sq_in="${_sq_in#*"'"}"
                ;;
            *)
                SHQUOTED="${SHQUOTED}${_sq_in}'"
                break
                ;;
        esac
    done
}

DOCKER_ARGS=""
MONO_ARGS=""
IN_INDEX=0
DEST_DIR="."
OUTPUT_COUNT=0

add_docker_arg() {
    shquote "$1"
    DOCKER_ARGS="${DOCKER_ARGS} ${SHQUOTED}"
}

add_mono_arg() {
    shquote "$1"
    MONO_ARGS="${MONO_ARGS} ${SHQUOTED}"
}

# Resolve a host path to an absolute path (without requiring GNU readlink -f)
abs_path() {
    _ap_dir=$(dirname -- "$1")
    _ap_base=$(basename -- "$1")
    _ap_resolved=$(cd -- "$_ap_dir" 2>/dev/null && pwd -P) || return 1
    case "$_ap_resolved" in
        /) printf '/%s\n' "$_ap_base" ;;
        *) printf '%s/%s\n' "$_ap_resolved" "$_ap_base" ;;
    esac
}

# Bind-mount a single existing regular host file read-only at /in/<n>/<basename>
# and store the in-container path in MOUNTED_PATH. Non-existent paths are left
# unchanged so monolith reports its normal error and Docker never creates empty dirs.
mount_ro_file() {
    _mf_path="$1"
    MOUNTED_PATH="$_mf_path"
    if [ ! -f "$_mf_path" ]; then
        return 0
    fi
    _mf_abs=$(abs_path "$_mf_path") || return 0
    IN_INDEX=$((IN_INDEX + 1))
    _mf_base=$(basename -- "$_mf_abs")
    MOUNTED_PATH="/in/${IN_INDEX}/${_mf_base}"
    add_docker_arg "-v"
    add_docker_arg "${_mf_abs}:${MOUNTED_PATH}:ro${DOCKER_MOUNT_OPTS:-}"
}

# Split an absolute or parent-traversing -o/--output value into:
#   _so_dir: host directory to place extracted files into
#   _so_rel: relative output pattern inside container's /out (empty = default)
split_output_path() {
    _so_val="$1"
    case "$_so_val" in
        ..|*/..)
            _so_dir="$_so_val"
            _so_rel=""
            ;;
        */)
            _so_dir="${_so_val%/}"
            [ -n "$_so_dir" ] || _so_dir="/"
            _so_rel=""
            ;;
        *%*/*)
            _so_prefix="${_so_val%%\%*}"
            case "$_so_prefix" in
                */*)
                    _so_dir="${_so_prefix%/*}"
                    [ -n "$_so_dir" ] || _so_dir="/"
                    case "$_so_dir" in
                        /) _so_rel="${_so_val#/}" ;;
                        *) _so_rel="${_so_val#"$_so_dir"/}" ;;
                    esac
                    ;;
                *)
                    _so_dir="."
                    _so_rel="$_so_val"
                    ;;
            esac
            ;;
        *)
            _so_dir=$(dirname -- "$_so_val")
            _so_rel=$(basename -- "$_so_val")
            ;;
    esac
}

handle_output_arg() {
    _ho_flag="$1"
    _ho_val="$2"
    OUTPUT_COUNT=$((OUTPUT_COUNT + 1))
    if [ "$OUTPUT_COUNT" -gt 1 ]; then
        # Let monolith/clap report duplicate --output normally
        add_mono_arg "$_ho_flag"
        add_mono_arg "$_ho_val"
        return
    fi
    case "$_ho_val" in
        ""|"-")
            add_mono_arg "$_ho_flag"
            add_mono_arg "$_ho_val"
            ;;
        /*|..|../*|*/..|*/../*)
            split_output_path "$_ho_val"
            DEST_DIR="$_so_dir"
            if [ -n "$_so_rel" ]; then
                add_mono_arg "$_ho_flag"
                add_mono_arg "$_so_rel"
            fi
            ;;
        *)
            DEST_DIR="."
            add_mono_arg "$_ho_flag"
            add_mono_arg "$_ho_val"
            ;;
    esac
}

handle_input_file_arg() {
    _hi_flag="$1"
    _hi_val="$2"
    if [ "$_hi_flag" = "-c" ] || [ "$_hi_flag" = "--config" ]; then
        case "$_hi_val" in
            ""|"/dev/null"|"NUL"|"nul")
                add_mono_arg "$_hi_flag"
                add_mono_arg "$_hi_val"
                return
                ;;
        esac
    fi
    mount_ro_file "$_hi_val"
    add_mono_arg "$_hi_flag"
    add_mono_arg "$MOUNTED_PATH"
}

handle_target_arg() {
    _ht_val="$1"
    case "$_ht_val" in
        -|http://*|https://*|HTTP://*|HTTPS://*|data:*|DATA:*|file://*|FILE://*)
            add_mono_arg "$_ht_val"
            ;;
        *)
            if [ -f "$_ht_val" ]; then
                mount_ro_file "$_ht_val"
                add_mono_arg "$MOUNTED_PATH"
            else
                add_mono_arg "$_ht_val"
            fi
            ;;
    esac
}

# Parse CLI arguments
END_OF_OPTS=0
while [ "$#" -gt 0 ]; do
    arg="$1"
    shift

    if [ "$END_OF_OPTS" -eq 1 ]; then
        handle_target_arg "$arg"
        continue
    fi

    case "$arg" in
        --)
            END_OF_OPTS=1
            add_mono_arg "--"
            ;;
        --output=*)
            handle_output_arg "--output" "${arg#--output=}"
            ;;
        --output)
            if [ "$#" -gt 0 ]; then
                handle_output_arg "--output" "$1"
                shift
            else
                add_mono_arg "$arg"
            fi
            ;;
        --archive=*)
            handle_input_file_arg "--archive" "${arg#--archive=}"
            ;;
        --archive)
            if [ "$#" -gt 0 ]; then
                handle_input_file_arg "--archive" "$1"
                shift
            else
                add_mono_arg "$arg"
            fi
            ;;
        --config=*)
            handle_input_file_arg "--config" "${arg#--config=}"
            ;;
        --config)
            if [ "$#" -gt 0 ]; then
                handle_input_file_arg "--config" "$1"
                shift
            else
                add_mono_arg "$arg"
            fi
            ;;
        --cookie-file=*)
            handle_input_file_arg "--cookie-file" "${arg#--cookie-file=}"
            ;;
        --cookie-file)
            if [ "$#" -gt 0 ]; then
                handle_input_file_arg "--cookie-file" "$1"
                shift
            else
                add_mono_arg "$arg"
            fi
            ;;
        --base-url|--domain|--encoding|--output-format|--header|--remove|--timeout|--user-agent|--wipe)
            add_mono_arg "$arg"
            if [ "$#" -gt 0 ]; then
                add_mono_arg "$1"
                shift
            fi
            ;;
        --*)
            add_mono_arg "$arg"
            ;;
        -)
            add_mono_arg "-"
            ;;
        -*)
            # Walk short option(s), supporting bundles like -qlo out.html or -oout.html
            rest="${arg#-}"
            while [ -n "$rest" ]; do
                ch=$(printf '%s' "$rest" | cut -c1)
                rest="${rest#?}"
                case "$ch" in
                    o)
                        if [ -n "$rest" ]; then
                            handle_output_arg "-o" "$rest"
                            rest=""
                        elif [ "$#" -gt 0 ]; then
                            handle_output_arg "-o" "$1"
                            shift
                        else
                            add_mono_arg "-o"
                        fi
                        ;;
                    a|c|C)
                        if [ -n "$rest" ]; then
                            handle_input_file_arg "-$ch" "$rest"
                            rest=""
                        elif [ "$#" -gt 0 ]; then
                            handle_input_file_arg "-$ch" "$1"
                            shift
                        else
                            add_mono_arg "-$ch"
                        fi
                        ;;
                    b|d|E|F|H|r|t|u|w)
                        if [ -n "$rest" ]; then
                            add_mono_arg "-${ch}${rest}"
                            rest=""
                        else
                            add_mono_arg "-$ch"
                            if [ "$#" -gt 0 ]; then
                                add_mono_arg "$1"
                                shift
                            fi
                        fi
                        ;;
                    *)
                        add_mono_arg "-$ch"
                        ;;
                esac
            done
            ;;
        *)
            handle_target_arg "$arg"
            ;;
    esac
done

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/monolith-container.XXXXXX")
CID_FILE="${TMP_DIR}/cid"
STAGE_DIR="${TMP_DIR}/out"
mkdir -p "$STAGE_DIR"

cleanup() {
    if [ -f "$CID_FILE" ]; then
        _cid=$(cat "$CID_FILE" 2>/dev/null || true)
        if [ -n "$_cid" ]; then
            "$DOCKER" rm -f "$_cid" >/dev/null 2>&1 || true
        fi
    fi
    rm -rf -- "$TMP_DIR"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# Forward STDIN when piped or redirected
if [ ! -t 0 ]; then
    add_docker_arg "-i"
fi

# Generate a non-colliding path matching monolith's "Name (2).ext" convention
unique_path() {
    _up_path="$1"
    if [ ! -e "$_up_path" ] && [ ! -L "$_up_path" ]; then
        printf '%s\n' "$_up_path"
        return
    fi
    _up_dir=$(dirname -- "$_up_path")
    _up_name=$(basename -- "$_up_path")
    case "$_up_name" in
        *.[wW][aA][rR][cC].[gG][zZ])
            _up_stem="${_up_name%.[wW][aA][rR][cC].[gG][zZ]}"
            _up_ext="${_up_name#"$_up_stem"}"
            ;;
        *?.*)
            _up_ext=".${_up_name##*.}"
            _up_stem="${_up_name%"$_up_ext"}"
            ;;
        *)
            _up_stem="$_up_name"
            _up_ext=""
            ;;
    esac
    _up_n=2
    while :; do
        case "$_up_dir" in
            /) _up_cand="/${_up_stem} (${_up_n})${_up_ext}" ;;
            *) _up_cand="${_up_dir}/${_up_stem} (${_up_n})${_up_ext}" ;;
        esac
        if [ ! -e "$_up_cand" ] && [ ! -L "$_up_cand" ]; then
            printf '%s\n' "$_up_cand"
            return
        fi
        _up_n=$((_up_n + 1))
    done
}

# Safely move extracted files from staging into destination without clobbering
# existing host files or following symlinks created inside the container.
move_tree() {
    _mt_src="$1"
    _mt_dst="$2"
    for _mt_entry in "$_mt_src"/* "$_mt_src"/.[!.]* "$_mt_src"/..?*; do
        [ -e "$_mt_entry" ] || [ -L "$_mt_entry" ] || continue
        _mt_name=$(basename -- "$_mt_entry")
        if [ -L "$_mt_entry" ]; then
            printf 'Warning: refusing to copy symlink from container: %s\n' "$_mt_name" >&2
            continue
        fi
        if [ -d "$_mt_entry" ]; then
            # Run recursive call in a subshell to isolate POSIX sh variables
            ( move_tree "$_mt_entry" "${_mt_dst}/${_mt_name}" )
        elif [ -f "$_mt_entry" ]; then
            mkdir -p -- "$_mt_dst"
            _mt_target=$(unique_path "${_mt_dst}/${_mt_name}")
            mv -- "$_mt_entry" "$_mt_target"
        fi
    done
}

# Run container (without --rm so we can extract /out via cp before cleanup removes it)
shquote "$CID_FILE"; Q_CID="$SHQUOTED"
shquote "$IMAGE"; Q_IMAGE="$SHQUOTED"
eval "set -- --cidfile ${Q_CID} --cap-drop=ALL --security-opt=no-new-privileges --workdir /out ${DOCKER_ARGS} ${Q_IMAGE} ${MONO_ARGS}"

EXIT_CODE=0
"$DOCKER" run "$@" || EXIT_CODE=$?

if [ -f "$CID_FILE" ]; then
    CID=$(cat "$CID_FILE" 2>/dev/null || true)
    if [ -n "$CID" ]; then
        "$DOCKER" cp "${CID}:/out/." "$STAGE_DIR" 2>/dev/null || true
    fi
fi

move_tree "$STAGE_DIR" "$DEST_DIR"

exit "$EXIT_CODE"
