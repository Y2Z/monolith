#!/usr/bin/env bash
set -euo pipefail

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

# Normalize Apify API base URLs (APIFY_API_BASE_URL defaults to https://api.apify.com without /v2)
normalize_api_v2() {
    local base="${1:-https://api.apify.com}"
    base="${base%/}"
    base="${base%/v2}"
    printf '%s/v2' "$base"
}

API_V2="$(normalize_api_v2 "${APIFY_API_BASE_URL:-https://api.apify.com}")"
PUBLIC_API_V2="$(normalize_api_v2 "${APIFY_API_PUBLIC_BASE_URL:-https://api.apify.com}")"
INPUT_KEY="${APIFY_INPUT_KEY:-INPUT}"
LOCAL_STORAGE_DIR="${APIFY_LOCAL_STORAGE_DIR:-./storage}"

IS_CLOUD=0
if [[ -n "${APIFY_TOKEN:-}" && -n "${APIFY_DEFAULT_KEY_VALUE_STORE_ID:-}" ]]; then
    IS_CLOUD=1
fi

INPUT_FILE="${WORK_DIR}/input.json"

if [[ "$IS_CLOUD" -eq 1 ]]; then
    curl -fsSL \
        -H "Authorization: Bearer ${APIFY_TOKEN}" \
        "${API_V2}/key-value-stores/${APIFY_DEFAULT_KEY_VALUE_STORE_ID}/records/${INPUT_KEY}" \
        -o "$INPUT_FILE"
elif [[ -f "${LOCAL_STORAGE_DIR}/key_value_stores/default/${INPUT_KEY}.json" ]]; then
    cp "${LOCAL_STORAGE_DIR}/key_value_stores/default/${INPUT_KEY}.json" "$INPUT_FILE"
elif [[ ! -t 0 ]]; then
    cat > "$INPUT_FILE"
else
    echo "Error: no Apify input found (set APIFY_TOKEN/APIFY_DEFAULT_KEY_VALUE_STORE_ID, provide ${LOCAL_STORAGE_DIR}/key_value_stores/default/${INPUT_KEY}.json, or pipe JSON on stdin)" >&2
    exit 1
fi

if ! jq -e 'type == "object"' "$INPUT_FILE" > /dev/null 2>&1; then
    echo "Error: Actor input must be a JSON object" >&2
    exit 1
fi

# Extract URLs (supports both plain strings and { "url": "..." } objects)
URLS=()
while IFS= read -r line; do
    [[ -n "$line" ]] && URLS+=("$line")
done < <(jq -r '(.urls // [])[] | if type == "object" then (.url // empty) else tostring end' "$INPUT_FILE")

if [[ "${#URLS[@]}" -eq 0 ]]; then
    echo "Error: input must contain at least one URL in \"urls\"" >&2
    exit 1
fi

FORMAT="$(jq -r '(.format // "HTML") | ascii_upcase' "$INPUT_FILE")"
case "$FORMAT" in
    HTML)
        CONTENT_TYPE="text/html; charset=utf-8"
        EXT="html"
        ;;
    MHTML)
        CONTENT_TYPE="multipart/related"
        EXT="mhtml"
        ;;
    WARC)
        CONTENT_TYPE="application/warc"
        EXT="warc"
        ;;
    WARCGZ)
        CONTENT_TYPE="application/warc+gzip"
        EXT="warc.gz"
        ;;
    *)
        echo "Error: unsupported format \"${FORMAT}\" (expected HTML, MHTML, WARC, or WARCGZ)" >&2
        exit 1
        ;;
esac

# Build Monolith CLI arguments
ARGS=(-F "$FORMAT")

