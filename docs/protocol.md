# Sidecar protocol (version 1)

`rapidocr-rs serve` exposes a newline-delimited JSON protocol over a local
transport intended for trusted local processes such as FileToText: a Unix
domain socket on Unix and a named pipe on Windows.

## Transport

- Unix: Unix domain socket (`AF_UNIX`, `SOCK_STREAM`), created with mode
  `0600`. The default socket path is `/tmp/rapidocr-rs.sock`, selected by
  `--socket`.
- Windows: named pipe in byte-stream mode. `--pipe-name <NAME>` addresses the
  pipe `\\.\pipe\<NAME>`; the default name is
  `rapidocr-rs-<current user SID>`. The server creates the pipe with a
  protected DACL granting access only to the current user SID,
  `FILE_FLAG_FIRST_PIPE_INSTANCE`, and `PIPE_REJECT_REMOTE_CLIENTS`, so remote
  clients are rejected. Pipe names must be non-empty, contain no path
  separators, and fit the Windows pipe-name limit.
Common framing and limits:
- One UTF-8 JSON object per line. Lines are separated by `\n`; a trailing `\r`
  is accepted and stripped.
- One response line per request, in the same order. Multiple requests may be
  sent on one connection.
- Default limits: 64 MiB per request frame, 32 MiB per decoded image, 32
  concurrent connections, 300 s idle timeout per connection.
- The server has no TLS or application-level authentication. Filesystem
  permissions on the socket are the trust boundary on Unix; on Windows, the
  named pipe DACL (current user only) and remote-client rejection are the trust
  boundary. Processes running under the same account are trusted on both
  platforms. Run the client and server under the same account, and do not
  place the Unix socket in a world-writable directory without the sticky bit.

On Unix, the server cleans up stale sockets on startup. On both platforms, if
another process is already accepting on the endpoint, startup fails with a
configuration error.

## Requests

Every request has an `op` field. Unknown fields are rejected with
`bad_request`. `id` is optional and may be any JSON value; it is echoed in the
response. Using unique string ids is recommended for correlating logs.

### `health`

```json
{"op":"health","id":"health-1"}
```

The health response is produced without taking the OCR inference lock, so it
can be used as a liveness check even while an image is being processed.

### `ocr`

```json
{
  "op": "ocr",
  "id": "req-1",
  "image_base64": "iVBORw0KGgo...",
  "options": {
    "text_score": 0.5,
    "use_cls": true,
    "box_thresh": 0.5,
    "unclip_ratio": 1.6
  }
}
```

| Field | Type | Required | Meaning |
|---|---|---|---|
| `op` | string | yes | `"ocr"` |
| `id` | any JSON | no | echoed in the response |
| `image_base64` | string | yes | base64 of a PNG/JPEG/WebP/BMP/TIFF/GIF file (no data URL prefix); `image` is accepted as an alias |
| `options.text_score` | number `[0,1]` | no | drop lines below this recognition confidence; engine default 0.5 |
| `options.use_cls` | boolean | no | override orientation classification for this request; default is whether a classifier model is loaded |
| `options.box_thresh` | number `[0,1]` | no | detector box score threshold; default 0.5 |
| `options.unclip_ratio` | number `>0` | no | DB unclip ratio; default 1.6 |

Setting `use_cls: true` when the server was started without a classifier model
returns a configuration error; the server never silently ignores the request.

Image bytes are decoded in memory. The server enforces its own decode limits
(32 MP and 30,000 px per side) in addition to `--max-image-bytes`.

## Responses

All responses have:

```json
{"id": null, "ok": true, "result": {...}}
```

or

```json
{
  "id": "req-1",
  "ok": false,
  "error": {
    "code": "invalid_image",
    "message": "invalid image: ...",
    "retryable": false
  }
}
```

`result` and `error` are omitted when not applicable. `id` is always present
and is `null` when the request could not be parsed or the id was omitted.

### `health` result

```json
{
  "status": "ok",
  "protocol": 1,
  "uptime_ms": 12345,
  "engine": {
    "version": "0.2.0",
    "det_model": "models/PP-OCRv6_det_small.onnx",
    "rec_model": "models/PP-OCRv6_rec_small.onnx",
    "cls_model": "models/ch_ppocr_mobile_v2.0_cls_infer.onnx",
    "dictionary_entries": 18710,
    "use_cls": true,
    "intra_threads": 4,
    "inter_threads": 1,
    "cpu_mem_arena": false
  }
}
```

`dictionary_entries` includes the CTC blank and trailing space, so it is the
recognition model's class count, not the raw text dictionary line count.

### `ocr` result

```json
{
  "width": 960,
  "height": 260,
  "lines": [
    {
      "text": "RapidOCR-RS 2026",
      "score": 0.999,
      "box": [[35.0, 23.0], [512.0, 19.0], [513.0, 76.0], [35.0, 81.0]],
      "orientation": {"label": "0", "score": 0.998}
    }
  ],
  "timings_ms": {
    "decode_ms": 0.6,
    "preprocess_ms": 0.1,
    "det_ms": 190.0,
    "cls_ms": 3.0,
    "rec_ms": 60.0,
    "total_ms": 255.0
  }
}
```

- `width`/`height` are the original decoded image dimensions after EXIF
  orientation is applied.
- `lines` only contains non-whitespace text with `score >= text_score`.
- `box` is ordered top-left, top-right, bottom-right, bottom-left in original
  pixel coordinates. Coordinates are clipped to `[0, width] × [0, height]`.
- `orientation` is omitted when classification did not run for the request.
  The label set is `0` / `180`; the crop is rotated by the server before
  recognition when the label is `180` and the score is above the configured
  `cls_thresh`.
- `score` is the mean CTC character confidence for the line, rounded to 5
  decimal places.
