# UCP Checkout Example

## What is this pipeline?

This example puts Harmony in front of a commerce backend as a Universal Commerce Protocol (UCP) gateway. AI agents and other UCP clients call standard UCP checkout routes. The backend keeps its own API and knows nothing about UCP. Harmony translates each UCP request into a backend call with a JOLT transform, and translates the backend's answer back into UCP. This example is ideal for:

- Exposing an existing commerce system to agentic commerce clients
- Learning the UCP checkout session flow
- Seeing how JOLT transforms map between two JSON APIs in both directions

## How to add this pipeline to your Harmony instance

To use this pipeline in your Harmony deployment, follow the [Adding Pipelines guide](https://docs.runbeam.io/harmony/guides/adding-pipelines):

1. Copy the files in `pipelines/` and `transforms/` from this example
2. Point `[targets.commerce_backend]` at your commerce system
3. Change the request and response transforms to match your backend's API
4. Harmony automatically discovers and loads the pipelines

## About Harmony and Runbeam

**Harmony** is a high-performance API gateway and proxy runtime built in Rust, designed for healthcare data integration, protocol translation, and advanced middleware processing.

**Runbeam** provides the cloud platform and ecosystem for deploying and managing Harmony instances.

- [Harmony Documentation](https://docs.runbeam.io/harmony)
- [Runbeam Cloud](https://runbeam.io)
- [GitHub Repository](https://github.com/runbeam/harmony)

---

## About Universal Commerce Protocol (UCP)

UCP is an open standard for agentic commerce. A business publishes a profile that lists the UCP services and capabilities it supports. A client then drives a checkout session over REST with JSON bodies.

- Official site: [https://ucp.dev](https://ucp.dev)
- Specification: [https://ucp.dev/specification/overview/](https://ucp.dev/specification/overview/)
- GitHub: [https://github.com/Universal-Commerce-Protocol/ucp](https://github.com/Universal-Commerce-Protocol/ucp)

The request and response bodies in this example follow the shape of the UCP checkout object. They are a teaching subset, not a complete UCP implementation.

## What This Example Demonstrates

- Profile discovery at `/.well-known/ucp/profile`, built from the backend's merchant record
- The checkout session lifecycle: create, get, update (`PATCH`) and complete
- Overlapping HTTP routes: `/v1/checkout/sessions`, `/v1/checkout/sessions/{id}` and `/v1/checkout/sessions/{id}/complete` are separate endpoints with separate pipelines
- Request transforms that rewrite the backend path (`context.target_details.uri`) as well as the body
- Response transforms that rename fields, map backend states to UCP statuses and drop backend-only fields
- Payment handler negotiation: each payment provider the backend reports becomes a UCP payment handler
- Backend errors returned as UCP error messages
- A method policy on every route

## Prerequisites

- Harmony Proxy installed
- Python 3 for the local commerce stand-in (`commerce-server.py`, standard library only)

No network access is needed.

## Configuration

- **Proxy ID**: `harmony-ucp-checkout`
- **HTTP Listener**: `127.0.0.1:13900`
- **Commerce backend**: `http://127.0.0.1:13988` (local stand-in, target `commerce_backend`, backend `commerce_api`)
- **Log File**: `./tmp/ucp_checkout.log`
- **Storage**: `./tmp`

## Routes

Harmony picks the endpoint by path. The most specific matching path wins, then that route's method policy decides. A method the policy does not allow gets `405 Method Not Allowed` and is not forwarded.

| UCP request | Pipeline file | Allowed methods | Backend request |
|---|---|---|---|
| `GET /.well-known/ucp/profile` | `profile.toml` | GET | `GET /api/merchant` |
| `POST /v1/checkout/sessions` | `checkout-create.toml` | POST | `POST /api/carts` |
| `GET /v1/checkout/sessions/{id}` | `checkout-session.toml` | GET, PATCH | `GET /api/carts/{id}` |
| `PATCH /v1/checkout/sessions/{id}` | `checkout-session.toml` | GET, PATCH | `PATCH /api/carts/{id}` |
| `POST /v1/checkout/sessions/{id}/complete` | `checkout-complete.toml` | POST | `POST /api/carts/{id}/checkout` |

The session id is the backend's cart id. The request transforms set the backend path. An endpoint whose `path_prefix` contains `{id}` forwards the full request path to its backend, so each item transform reads the id from the request URI and builds the backend path itself. A request URI with a query string is not supported on the item routes.

Each pipeline runs three middleware in order: the route's method policy, a request transform (`apply = "left"`) and a response transform (`apply = "right"`). The transforms use `fail_on_error = true`, so a broken transform returns an error instead of leaking the backend's own JSON.

## How to Run

1. From the `pipelines/ucp-checkout` directory, start the commerce stand-in:
   ```bash
   python3 commerce-server.py 13988
   ```

2. In another shell, from the same directory, start Harmony:
   ```bash
   harmony-proxy --config config.toml
   ```

3. Run the requests below. The stand-in numbers carts from `cart_1`, so a fresh run matches the examples.

## Walkthrough

The responses below are copied from a real run.

### 1. Discover the UCP profile

```bash
curl http://127.0.0.1:13900/.well-known/ucp/profile
```

Harmony sends `GET /api/merchant` to the backend. The backend answers with its merchant record:

```json
{"merchant_id": "harmony-demo-merchant", "display_name": "Harmony Demo Store", "website": "https://example.com", "api_version": "3.2", "region": "ap-southeast-2"}
```

The client gets the UCP profile. The service and capability values come from the transform. The business block comes from the merchant record.

```json
{
  "business": {
    "id": "harmony-demo-merchant",
    "name": "Harmony Demo Store",
    "website": "https://example.com"
  },
  "ucp": {
    "services": {
      "dev.ucp.shopping": {
        "version": "2026-01-11",
        "spec": "https://ucp.dev/specification/overview",
        "rest": {
          "schema": "https://ucp.dev/services/shopping/rest.openapi.json",
          "endpoint": "http://127.0.0.1:13900/v1"
        }
      }
    },
    "capabilities": [
      {
        "name": "dev.ucp.shopping.checkout",
        "version": "2026-01-11",
        "spec": "https://ucp.dev/specification/checkout",
        "schema": "https://ucp.dev/schemas/shopping/checkout.json"
      }
    ],
    "version": "2026-01-11"
  }
}
```

### 2. Create a checkout session

```bash
curl -X POST http://127.0.0.1:13900/v1/checkout/sessions \
  -H "Content-Type: application/json" \
  -d '{
    "line_items": [
      {
        "id": "li_1",
        "item": {"id": "item_monos_carryon", "title": "Monos Carry-On Pro suitcase", "price": 26550},
        "quantity": 1
      }
    ],
    "buyer": {"email": "e.beckett@example.com", "first_name": "Elisa", "last_name": "Beckett"}
  }'
```

The backend receives `POST /api/carts` with its own cart shape:

```json
{"items": [{"line_ref": "li_1", "sku": "item_monos_carryon", "title": "Monos Carry-On Pro suitcase", "unit_price": 26550, "qty": 1}], "customer": {"email": "e.beckett@example.com", "fname": "Elisa", "lname": "Beckett"}}
```

It creates `cart_1`, prices it (10% tax, 995 flat shipping, all in cents) and answers `201` with the cart. The cart also carries backend-only fields such as `warehouse_id`, `revision` and timestamps. The client gets `201` and a UCP checkout session:

```json
{
  "id": "cart_1",
  "status": "ready_for_complete",
  "currency": "USD",
  "buyer": {
    "email": "e.beckett@example.com",
    "first_name": "Elisa",
    "last_name": "Beckett"
  },
  "line_items": [
    {
      "id": "li_1",
      "item": {
        "id": "item_monos_carryon",
        "title": "Monos Carry-On Pro suitcase",
        "price": 26550
      },
      "quantity": 1,
      "totals": [
        {
          "amount": 26550,
          "type": "subtotal"
        }
      ]
    }
  ],
  "payment": {
    "handlers": [
      {
        "id": "google_pay",
        "version": "2026-01-11",
        "name": "com.google.pay",
        "config": {
          "merchant_id": "demo-merchant-123"
        }
      },
      {
        "id": "shop_pay",
        "version": "2026-01-11",
        "name": "dev.shopify.shop_pay",
        "config": {
          "merchant_id": "demo-merchant-123"
        }
      }
    ]
  },
  "totals": [
    {
      "amount": 26550,
      "type": "subtotal"
    },
    {
      "amount": 2655,
      "type": "tax"
    },
    {
      "amount": 995,
      "type": "fulfillment"
    },
    {
      "amount": 30200,
      "type": "total"
    }
  ],
  "links": [
    {
      "url": "/v1/checkout/sessions/cart_1",
      "type": "self"
    },
    {
      "url": "/v1/checkout/sessions/cart_1/complete",
      "type": "complete"
    }
  ],
  "ucp": {
    "version": "2026-01-11"
  }
}
```

### 3. Get the session

```bash
curl http://127.0.0.1:13900/v1/checkout/sessions/cart_1
```

The backend receives `GET /api/carts/cart_1` with no body. The client gets the same session as the create response, with status `200`.

### 4. Update the session

```bash
curl -X PATCH http://127.0.0.1:13900/v1/checkout/sessions/cart_1 \
  -H "Content-Type: application/json" \
  -d '{"line_items": [{"id": "li_1", "item": {"id": "item_monos_carryon", "title": "Monos Carry-On Pro suitcase", "price": 26550}, "quantity": 2}]}'
```

The body is translated like a create body. The backend receives `PATCH /api/carts/cart_1`:

```json
{"items": [{"line_ref": "li_1", "sku": "item_monos_carryon", "title": "Monos Carry-On Pro suitcase", "unit_price": 26550, "qty": 2}]}
```

`line_items` replaces the cart's items. `buyer`, when sent, updates only the fields it contains. The client gets the repriced session. These fields changed; the rest match the create response:

```json
{
  "line_items": [
    {
      "id": "li_1",
      "item": {
        "id": "item_monos_carryon",
        "title": "Monos Carry-On Pro suitcase",
        "price": 26550
      },
      "quantity": 2,
      "totals": [
        {
          "amount": 53100,
          "type": "subtotal"
        }
      ]
    }
  ],
  "totals": [
    {
      "amount": 53100,
      "type": "subtotal"
    },
    {
      "amount": 5310,
      "type": "tax"
    },
    {
      "amount": 995,
      "type": "fulfillment"
    },
    {
      "amount": 59405,
      "type": "total"
    }
  ]
}
```

### 5. Complete the session

```bash
curl -X POST http://127.0.0.1:13900/v1/checkout/sessions/cart_1/complete \
  -H "Content-Type: application/json" \
  -d '{
    "payment_token": "tok_visa_4242",
    "payment_method": "google_pay",
    "billing_address": {
      "street_address": "1 George St",
      "address_locality": "Sydney",
      "address_region": "NSW",
      "postal_code": "2000",
      "address_country": "AU"
    }
  }'
```

`payment_method` must be the `id` of one of the session's payment handlers. The backend receives `POST /api/carts/cart_1/checkout`:

```json
{"gateway_token": "tok_visa_4242", "payment_method": "google_pay", "billing_addr": {"line1": "1 George St", "city": "Sydney", "state": "NSW", "zip": "2000", "country": "AU"}}
```

It places order `ord_1` and answers with the closed cart. The client gets the completed session with its order. The `complete` link is gone. The payment token, billing address and payment status stay in the backend.

```json
{
  "id": "cart_1",
  "status": "completed",
  "currency": "USD",
  "buyer": {
    "email": "e.beckett@example.com",
    "first_name": "Elisa",
    "last_name": "Beckett"
  },
  "line_items": [
    {
      "id": "li_1",
      "item": {
        "id": "item_monos_carryon",
        "title": "Monos Carry-On Pro suitcase",
        "price": 26550
      },
      "quantity": 2,
      "totals": [
        {
          "amount": 53100,
          "type": "subtotal"
        }
      ]
    }
  ],
  "payment": {
    "handlers": [
      {
        "id": "google_pay",
        "version": "2026-01-11",
        "name": "com.google.pay",
        "config": {
          "merchant_id": "demo-merchant-123"
        }
      },
      {
        "id": "shop_pay",
        "version": "2026-01-11",
        "name": "dev.shopify.shop_pay",
        "config": {
          "merchant_id": "demo-merchant-123"
        }
      }
    ]
  },
  "totals": [
    {
      "amount": 53100,
      "type": "subtotal"
    },
    {
      "amount": 5310,
      "type": "tax"
    },
    {
      "amount": 995,
      "type": "fulfillment"
    },
    {
      "amount": 59405,
      "type": "total"
    }
  ],
  "order": {
    "id": "ord_1",
    "confirmation_number": "ORD-1001",
    "status": "PROCESSING",
    "created_at": "2026-09-25T23:25:09Z"
  },
  "links": [
    {
      "url": "/v1/checkout/sessions/cart_1",
      "type": "self"
    }
  ],
  "ucp": {
    "version": "2026-01-11"
  }
}
```

### Errors

An unknown session reaches the backend, which answers `404` with `{"error": {"code": "cart_not_found", ...}}`. The client gets `404` and a UCP error message:

```bash
curl http://127.0.0.1:13900/v1/checkout/sessions/cart_404
```

```json
{"messages":[{"type":"error","code":"cart_not_found","content":"cart cart_404 does not exist"}],"ucp":{"version":"2026-01-11"}}
```

A method the route does not allow is refused before it is translated or forwarded:

```bash
curl -i -X DELETE http://127.0.0.1:13900/v1/checkout/sessions/cart_1
# HTTP/1.1 405 Method Not Allowed
```

## Automated tests

`htest run ucp-checkout` starts `commerce-server.py` and Harmony, then runs the cases in `test.toml`. They check the profile, a create, a backend `404` and three refused methods. `hooks/tests.sh` then runs the whole session flow (create, get, update, complete, get) using the session id from the create response. It checks each response is UCP-shaped with no backend-only field. It checks the exact backend request the stand-in logged for every forwarded case, and that the refused requests never reached it. It also checks the Harmony log for the method policy denials and for JOLT transform failures.

## JOLT Transforms

Harmony calls every spec with `{"data": <body>, "context": {...}}` and uses the output's `data` as the new body. A request transform can also set `context.target_details.uri` to change the backend path.

| File | Side | Used by | What it does |
|---|---|---|---|
| `profile_request.json` | request | profile | Sets the backend path to `/api/merchant`; the body stays empty |
| `merchant_to_ucp_profile.json` | response | profile | Builds the UCP profile and business block from the merchant record |
| `ucp_session_create_to_cart.json` | request | create | `line_items` and `buyer` become `items` and `customer`; path `/api/carts` |
| `ucp_session_to_cart.json` | request | get, update | Same body mapping; path `/api/carts/{id}` from the request URI |
| `ucp_complete_to_checkout.json` | request | complete | Payment fields and billing address become the backend checkout body; path `/api/carts/{id}/checkout` |
| `cart_to_ucp_session.json` | response | create, get, update, complete | Backend cart becomes a UCP checkout session; backend error becomes a UCP error message |

Field mapping between the backend cart and the UCP session:

| Backend cart | UCP session |
|---|---|
| `cart_id` | `id` |
| `state` `OPEN` / `ORDERED` | `status` `ready_for_complete` / `completed` |
| `currency_code` | `currency` |
| `customer.email`, `fname`, `lname` | `buyer.email`, `first_name`, `last_name` |
| `items[].line_ref`, `sku`, `title`, `unit_price`, `qty`, `line_total` | `line_items[].id`, `item.id`, `item.title`, `item.price`, `quantity`, `totals[0].amount` |
| `pricing.subtotal_cents`, `tax_cents`, `shipping_cents`, `total_cents` | `totals[]` of type `subtotal`, `tax`, `fulfillment`, `total` |
| `payment_providers[].code`, `merchant_ref` | `payment.handlers[].id` (and `name`), `config.merchant_id` |
| `order.order_id`, `order_number`, `order_status`, `placed_at` | `order.id`, `confirmation_number`, `status`, `created_at` |
| `error.code`, `message` | `messages[0].code`, `content` |

The specs work within the limits of harmony-jolt 0.7.0. Values that contain dots (URLs, `com.google.pay`) are staged in a `consts` block with `default` and placed by `shift`, because shift literals cannot contain dots. Arrays are built by `shift` with explicit indexes, because `default` turns array literals into objects.

## Files

```
pipelines/ucp-checkout/
├── config.toml                          # Network, backend and target
├── commerce-server.py                   # Local commerce backend stand-in
├── README.md                            # This file
├── test.toml                            # htest cases
├── hooks/
│   └── tests.sh                         # Session flow and backend request checks
├── pipelines/
│   ├── profile.toml                     # GET /.well-known/ucp/profile
│   ├── checkout-create.toml             # POST /v1/checkout/sessions
│   ├── checkout-session.toml            # GET and PATCH /v1/checkout/sessions/{id}
│   └── checkout-complete.toml           # POST /v1/checkout/sessions/{id}/complete
└── transforms/
    ├── profile_request.json
    ├── merchant_to_ucp_profile.json
    ├── ucp_session_create_to_cart.json
    ├── ucp_session_to_cart.json
    ├── ucp_complete_to_checkout.json
    └── cart_to_ucp_session.json
```

## Customization

### Using your own commerce backend
Point `[targets.commerce_backend]` in `config.toml` at your system. Change the backend paths in the request transforms and the field names in both directions to match its API.

### Changing the business profile
The business block comes from the backend's merchant record. The advertised services and capabilities are staged in `transforms/merchant_to_ucp_profile.json`. Update the `endpoint` there when Harmony is reachable at another address.

### Adding payment handlers
Add the provider to the backend's payment providers. Add its UCP handler name to the `consts` block in `transforms/cart_to_ucp_session.json` under the provider code, and add the code to the `google_pay|shop_pay` match.

## Production Considerations

The stand-in keeps carts in memory and does not charge anything. A production deployment also needs:

1. **Authentication** for UCP clients, for example OAuth 2.0 for identity linking
2. **A real payment gateway** behind the backend checkout call
3. **Tax and shipping services** in place of the stand-in's fixed rates
4. **Input validation** at the gateway for required UCP fields
5. **Rate limiting** with a `rate_limit` policy rule
