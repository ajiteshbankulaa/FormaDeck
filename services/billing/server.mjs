// SPDX-License-Identifier: LicenseRef-FormaDeck-Commercial
// Zero-dependency Stripe Checkout, Portal, and Webhook service for FormaDeck Open-Core.
// Runs on Node.js 20+ using native fetch and node:crypto.

import http from "node:http";
import crypto from "node:crypto";
import { pathToFileURL } from "node:url";

const PORT = Number(process.env.PORT || 8787);
const STRIPE_API = "https://api.stripe.com/v1";

function getSecret() {
  return process.env.FORMADECK_LICENSE_SECRET || "formadeck-dev-signing-key-change-in-prod";
}

export function mintLicenseToken({ tier, email = "", seats = 1, days = 35 }, secret = getSecret()) {
  if (tier !== "pro" && tier !== "team") {
    throw new Error(`Unsupported tier: ${tier}`);
  }
  const payload = {
    tier,
    email,
    seats: Math.max(1, Number(seats) || 1),
    expiresAtMs: Date.now() + days * 86_400_000,
  };
  const b64 = Buffer.from(JSON.stringify(payload), "utf8").toString("base64url");
  const sig = crypto.createHash("sha256").update(`${secret}.${b64}`).digest("hex");
  return `fdlic_v1.${b64}.${sig}`;
}

export function verifyStripeSignature(rawBody, header, webhookSecret, toleranceSecs = 300) {
  if (!header || !webhookSecret) return false;
  const parts = Object.fromEntries(
    header.split(",").map((kv) => {
      const idx = kv.indexOf("=");
      return idx === -1 ? [kv.trim(), ""] : [kv.slice(0, idx).trim(), kv.slice(idx + 1).trim()];
    }),
  );
  const ts = Number(parts.t);
  if (!Number.isFinite(ts) || !parts.v1) return false;
  if (Math.abs(Math.floor(Date.now() / 1000) - ts) > toleranceSecs) return false;
  const expected = crypto
    .createHmac("sha256", webhookSecret)
    .update(`${ts}.${rawBody}`)
    .digest("hex");
  const a = Buffer.from(expected, "hex");
  const b = Buffer.from(parts.v1, "hex");
  return a.length === b.length && crypto.timingSafeEqual(a, b);
}

function sendJson(res, status, data) {
  const body = JSON.stringify(data, null, 2);
  res.writeHead(status, {
    "Content-Type": "application/json",
    "Content-Length": Buffer.byteLength(body),
  });
  res.end(body);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
    req.on("error", reject);
  });
}

async function stripePost(path, params) {
  const key = process.env.STRIPE_SECRET_KEY;
  if (!key) throw new Error("STRIPE_SECRET_KEY is not configured");
  const res = await fetch(`${STRIPE_API}${path}`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${key}`,
      "Content-Type": "application/x-www-form-urlencoded",
    },
    body: new URLSearchParams(params).toString(),
  });
  const data = await res.json();
  if (!res.ok) {
    throw new Error(data?.error?.message || `Stripe request failed (${res.status})`);
  }
  return data;
}

export function createServer() {
  return http.createServer(async (req, res) => {
    try {
      const url = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);
      if (req.method === "GET" && url.pathname === "/health") {
        return sendJson(res, 200, { service: "formadeck-billing", status: "ok" });
      }

      if (req.method === "POST" && url.pathname === "/billing/checkout") {
        const raw = await readBody(req);
        const { tier = "pro", email = "", seats = 1 } = JSON.parse(raw || "{}");
        const priceId =
          tier === "team" ? process.env.STRIPE_PRICE_TEAM : process.env.STRIPE_PRICE_PRO;
        if (!priceId) return sendJson(res, 500, { error: `Price ID missing for tier '${tier}'` });
        const returnUrl = process.env.FORMADECK_APP_RETURN_URL || "https://formadeck.dev/billing/complete";
        const session = await stripePost("/checkout/sessions", {
          mode: "subscription",
          "line_items[0][price]": priceId,
          "line_items[0][quantity]": String(tier === "team" ? Math.max(2, Number(seats) || 5) : 1),
          success_url: `${returnUrl}?session_id={CHECKOUT_SESSION_ID}`,
          cancel_url: returnUrl,
          "metadata[tier]": tier,
          "metadata[seats]": String(tier === "team" ? Math.max(2, Number(seats) || 5) : 1),
          ...(email ? { customer_email: email } : {}),
        });
        return sendJson(res, 200, { id: session.id, url: session.url });
      }

      if (req.method === "POST" && url.pathname === "/billing/portal") {
        const raw = await readBody(req);
        const { customerId } = JSON.parse(raw || "{}");
        if (!customerId) return sendJson(res, 400, { error: "customerId required" });
        const returnUrl = process.env.FORMADECK_APP_RETURN_URL || "https://formadeck.dev/billing/complete";
        const portal = await stripePost("/billing_portal/sessions", {
          customer: customerId,
          return_url: returnUrl,
        });
        return sendJson(res, 200, { url: portal.url });
      }

      if (req.method === "POST" && url.pathname === "/billing/webhook") {
        const raw = await readBody(req);
        const sig = req.headers["stripe-signature"];
        const secret = process.env.STRIPE_WEBHOOK_SECRET || "";
        if (!verifyStripeSignature(raw, typeof sig === "string" ? sig : "", secret)) {
          return sendJson(res, 400, { error: "Invalid Stripe signature" });
        }
        const event = JSON.parse(raw);
        if (event.type === "checkout.session.completed") {
          const obj = event.data?.object || {};
          const tier = obj.metadata?.tier === "team" ? "team" : "pro";
          const seats = Number(obj.metadata?.seats || 1);
          const email = obj.customer_details?.email || obj.customer_email || "";
          const licenseToken = mintLicenseToken({ tier, email, seats });
          // Persist or email `licenseToken` to the customer in your production DB/mailer.
          return sendJson(res, 200, { received: true, issuedTier: tier, licenseToken });
        }
        if (
          event.type === "customer.subscription.updated" ||
          event.type === "customer.subscription.deleted"
        ) {
          return sendJson(res, 200, { received: true, handled: event.type });
        }
        return sendJson(res, 200, { received: true, ignored: event.type });
      }

      sendJson(res, 404, { error: "Not found" });
    } catch (err) {
      sendJson(res, 500, { error: err instanceof Error ? err.message : String(err) });
    }
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  createServer().listen(PORT, () => {
    console.log(`FormaDeck billing service listening on http://127.0.0.1:${PORT}`);
  });
}