- `timings_ms` values are informational wall-clock measurements; the sum may
  differ from `total_ms` because total time also includes cropping, mapping and
  bookkeeping.

## Error codes

| Code | Retryable | Typical cause |
|---|---|---|
| `bad_request` | no | malformed JSON, missing/invalid field, unknown option |
| `invalid_image` | no | invalid base64, unsupported format, corrupt image, decode failure |
| `image_too_large` | no | decoded or base64 image exceeds limits |
| `request_too_large` | no | request frame exceeds `--max-request-bytes` |
| `config_error` | no | invalid threshold, classifier requested but not loaded, bad server configuration |
| `model_not_found` | no | a configured model/dictionary file is missing |
| `model_contract_error` | no | model tensor ranks, types or class count do not match |
| `decode_error` | no | unexpected tensor shape or truncated output |
| `inference_error` | yes | ONNX Runtime failure (transient resource issues, etc.) |
| `io_error` | yes | I/O failure |
| `server_busy` | yes | concurrent connection limit reached |

Malformed JSON does not close an otherwise healthy connection: the server
returns a `bad_request` response and continues reading. An oversized frame
returns `request_too_large` and closes the connection. EOF on a clean boundary
closes normally.

## Client behavior guidelines

1. Set a read deadline longer than the worst-case OCR time (at least 30 s;
   120 s is a reasonable default for large pages).
2. Always check `ok`; do not treat an error response or a transport failure as
   "no text found". Empty `lines` with `ok: true` is the only "no text" result.
3. Keep one connection per worker if you issue many requests; the server
   supports pipelined requests in order and serializes inference internally.
4. Treat `server_busy` and `inference_error` as retryable with backoff. Do not
   retry `invalid_image`, `bad_request`, `config_error`, `image_too_large`, or
   deterministic decode errors without changing the input.
5. For large images, resize/split on the caller side first. Very wide inputs
   can be upscaled substantially by the detector's `limit_side_len=min`
   policy, increasing latency and memory.
6. Use the socket file permissions (`0600`) or Windows named pipe DACL as the
   access-control boundary; never lower those permissions or expose the
   endpoint to untrusted users.

## Minimal Go client

```go
package ocrclient

import (
	"bufio"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net"
	"time"
)

type Options struct {
	TextScore   *float32 `json:"text_score,omitempty"`
	UseCls      *bool    `json:"use_cls,omitempty"`
	BoxThresh   *float32 `json:"box_thresh,omitempty"`
	UnclipRatio *float32 `json:"unclip_ratio,omitempty"`
}

type Request struct {
	Op          string   `json:"op"`
	ID          string   `json:"id,omitempty"`
	ImageBase64 string   `json:"image_base64,omitempty"`
	Options     *Options `json:"options,omitempty"`
}

type Orientation struct {
	Label string  `json:"label"`
	Score float64 `json:"score"`
}

type Line struct {
	Text        string       `json:"text"`
	Score       float64      `json:"score"`
	Box         [][]float64  `json:"box"`
	Orientation *Orientation `json:"orientation,omitempty"`
}

type Result struct {
	Width     int                `json:"width"`
	Height    int                `json:"height"`
	Lines     []Line             `json:"lines"`
	TimingsMS map[string]float64 `json:"timings_ms"`
}

type APIError struct {
	Code      string `json:"code"`
	Message   string `json:"message"`
	Retryable bool   `json:"retryable"`
}

type Response struct {
	ID     any       `json:"id"`
	OK     bool      `json:"ok"`
	Result *Result   `json:"result,omitempty"`
	Error  *APIError `json:"error,omitempty"`
}

// OCR sends one image to the sidecar. The caller owns the connection policy
// for high-throughput use; this helper uses one short-lived connection.
func OCR(socket string, image []byte, opts *Options) (*Result, error) {
	conn, err := net.DialTimeout("unix", socket, 5*time.Second)
	if err != nil {
		return nil, fmt.Errorf("dial ocr sidecar: %w", err)
	}
	defer conn.Close()
	if err := conn.SetDeadline(time.Now().Add(2 * time.Minute)); err != nil {
		return nil, err
	}

	req := Request{
		Op:          "ocr",
		ID:          "filetotext-1",
		ImageBase64: base64.StdEncoding.EncodeToString(image),
		Options:     opts,
	}
	if err := json.NewEncoder(conn).Encode(req); err != nil {
		return nil, fmt.Errorf("write ocr request: %w", err)
	}

	var resp Response
	if err := json.NewDecoder(bufio.NewReader(conn)).Decode(&resp); err != nil {
		return nil, fmt.Errorf("read ocr response: %w", err)
	}
	if !resp.OK {
		if resp.Error == nil {
			return nil, fmt.Errorf("ocr sidecar: ok=false without an error object")
		}
		return nil, fmt.Errorf(
			"ocr sidecar: %s: %s (retryable=%t)",
			resp.Error.Code, resp.Error.Message, resp.Error.Retryable,
		)
	}
	if resp.Result == nil {
		return nil, fmt.Errorf("ocr sidecar: ok=true without a result")
	}
	return resp.Result, nil
}
```

This example uses a Unix domain socket. On Windows, connect to
`\\.\pipe\<name>` with a named-pipe client (for example `go-winio`) and reuse
the same line-delimited JSON framing and deadlines; no protocol changes are
needed.

For content larger than the configured image limit, the client can reject the
request before base64 encoding to avoid useless network I/O.

## Versioning

`protocol` is currently `1`. Additive fields in result objects should be
ignored by clients; clients must continue to check `ok` and required fields.
Unknown **request** fields are rejected intentionally so typos do not silently
change OCR behavior. A breaking change to request/response shape requires a new
protocol version and a coordinated server/client rollout.
