# SAFE-HAVEN API — Interactive Examples

Try the HTTP API live, with copy-paste examples and the exact responses to
expect. The machine-readable spec is [`openapi.yaml`](./openapi.yaml)
(OpenAPI 3.1); it describes the routes actually served by
`src/api/routes.rs`. For the Soroban contract interface, see
[`API_COMPREHENSIVE.md`](./API_COMPREHENSIVE.md) and
[`API_EXAMPLES.md`](./API_EXAMPLES.md).

## Render the spec interactively

Any OpenAPI renderer works. Two local options (no hosted service needed):

```bash
# Redoc (read-only reference with examples)
npx @redocly/cli preview-docs docs/openapi.yaml

# Swagger UI (adds "Try it out" against a running server)
npx swagger-ui-watcher docs/openapi.yaml
```

Start the backend first (see the README), then use the renderer's
"Try it out" / examples, or the snippets below. Set your base URL once:

```bash
export SAFE_HAVEN_API=http://localhost:8080
```

## 1. Health check (current version)

```bash
curl -i "$SAFE_HAVEN_API/api/v2/health"
```

Expected response:

```http
HTTP/1.1 200 OK
x-api-version: v2
content-type: application/json

{"status":"ok","version":"v2"}
```

JavaScript equivalent:

```js
const res = await fetch(`${process.env.SAFE_HAVEN_API}/api/v2/health`)
console.log(res.headers.get('x-api-version')) // "v2"
console.log(await res.json())                 // { status: "ok", version: "v2" }
```

## 2. Version information

```bash
curl -s "$SAFE_HAVEN_API/api/v2/version" | python3 -m json.tool
```

Expected response (policy text abbreviated):

```json
{
  "version": "v2",
  "current": "v2",
  "supported": ["v1", "v2"],
  "deprecated": false,
  "deprecation_policy": "API versions are URL-based (/api/{version}/...)..."
}
```

## 3. Deprecated version (still served)

`v1` remains available during its sunset window and says so in headers:

```bash
curl -i "$SAFE_HAVEN_API/api/v1/health"
```

```http
HTTP/1.1 200 OK
x-api-version: v1
deprecation: true
sunset: 6 months after next major release

{"status":"ok","version":"v1"}
```

## 4. Unsupported version (error example)

```bash
curl -i "$SAFE_HAVEN_API/api/v9/health"
```

```http
HTTP/1.1 404 Not Found
content-type: application/json

{"error":"unsupported_api_version","requested":"v9","supported":["v1","v2"]}
```

Handle it in client code by checking the `error` field, not just the status:

```js
const res = await fetch(`${base}/api/v9/health`)
const body = await res.json()
if (!res.ok && body.error === 'unsupported_api_version') {
  console.warn(`Use one of: ${body.supported.join(', ')}`)
}
```

## Keeping the spec honest

`openapi.yaml` must change in the same PR as any route change in
`src/api/routes.rs`: add the path, its examples, and its error responses.
If an example here and the live response disagree, the live response wins
and this page is the bug.
