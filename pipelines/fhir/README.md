# FHIR Passthrough Example

## What is this pipeline?

This example demonstrates a FHIR endpoint that proxies to a FHIR server with basic authentication and security policies. It shows how to secure endpoints and proxy FHIR resources through Harmony. This example is ideal for:

- Proxying FHIR servers with authentication
- Adding security layers to FHIR endpoints
- Normalizing FHIR responses
- Building FHIR API gateways

## How to add this pipeline to your Harmony instance

To use this pipeline in your Harmony deployment, follow the [Adding Pipelines guide](https://docs.runbeam.io/harmony/guides/adding-pipelines):

1. Create a new TOML file in your `pipelines/` directory
2. Copy the pipeline configuration from this example
3. Configure authentication and FHIR backend target
4. Harmony automatically discovers and loads the pipeline

## About Harmony and Runbeam

**Harmony** is a high-performance API gateway and proxy runtime built in Rust, designed for healthcare data integration, protocol translation, and advanced middleware processing.

**Runbeam** provides the cloud platform and ecosystem for deploying and managing Harmony instances.

- [Harmony Documentation](https://docs.runbeam.io/harmony)
- [Runbeam Cloud](https://runbeam.io)
- [GitHub Repository](https://github.com/runbeam/harmony)

---

## What This Example Demonstrates

- FHIR endpoint configuration
- Basic authentication middleware for clients calling Harmony
- Healthcare security policies (IP allow list, FHIR resource paths, rate limit, methods)
- Bearer token authentication from Harmony to the FHIR server, set on the target
- Proxying FHIR reads, searches and creates, including FHIR error responses

## Prerequisites

- Python 3 for the local FHIR stand-in (`fhir-server.py`, standard library only)

No network access is needed. The default backend is a local FHIR R4 stand-in. You can point the example at the public Firely test server instead (see [Using the public Firely server](#using-the-public-firely-server)).

## Configuration

- **Proxy ID**: `harmony-fhir`
- **HTTP Listener**: `127.0.0.1:12500`
- **Endpoint Path**: `/fhir`
- **Backend**: `http://127.0.0.1:12588/r4` (local stand-in, target `fhir_server`)
- **Client authentication**: Basic auth (username: `test_user`, password: `test_password`)
- **Backend authentication**: Bearer token `abc123` (defined in `[authentications.fhir_bearer]`, referenced by the bare key `authentication = "fhir_bearer"`)
- **Log File**: `./tmp/harmony_fhir.log`
- **Storage**: `./tmp`

Harmony does not forward the client's Basic credential to the FHIR server. The server only sees the target's Bearer token.

## How to Run

1. Start the FHIR stand-in from this directory:
   ```bash
   python3 fhir-server.py 12588
   ```
   It serves FHIR R4 under `/r4`. It starts with one Patient, `seed-patient`, and prints each request it receives.

2. In another shell, start Harmony from this directory:
   ```bash
   harmony-proxy --config config.toml
   ```

3. Harmony binds to `127.0.0.1:12500`.

## Testing

### Search for Patients

```bash
curl http://127.0.0.1:12500/fhir/Patient \
  -u test_user:test_password \
  -H "Accept: application/fhir+json"
```

### Read a Specific Patient

```bash
curl http://127.0.0.1:12500/fhir/Patient/seed-patient \
  -u test_user:test_password \
  -H "Accept: application/fhir+json"
```

### Create a Patient

```bash
curl -X POST http://127.0.0.1:12500/fhir/Patient \
  -u test_user:test_password \
  -H "Content-Type: application/fhir+json" \
  -d '{"resourceType":"Patient","name":[{"family":"Smith","given":["John"]}]}'
```

The stand-in returns `201 Created` with a server-assigned `id` (`standin-1`, `standin-2`, ...) and `meta.versionId`.

### Without Authentication (will fail)

```bash
# Returns 401 Unauthorized; the request never reaches the FHIR server
curl -v http://127.0.0.1:12500/fhir/Patient \
  -H "Accept: application/fhir+json"
```

### Automated tests

`htest run fhir` starts the stand-in and Harmony, then runs the cases in `test.toml`. `hooks/tests.sh` reads the stand-in's request log. It checks that only authenticated requests were forwarded, that each carried exactly one `Authorization: Bearer abc123` header, and that the create body arrived unchanged.

## Expected Behavior

- Requests with valid credentials are proxied to the FHIR server with the target's Bearer token
- Searches return a FHIR `Bundle` of type `searchset`; reads return the resource
- An unknown resource returns the server's `404` `OperationOutcome`
- A create returns `201` with the server-assigned `id` and `meta`
- Requests without valid credentials are rejected with `401 Unauthorized`

## Files

- `config.toml` - Main configuration: listener, target and backend authentication
- `pipelines/fhir.toml` - Pipeline definition with middleware chain and policies
- `fhir-server.py` - Local FHIR R4 stand-in used as the default backend
- `test.toml`, `hooks/tests.sh` - htest cases and request-log checks
- `tmp/` - Created at runtime for logs and temporary storage

## Using the public Firely server

To proxy to the public Firely FHIR R4 test server, change the target in `config.toml`:

```toml
[targets.fhir_server]
connection.host = "server.fire.ly"
connection.protocol = "https"
connection.base_path = "/r4"
authentication = "fhir_bearer"
timeout_secs = 60
```

Remove the `connection.port` line. You do not need to start `fhir-server.py`. The Firely server is public and needs no registration. Its data changes over time, so `seed-patient` will not exist there. The htest suite always uses the local stand-in.

## Next Steps

- Explore `pipelines/fhir_dicom/` for FHIR to DICOM translation
- See `pipelines/transform/` for data transformation examples
- Try different FHIR resource types: `/fhir/Observation`, `/fhir/Practitioner`, etc.
