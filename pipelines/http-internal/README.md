# HTTP Internal Proxy Pipeline

## What is this pipeline?

This pipeline demonstrates an HTTP-to-HTTP proxy restricted to internal networks only. It includes production-grade security features including IP allowlisting, path filtering, rate limiting, and HTTP method validation. This example is ideal for:

- Proxying requests from internal networks only
- Adding network-level access control without modifying backend code
- Rate limiting and access control for internal HTTP services
- Protecting sensitive internal APIs with network restrictions

## How to add this pipeline to your Harmony instance

To use this pipeline in your Harmony deployment, follow the [Adding Pipelines guide](https://docs.runbeam.io/harmony/guides/adding-pipelines):

1. Create a new TOML file in your `pipelines/` directory
2. Copy the pipeline configuration from this example
3. Customize the allowed IP ranges and backend target as needed
4. Harmony automatically discovers and loads the pipeline

Quick example:
```toml
# pipelines/my-internal-proxy.toml
[pipelines.internal_http_proxy]
description = "Internal HTTP proxy pipeline"
networks = ["http_net"]
endpoints = ["proxy_endpoint"]
middleware = ["access_control", "passthru"]
backends = ["internal_api"]

[backends.internal_api]
service = "http"
target_ref = "my_internal_service"

[targets.my_internal_service]
connection.host = "10.0.1.50"
connection.port = 8080
connection.protocol = "http"
```

## About Harmony and Runbeam

**Harmony** is a high-performance API gateway and proxy runtime built in Rust, designed for healthcare data integration, protocol translation, and advanced middleware processing.

**Runbeam** provides the cloud platform and ecosystem for deploying and managing Harmony instances.

- [Harmony Documentation](https://docs.runbeam.io/harmony)
- [Runbeam Cloud](https://runbeam.io)
- [GitHub Repository](https://github.com/runbeam/harmony)

---

## Configuration Overview

### Network
- **Bind Address**: 127.0.0.1 (localhost only)
- **Port**: 13700
- **Endpoint**: `/` (all paths)

### Middleware Chain

1. **Access Control Policies**: Production-grade security policies
   - Restrict to internal networks only (10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 127.0.0.1)
   - Block admin and internal paths (`/admin/*`, `/internal/*`)
   - Rate limit: 100 requests per minute
   - Allow GET, POST, PUT, DELETE methods

2. **Passthru**: Forward all remaining requests to the backend

### Backend

The pipeline proxies to an internal HTTP service at `127.0.0.1:13788`. `backend.py` is a local echo backend on that port. Update the `[targets.local_server]` section to point to your actual internal backend.

## Example Request

```bash
# Start the local echo backend
python3 backend.py 13788 tmp/backend-requests.log

# In another shell, make a test request (from internal network)
curl http://127.0.0.1:13700/api/data
```

## Security Features

### IP Allowlisting
Restricts access to internal network ranges:
- `10.0.0.0/8` - Private network (Class A)
- `172.16.0.0/12` - Private network (Class B)
- `192.168.0.0/16` - Private network (Class C)
- `127.0.0.1/32` - Localhost

The allowlist is a required gate. A client whose address is outside these ranges gets `403 Forbidden`, whatever the other rules allow. A client inside the ranges must still pass the path, method and rate-limit rules.

### Path Filtering
Blocks requests to sensitive paths with `403 Forbidden`:
- `/admin/*` - Administrative endpoints
- `/internal/*` - Internal service endpoints

### Rate Limiting
- **Limit**: 100 requests per minute per client
- **Window**: 60 seconds

### HTTP Method Filtering
- **Allowed Methods**: GET, POST, PUT, DELETE
- **Denied Methods**: PATCH, HEAD and OPTIONS. The `http` service routes every standard method, so these reach the pipeline. The method policy rule denies them with `405 Method Not Allowed` and they are not forwarded. Each denied request still counts against the rate limit.

### Rate limit response
The first request over the limit gets `429 Too Many Requests` and is not forwarded.

## Testing

`htest run http-internal` starts `backend.py` and Harmony, then runs the cases in `test.toml`. `hooks/tests.sh` reads the backend's request log. It checks that only the allowed requests were forwarded. It checks that the Harmony log shows the method policy rule denying PATCH. It then sends requests until the rate limit is used up and checks that the next one gets 429 and never reaches the backend.

The test has no case for a client outside the allowlist. Harmony takes the client IP from the TCP peer address, and every local test connection comes from `127.0.0.1`. `test.toml` explains this in full.

## Files Structure

```
http-internal/
├── config.toml                    # Main proxy configuration
├── backend.py                     # Local echo backend used by the test
├── pipelines/
│   └── http-internal.toml         # Pipeline definition with policies
├── hooks/
│   └── tests.sh                   # Backend log and rate-limit checks
├── test.toml                      # htest cases
└── README.md                      # This file
```
