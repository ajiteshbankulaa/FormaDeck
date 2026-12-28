import assert from "node:assert/strict";
import crypto from "node:crypto";
import test from "node:test";
import { mintLicenseToken, verifyStripeSignature } from "./server.mjs";

test("mints valid fdlic_v1 token format", () => {
  const secret = "test-secret";
  const token = mintLicenseToken({ tier: "pro", email: "a@b.com", seats: 1 }, secret);
  const parts = token.split(".");
  assert.equal(parts.length, 3);
  assert.equal(parts[0], "fdlic_v1");
  const expected = crypto.createHash("sha256").update(`${secret}.${parts[1]}`).digest("hex");
  assert.equal(parts[2], expected);
});

test("verifies valid Stripe-Signature header and rejects tampered body", () => {
  const secret = "whsec_test_123";
  const ts = Math.floor(Date.now() / 1000);
  const body = JSON.stringify({ id: "evt_1", type: "checkout.session.completed" });
  const sig = crypto.createHmac("sha256", secret).update(`${ts}.${body}`).digest("hex");
  assert.equal(verifyStripeSignature(body, `t=${ts},v1=${sig}`, secret), true);
  assert.equal(verifyStripeSignature(`${body}!`, `t=${ts},v1=${sig}`, secret), false);
});
