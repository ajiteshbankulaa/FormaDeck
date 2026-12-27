# FormaDeck Billing Service (Commercial)

Zero-dependency Node.js 20+ server that connects **Stripe Checkout**, **Customer Portal**, and **Webhooks** to FormaDeck's offline-capable `fdlic_v1` license tokens.

## Endpoints
- `GET /health` — health check
- `POST /billing/checkout` — creates a Stripe Checkout subscription session (`{ tier: "pro" | "team", email?, seats? }`)
- `POST /billing/portal` — creates a Stripe Customer Portal session (`{ customerId }`)
- `POST /billing/webhook` — verifies `Stripe-Signature` and mints signed `fdlic_v1` license tokens on `checkout.session.completed`

## Local setup
```bash
cp .env.example .env
# Fill in Stripe keys & price IDs from your Stripe Dashboard
npm test
npm start
```