bool_opt() {
    local field="$1"
    local flag="$2"
    if [[ "$(jq -r "(.${field} // false)" "$INPUT_FILE")" == "true" ]]; then
        ARGS+=("$flag")
    fi
}

bool_opt "browser" "-B"
bool_opt "simplify" "-S"
bool_opt "isolate" "-I"
bool_opt "removeJs" "-j"
bool_opt "removeImages" "-i"
bool_opt "removeFonts" "-f"
bool_opt "removeStyles" "-s"
bool_opt "ignoreErrors" "-e"
bool_opt "insecure" "-k"
bool_opt "unwrapNoscript" "-n"

TIMEOUT="$(jq -r '.timeout // 60' "$INPUT_FILE")"
if [[ -n "$TIMEOUT" && "$TIMEOUT" != "null" ]]; then
    ARGS+=(-t "$TIMEOUT")
fi

USER_AGENT="$(jq -r '.userAgent // empty' "$INPUT_FILE")"
if [[ -n "$USER_AGENT" ]]; then
    ARGS+=(-u "$USER_AGENT")
fi

while IFS= read -r header; do
    [[ -n "$header" ]] && ARGS+=(-H "$header")
done < <(jq -r '(.headers // [])[]' "$INPUT_FILE")

while IFS= read -r selector; do
    [[ -n "$selector" ]] && ARGS+=(-r "$selector")
done < <(jq -r '(.removeElements // [])[]' "$INPUT_FILE")

while IFS= read -r selector; do
    [[ -n "$selector" ]] && ARGS+=(-w "$selector")
done < <(jq -r '(.wipeElements // [])[]' "$INPUT_FILE")

# Browser environment overrides (MONOLITH_BROWSER_NO_WINDOW=1 is always enforced)
BROWSER_ENV=("MONOLITH_BROWSER_NO_WINDOW=1")

BROWSER_VIEWPORT="$(jq -r '.browserViewport // empty' "$INPUT_FILE")"
if [[ -n "$BROWSER_VIEWPORT" ]]; then
    BROWSER_ENV+=("MONOLITH_BROWSER_VIEWPORT=${BROWSER_VIEWPORT}")
fi

BROWSER_COLOR_SCHEME="$(jq -r '.browserColorScheme // empty' "$INPUT_FILE")"
if [[ -n "$BROWSER_COLOR_SCHEME" && "$BROWSER_COLOR_SCHEME" != "auto" ]]; then
    BROWSER_ENV+=("MONOLITH_BROWSER_COLOR_SCHEME=${BROWSER_COLOR_SCHEME}")
fi

BROWSER_SCROLL_LIMIT="$(jq -r 'if has("browserScrollLimit") and .browserScrollLimit != null then (.browserScrollLimit | tostring) else "" end' "$INPUT_FILE")"
if [[ -n "$BROWSER_SCROLL_LIMIT" ]]; then
    BROWSER_ENV+=("MONOLITH_BROWSER_SCROLL_LIMIT=${BROWSER_SCROLL_LIMIT}")
fi

if [[ "$(jq -r '(.browserDisableJs // false)' "$INPUT_FILE")" == "true" ]]; then
    BROWSER_ENV+=("MONOLITH_BROWSER_DISABLE_JS=1")
fi

# Resolve optional proxy settings (applied ONLY to monolith, never to Apify API calls)
CUSTOM_PROXIES=()
while IFS= read -r proxy_url; do
    [[ -n "$proxy_url" ]] && CUSTOM_PROXIES+=("$proxy_url")
done < <(jq -r '(.proxyConfiguration.proxyUrls // [])[]' "$INPUT_FILE")

APIFY_PROXY_URL=""
if [[ "$(jq -r '(.proxyConfiguration.useApifyProxy // false)' "$INPUT_FILE")" == "true" ]]; then
    if [[ -n "${APIFY_PROXY_PASSWORD:-}" ]]; then
        proxy_host="${APIFY_PROXY_HOSTNAME:-proxy.apify.com}"
        proxy_port="${APIFY_PROXY_PORT:-8000}"
        proxy_parts=()
        proxy_groups="$(jq -r '(.proxyConfiguration.apifyProxyGroups // []) | join("+")' "$INPUT_FILE")"
        if [[ -n "$proxy_groups" ]]; then
            proxy_parts+=("groups-${proxy_groups}")
        fi
        proxy_country="$(jq -r '.proxyConfiguration.apifyProxyCountry // empty' "$INPUT_FILE")"
        if [[ -n "$proxy_country" ]]; then
            proxy_parts+=("country-${proxy_country}")
        fi
        if [[ "${#proxy_parts[@]}" -eq 0 ]]; then
            proxy_user="auto"
        else
            proxy_user="$(IFS=,; printf '%s' "${proxy_parts[*]}")"
        fi
        APIFY_PROXY_URL="http://${proxy_user}:${APIFY_PROXY_PASSWORD}@${proxy_host}:${proxy_port}"
    else
        echo "Warning: useApifyProxy is enabled, but APIFY_PROXY_PASSWORD is not set; continuing without proxy" >&2
    fi
fi

# Storage helpers (Apify Cloud REST API or local ./storage fallback)
save_kvs_record() {
    local key="$1"
    local file="$2"
    if [[ "$IS_CLOUD" -eq 1 ]]; then
        curl -fsSL -X PUT \
            -H "Authorization: Bearer ${APIFY_TOKEN}" \
            -H "Content-Type: ${CONTENT_TYPE}" \
            --data-binary "@${file}" \
            "${API_V2}/key-value-stores/${APIFY_DEFAULT_KEY_VALUE_STORE_ID}/records/${key}" \
            > /dev/null
    else
        mkdir -p "${LOCAL_STORAGE_DIR}/key_value_stores/default"
        cp "$file" "${LOCAL_STORAGE_DIR}/key_value_stores/default/${key}"
    fi
}

push_dataset_item() {
    local payload="$1"
    local item_idx="$2"
    if [[ "$IS_CLOUD" -eq 1 && -n "${APIFY_DEFAULT_DATASET_ID:-}" ]]; then
        curl -fsSL -X POST \
            -H "Authorization: Bearer ${APIFY_TOKEN}" \
            -H "Content-Type: application/json; charset=utf-8" \
            --data-binary "$payload" \
            "${API_V2}/datasets/${APIFY_DEFAULT_DATASET_ID}/items" \
            > /dev/null
    else
        mkdir -p "${LOCAL_STORAGE_DIR}/datasets/default"
        printf '%s\n' "$payload" > "${LOCAL_STORAGE_DIR}/datasets/default/$(printf '%09d' "$item_idx").json"
        printf '%s\n' "$payload"
    fi
}

make_record_key() {
    local url="$1"
    local idx="$2"
    local base
    base="$(printf '%s' "$url" | sed -e 's/[^A-Za-z0-9._-]/_/g' | cut -c1-180)"
    base="${base#_}"
    if [[ -z "$base" ]]; then
        base="page_${idx}"
    fi
    if [[ "$base" != *".${EXT}" ]]; then
        base="${base}.${EXT}"
    fi
    printf '%s' "$base"
}

USED_KEYS_FILE="${WORK_DIR}/used_keys.txt"
: > "$USED_KEYS_FILE"

unique_record_key() {
    local candidate="$1"
    local idx="$2"
    if grep -Fxq "$candidate" "$USED_KEYS_FILE"; then
        candidate="${candidate%."${EXT}"}_${idx}.${EXT}"
    fi
    printf '%s\n' "$candidate" >> "$USED_KEYS_FILE"
    printf '%s' "$candidate"
}

SUCCESS_COUNT=0
TOTAL_COUNT="${#URLS[@]}"
IDX=0

for url in "${URLS[@]}"; do
    IDX=$((IDX + 1))
    record_key="$(unique_record_key "$(make_record_key "$url" "$IDX")" "$IDX")"
    out_file="${WORK_DIR}/out_${IDX}"
    err_file="${WORK_DIR}/err_${IDX}"

    monolith_proxy=""
    if [[ "${#CUSTOM_PROXIES[@]}" -gt 0 ]]; then
        proxy_index=$(((IDX - 1) % ${#CUSTOM_PROXIES[@]}))
        monolith_proxy="${CUSTOM_PROXIES[$proxy_index]}"
    elif [[ -n "$APIFY_PROXY_URL" ]]; then
        monolith_proxy="$APIFY_PROXY_URL"
    fi

    echo "[${IDX}/${TOTAL_COUNT}] Bundling ${url} (${FORMAT}) -> ${record_key}"

    set +e
    (
        if [[ -n "$monolith_proxy" ]]; then
            export http_proxy="$monolith_proxy"
            export https_proxy="$monolith_proxy"
            export HTTP_PROXY="$monolith_proxy"
            export HTTPS_PROXY="$monolith_proxy"
        fi
        env "${BROWSER_ENV[@]}" monolith "${ARGS[@]}" -o "$out_file" "$url"
    ) 2>"$err_file"
    exit_code=$?
    set -e

    if [[ -s "$err_file" ]]; then
        cat "$err_file" >&2
    fi

    if [[ "$exit_code" -eq 0 && -s "$out_file" ]]; then
        save_kvs_record "$record_key" "$out_file"
        size_bytes="$(wc -c < "$out_file" | tr -d '[:space:]')"
        if [[ "$IS_CLOUD" -eq 1 ]]; then
            kvs_url="${PUBLIC_API_V2}/key-value-stores/${APIFY_DEFAULT_KEY_VALUE_STORE_ID}/records/${record_key}"
        else
            kvs_url="${LOCAL_STORAGE_DIR}/key_value_stores/default/${record_key}"
        fi
        payload="$(jq -n \
            --arg url "$url" \
            --arg status "$exit_code" \
            --arg format "$FORMAT" \
            --arg recordKey "$record_key" \
            --arg kvsUrl "$kvs_url" \
            --argjson sizeBytes "$size_bytes" \
            '{url: $url, status: $status, format: $format, recordKey: $recordKey, kvsUrl: $kvsUrl, sizeBytes: $sizeBytes, error: null}')"
        push_dataset_item "$payload" "$IDX"
        SUCCESS_COUNT=$((SUCCESS_COUNT + 1))
    else
        error_text="$(tail -n 20 "$err_file" | tr '\r' ' ' | sed -e 's/[[:space:]]*$//')"
        if [[ -z "$error_text" ]]; then
            error_text="monolith exited with status ${exit_code} without producing output"
        fi
        if [[ "$exit_code" -eq 0 ]]; then
            exit_code=1
        fi
        payload="$(jq -n \
            --arg url "$url" \
            --arg status "$exit_code" \
            --arg format "$FORMAT" \
            --arg error "$error_text" \
            '{url: $url, status: $status, format: $format, recordKey: null, kvsUrl: null, sizeBytes: null, error: $error}')"
        push_dataset_item "$payload" "$IDX"
    fi
done

echo "Completed ${SUCCESS_COUNT}/${TOTAL_COUNT} URL(s)"

if [[ "$SUCCESS_COUNT" -eq 0 ]]; then
    exit 1
fi
