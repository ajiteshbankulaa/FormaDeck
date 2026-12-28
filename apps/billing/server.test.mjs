// SPDX-License-Identifier: MPL-2.0
import {test} from "node:test";
import assert from "node:assert/strict";
import {billing,sandbox} from "./server.mjs";
import {once} from "node:events";

test("rejects live keys",()=>assert.throws(()=>sandbox("sk_live_example")));
test("sandbox checkout pins price and verifies payment with Stripe",async t=>{
  let paid = false;
  const server = billing({checkout:{sessions:{
    create:async body=>{
      assert.equal(body.line_items[0].price_data.unit_amount,1200);
      return {livemode:false,url:"https://checkout.stripe.com/test"};
    },
    retrieve:async()=>({mode:"subscription",livemode:false,status:"complete",currency:"usd",
      amount_total:1200,payment_status:paid?"paid":"unpaid",subscription:{status:"active"}})
  }}}).listen(4242,"127.0.0.1");
  await once(server,"listening");
  t.after(()=>server.close());
  const origin="http://127.0.0.1:4242";
  const checkout=headers=>fetch(origin+"/checkout",{method:"POST",redirect:"manual",headers});
  assert.equal((await checkout({})).status,403);
  assert.equal((await checkout({origin})).status,303);
  const verify=()=>fetch(origin+"/return?id=cs_test_123");
  assert.equal((await verify()).status,409);
  paid=true;
  assert.equal((await verify()).status,200);
});
