---
name: api-security-testing
description: REST/GraphQL APIs and the OWASP API Security Top 10 (BOLA/IDOR, broken authentication, excessive data exposure, mass assignment, security misconfiguration, etc.). Use when the user wants to pentest an API.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# API security testing with Strix

REST + GraphQL API testing, mapped to the OWASP API Security Top 10. Strix takes the
OpenAPI/Swagger spec or Postman collection as a first-class target.

## Peregrine wiring

- Engine: `caretaker_verification::vuln::StrixDriver` (or Cloud).
- First-class target: `-t ./openapi.yaml -t https://api.staging.example.com`.
- Auth: API key or OAuth via vaultwarden.

## OWASP API Security Top 10 coverage

| Category | Test focus |
|---|---|
| API1: Broken Object-Level Authorization | IDOR via parallel requests with swapped IDs |
| API2: Broken Authentication | JWT alg=none, weak secrets, token replay |
| API3: Broken Object-Property-Level Authorization | Mass assignment, excessive data exposure |
| API4: Unrestricted Resource Consumption | Rate limiting, page-size, query-cost |
| API5: Broken Function-Level Authorization | Admin endpoints accessible to non-admin |
| API6: Unrestricted Access to Sensitive Business Flows | Scraping, automation, hoarding |
| API7: Server-Side Request Forgery | URL-fetch params, webhook callbacks |
| API8: Security Misconfiguration | CORS, headers, debug endpoints |
| API9: Improper Inventory Management | Shadow APIs, deprecated versions |
| API10: Unsafe Consumption of APIs | Third-party API integrations |

## Out of scope

- Only test APIs the user owns or has explicit permission to test.