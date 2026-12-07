import assert from "node:assert/strict";
import test from "node:test";
import { testDocument } from "./test-document.mjs";
import { createUpdateModel, showUpdateDialog } from "./dialogs-updater.mjs";

test("retry repeats the failed operation and keeps the checked tag", async () => {
  const calls = [];
  const responses = [
    new Error("[retryable] HTTP 503"),
    { update_available: true, can_self_update: true, tag_name: "v0.1.8" },
    new Error("[retryable] connection reset"),
    { updated_version: "0.1.8", restarting: true },
  ];
  const model = createUpdateModel(async (command, args) => {
    calls.push([command, args]);
    const response = responses.shift();
    if (response instanceof Error) throw response;
    return response;
  });
  await assert.rejects(model.check());
  assert.equal(model.retryAction, "check");
  assert.equal(model.error, "HTTP 503");
  await model[model.retryAction]();
  await assert.rejects(model.apply());
  assert.equal(model.retryAction, "apply");
  await model[model.retryAction]();
  assert.equal(model.retryAction, null);
  assert.deepEqual(calls, [
    ["check_for_updates", {}], ["check_for_updates", {}],
    ["apply_update", { tag_name: "v0.1.8" }], ["apply_update", { tag_name: "v0.1.8" }],
  ]);
});

test("checksum errors keep their detail and do not offer a network retry", async () => {
  const model = createUpdateModel(async (command) => {
    if (command === "apply_update") throw new Error("SHA-256 mismatch");
    return { update_available: true, can_self_update: true };
  });
  await model.check();
  await assert.rejects(model.apply());
  assert.equal(model.retryAction, null);
  assert.equal(model.error, "SHA-256 mismatch");
});

test("dialog shows a single retry action and renders byte and verification progress", async () => {
  const doc = testDocument();
  const get = (id) => doc.getElementById("upd-" + id);
  let progress;
  let checks = 0;
  let applies = 0;
  const invoke = async (command) => {
    if (command === "check_for_updates") {
      if (++checks === 1) throw new Error("[retryable] HTTP 503");
      return { update_available: true, can_self_update: true, tag_name: "v0.1.8" };
    }
    if (++applies === 1) throw new Error("[retryable] reset");
    progress({ stage: "downloading", downloaded_bytes: 10, total_bytes: 20 });
    assert.match(get("progress-text").textContent, /10 B \/ 20 B, 50%/);
    progress({ stage: "verified", message: "SHA-256 OK" });
    assert.equal(get("progress-text").textContent, "SHA-256 OK");
    return { restarting: true };
  };
  showUpdateDialog({ doc, invoke, subscribeProgress(fn) { progress = fn; } });
  for (const action of ["check", "apply"]) {
    await get(action).click();
    assert.equal(get("retry").hidden, false);
    assert.equal(get("apply").hidden, true);
    assert.equal(get("check").hidden, true);
    await get("retry").click();
    assert.equal(get("retry").hidden, true);
  }
  assert.equal(checks, 2);
  assert.equal(applies, 2);
});
