# Monolith Actor on Apify

[![Monolith Actor](https://apify.com/actor-badge?actor=snshn/monolith)](https://apify.com/snshn/monolith?fpr=snshn)

Bundle any web page — together with its stylesheets, images, fonts, scripts, and frames — into a single self-contained **HTML**, **MHTML**, **WARC**, or **WARCGZ** file using [Monolith v3](https://github.com/Y2Z/monolith), without installing anything locally.

## Features

- **Complete offline snapshots**: embeds CSS, images, web fonts, SVG `<use>` sprites, frames, and data assets into one portable file.
- **Headless browser rendering (`browser: true`)**: renders JavaScript-heavy pages in a clean headless Firefox instance (`-B`), scrolls lazy-loaded content into view, and saves either an offline-replayable bundle or a frozen DOM snapshot.
- **Reader mode (`simplify: true`)**: strips navigation, ads, and sidebars (`-S`) to produce clean article HTML — ideal for archiving and AI/LLM pipelines.
- **Multiple output formats**: `HTML`, `MHTML`, `WARC`, and `WARCGZ`.
- **Fine-grained filtering & privacy**: isolate pages from the network (`-I`), remove scripts/images/fonts/styles, remove or wipe CSS selectors (`-r`/`-w`), send custom HTTP headers (`-H`, with `Authorization`, `Cookie`, and `Host` scoped strictly to the target's origin), and route traffic through Apify Proxy or custom proxies.

## Usage

### Apify Console

1. Open the [Monolith Actor](https://apify.com/snshn/monolith?fpr=snshn) page and click **Try for free** / **Run**.
2. Enter one or more **URLs** (and optionally enable **Render in headless browser**, **Simplify**, output format, or filtering options).
3. Click **Start**. Each bundled file is saved to the run's **Key-Value Store**, and a summary row with its download link, size, and exit status is added to the **Dataset**.

### Apify CLI

```bash
apify call snshn/monolith --input='{
  "urls": ["https://example.com"],
  "format": "HTML",
  "browser": false
}'
```

### Apify API

```bash
curl --request POST \
  --url "https://api.apify.com/v2/acts/snshn~monolith/run-sync-get-dataset-items" \
  --header "Content-Type: application/json" \
  --header "Authorization: Bearer YOUR_API_TOKEN" \
  --data '{
    "urls": ["https://example.com"],
    "browser": true,
    "simplify": false,
    "isolate": true
  }'
```

## Input

| Field | Type | Required | Default | Description |
|-------|------|----------|---------|-------------|
| `urls` | `array<string>` | Yes | — | List of HTTP(S) URLs to bundle. |
| `format` | `string` | No | `"HTML"` | Output format: `"HTML"`, `"MHTML"`, `"WARC"`, or `"WARCGZ"`. |
| `simplify` | `boolean` | No | `false` | Save a reader-mode article version (`-S`). |
| `isolate` | `boolean` | No | `false` | Cut the saved document off from the Internet (`-I`). |
| `browser` | `boolean` | No | `false` | Render each page in headless Firefox before saving (`-B`). |
| `browserViewport` | `string` | No | `"1920x1080"` | Viewport size in browser mode (`WIDTHxHEIGHT`). |
| `browserColorScheme` | `string` | No | `"auto"` | Color scheme in browser mode: `"auto"`, `"light"`, or `"dark"`. |
| `browserScrollLimit` | `integer` | No | `30` | Maximum screens to scroll through in browser mode (`0` disables scrolling). |
| `browserDisableJs` | `boolean` | No | `false` | Prevent the browser from running JavaScript while loading (`MONOLITH_BROWSER_DISABLE_JS=1`). |
| `removeJs` | `boolean` | No | `false` | Remove JavaScript from the saved document (`-j`). |
| `removeImages` | `boolean` | No | `false` | Exclude images (`-i`). |
| `removeFonts` | `boolean` | No | `false` | Exclude web fonts (`-f`). |
| `removeStyles` | `boolean` | No | `false` | Exclude stylesheets and inline styles (`-s`). |
| `unwrapNoscript` | `boolean` | No | `false` | Replace `<noscript>` elements with their contents (`-n`). |
| `removeElements` | `array<string>` | No | `[]` | CSS selectors of elements to remove (`-r`). |
| `wipeElements` | `array<string>` | No | `[]` | CSS selectors of elements to wipe (`-w`). |
| `timeout` | `integer` | No | `60` | Per-request timeout in seconds (`-t`). |
| `ignoreErrors` | `boolean` | No | `false` | Continue bundling when subresource requests fail (`-e`). |
| `insecure` | `boolean` | No | `false` | Accept invalid TLS certificates (`-k`). |
| `userAgent` | `string` | No | — | Custom `User-Agent` string (`-u`). |
| `headers` | `array<string>` | No | `[]` | Custom HTTP headers in `"Name: Value"` format (`-H`). |
| `proxyConfiguration` | `object` | No | `{"useApifyProxy": false}` | Optional Apify Proxy or custom proxy URLs. |

### Example Input

```json
{
  "urls": [
    "https://example.com"
  ],
  "format": "HTML",
  "browser": true,
  "isolate": true
}
```

## Output

Each processed URL produces:
1. A bundled file in the run's default **Key-Value Store** (e.g. `https___example.com.html`), served with the appropriate `Content-Type`.
2. A **Dataset** record linking directly to that file:

| Field | Type | Description |
|-------|------|-------------|
| `url` | `string` | Original target URL passed to Monolith. |
| `status` | `string` | Exit status code of the `monolith` process (`"0"` on success). |
| `format` | `string` | Output bundle format (`HTML`, `MHTML`, `WARC`, or `WARCGZ`). |
| `recordKey` | `string \| null` | Record key in the default Key-Value Store (`null` on failure). |
| `kvsUrl` | `string \| null` | Direct download URL for the bundled file in the Key-Value Store (`null` on failure). |
| `sizeBytes` | `integer \| null` | Size of the saved bundle in bytes (`null` on failure). |
| `error` | `string \| null` | Error output from Monolith if bundling failed, otherwise `null`. |

### Example Dataset Item

```json
{
  "url": "https://example.com",
  "status": "0",
  "format": "HTML",
  "recordKey": "https___example.com.html",
  "kvsUrl": "https://api.apify.com/v2/key-value-stores/JRFLHRy9DOtdKGpdm/records/https___example.com.html",
  "sizeBytes": 1256,
  "error": null
}
```

## Performance & Resources

- **Direct HTTP mode (`browser: false`)**: 512 MB RAM is sufficient for most pages.
- **Browser mode (`browser: true`)**: 1024–2048 MB RAM is recommended for headless Firefox on complex JavaScript pages.

For more details on Monolith itself, see the [Monolith GitHub repository](https://github.com/Y2Z/monolith).
