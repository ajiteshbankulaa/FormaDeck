// SPDX-License-Identifier: MPL-2.0
import { createServer } from "node:http";
import { pathToFileURL } from "node:url";
import Stripe from "stripe";

const host = "127.0.0.1:4242";
const base = "http://" + host;
export function sandbox(key) {
  if (!key?.startsWith("sk_test_")) throw new Error("Set STRIPE_SECRET_KEY to a sandbox key only.");
  return new Stripe(key);
}

export function billing(stripe) {
  return createServer(async (req, res) => {
    const send = (code, text) => {
      res.writeHead(code, {"Content-Type":"text/html; charset=utf-8","Cache-Control":"no-store",
        "Content-Security-Policy":"default-src 'none'; form-action 'self' https://checkout.stripe.com; frame-ancestors 'none'"});
      res.end("<title>FormaDeck billing</title><main><h1>FormaDeck Pro · Test mode</h1>" + text + "</main>");
    };
    if (req.headers.host !== host) return send(403,"Invalid host");
    const url = new URL(req.url, base);
    try {
      if (req.method === "GET" && url.pathname === "/") {
        return send(200,'<p>US$12 per month. Sandbox subscription only. No real charges or paid access.</p><form method="post" action="/checkout"><button>Continue to Stripe test checkout</button></form>');
      }
      if (req.method === "POST" && req.url === "/checkout") {
        if (req.headers.origin !== base) return send(403,"Invalid origin");
        const session = await stripe.checkout.sessions.create({
          mode: "subscription",
          line_items: [{quantity:1, price_data:{currency:"usd", unit_amount:1200,
            recurring:{interval:"month"}, product_data:{name:"FormaDeck Pro Sandbox"}}}],
          success_url: base + "/return?id={CHECKOUT_SESSION_ID}",
          cancel_url: base + "/"
        });
        if (session.livemode !== false || new URL(session.url).origin !== "https://checkout.stripe.com") throw new Error();
        res.writeHead(303,{Location:session.url});
        return res.end();
      }
      if (req.method === "GET" && url.pathname === "/return") {
        const id = url.searchParams.get("id");
        if (!/^cs_test_[a-zA-Z0-9]+$/.test(id ?? "")) return send(400,"Invalid test session");
        const s = await stripe.checkout.sessions.retrieve(id,{expand:["subscription"]});
        const verified = s.livemode === false && s.mode === "subscription" && s.status === "complete" &&
          s.payment_status === "paid" && s.subscription?.status === "active" && s.currency === "usd" && s.amount_total === 1200;
        return verified ? send(200,"Sandbox subscription verified. You can return to FormaDeck.") : send(409,"Test payment not confirmed.");
      }
      send(404,"Unknown billing route");
    } catch {
      send(502,"Stripe sandbox unavailable. Check your test credentials.");
    }
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  billing(sandbox(process.env.STRIPE_SECRET_KEY)).listen(4242,"127.0.0.1",()=>console.log(base));
}
