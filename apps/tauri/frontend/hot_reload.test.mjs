// v0.1.8 Track C: differential ERB hot reload (docs/V0_1_8_CONTRACTS.md §3.5, §7 C).
import test from "node:test";
import assert from "node:assert/strict";

import { createSessionController, erbReloadMessage } from "./session-controller.mjs";

function fakeTimers() {
  let now = 0;
  let seq = 0;
  const pending = new Map();
  const add = (f, ms, every) => { pending.set(++seq, { f, at: now + ms, every }); return seq; };
  return {
    setTimeout: (f, ms) => add(f, ms, null),
    setInterval: (f, ms) => add(f, ms, ms),
    clearTimeout: (id) => pending.delete(id),
    clearInterval: (id) => pending.delete(id),
    now: () => now,
    advance(ms) {
      const end = now + ms;
      for (;;) {
        const next = [...pending].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (!next) break;
        const [id, timer] = next;
        now = timer.at;
        if (timer.every == null) pending.delete(id); else timer.at += timer.every;
        timer.f();
      }
      now = end;
    },
  };
}

const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const input = (over = {}) => ({ id: 7, input_type: "IntValue", need_value: true, one_input: false, timelimit: -1, ...over });
const snapshot = (over = {}) => ({
  epoch: 3, loaded: true, running: false, quit: false, title: "A", lines: [], warnings: [], pending_input: input(), ...over,
});
const report = (over = {}) => ({
  requested: "differential", outcome: "no_changes", fallback_reason: null, changed_files: [], changed_files_omitted: 0,
  swapped_functions: [], blocking_functions: [], warning_count: 0, elapsed_ms: 1, ...over,
});

function controller(handlers, options = {}) {
  const calls = [];
  const timers = fakeTimers();
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    const handler = handlers[cmd];
    return typeof handler === "function" ? handler(args) : handler;
  };
  const ctrl = createSessionController({ invoke, timers, listen: null, ...options });
  return { ctrl, calls, timers };
}

test("every outcome and fallback reason has its notification", () => {
  assert.equal(erbReloadMessage(report({ outcome: "differential", swapped_functions: ["A", "B"] })),
    "ERB を差分再読込しました（2 関数を更新）");
  assert.equal(erbReloadMessage(report()), "変更されたファイルはありません");
  assert.equal(erbReloadMessage(report({ fallback_reason: "parse_error" })),
    "再読込を中止しました: 変更後の ERB にエラーがあります（現在の状態を維持）");
  assert.equal(erbReloadMessage(report({ outcome: "full_reboot", fallback_reason: "requested" })), "ゲームを再起動しました");

  const reasons = {
    erh_changed: "ERH が変更されました",
    csv_changed: "CSV が変更されました",
    config_changed: "設定ファイルが変更されました",
    file_set_changed: "ERB ファイルが追加・削除されました",
    declaration_changed: "#DIM などの宣言が変更されました",
    chara_data_changed: "CHARADATA 定義が変更されました",
    signature_changed: "関数の定義（引数・属性）が変更されました: F, $&",
    private_dim_changed: "関数内 #DIM が変更されました: F, $&",
    active_frame: "実行中の関数が変更されました: F, $&",
    not_running: "ゲームが実行されていません",
    internal: "内部エラー",
  };
  for (const [reason, text] of Object.entries(reasons)) {
    const message = erbReloadMessage(report({ outcome: "full_reboot", fallback_reason: reason, blocking_functions: ["F", "$&"] }));
    assert.equal(message, `差分再読込できないため再起動しました: ${text}`, reason);
  }
});

test("reasons that list functions leave no dangling colon when the list is missing or empty", () => {
  const bare = {
    signature_changed: "関数の定義（引数・属性）が変更されました",
    private_dim_changed: "関数内 #DIM が変更されました",
    active_frame: "実行中の関数が変更されました",
  };
  for (const [reason, text] of Object.entries(bare)) {
    for (const blocking of [undefined, null, [], [""], ["  "], "SHOP"]) {
      const message = erbReloadMessage(report({ outcome: "full_reboot", fallback_reason: reason, blocking_functions: blocking }));
      assert.equal(message, `差分再読込できないため再起動しました: ${text}`, `${reason} / ${JSON.stringify(blocking)}`);
      assert.doesNotMatch(message, /[:：]\s*$/);
    }
  }
  // Blank names are skipped inside a real list.
  assert.equal(erbReloadMessage(report({ outcome: "full_reboot", fallback_reason: "active_frame", blocking_functions: ["SHOP", " ", "EVENT"] })),
    "差分再読込できないため再起動しました: 実行中の関数が変更されました: SHOP, EVENT");
});

test("reloadErb sends the mode and applies result.snapshot", async () => {
  const { ctrl, calls } = controller({
    reload_erb: ({ mode }) => ({
      snapshot: snapshot({ title: mode ?? "default", epoch: mode === "full" ? 4 : 3 }),
      report: report({ outcome: mode === "full" ? "full_reboot" : "differential", swapped_functions: ["F"] }),
    }),
  });
  ctrl.applySnapshot(snapshot());

  const first = await ctrl.reloadErb();
  assert.deepEqual(calls.at(-1), ["reload_erb", {}]);
  assert.equal(ctrl.state.snapshot.title, "default");
  assert.equal(ctrl.state.epoch, 3);
  assert.equal(ctrl.state.pending.id, 7);
  assert.equal(ctrl.state.busy, false);
  assert.equal(first.message, "ERB を差分再読込しました（1 関数を更新）");

  const second = await ctrl.reloadErb("full");
  assert.deepEqual(calls.at(-1), ["reload_erb", { mode: "full" }]);
  assert.equal(ctrl.state.snapshot.title, "full");
  assert.equal(ctrl.state.epoch, 4);
  assert.equal(second.report.outcome, "full_reboot");
  ctrl.dispose();
});

test("a kept program keeps the running input time limit; a reboot restarts it", async () => {
  const pending_input = input({ timelimit: 1000, display_time: true });
  for (const [outcome, remaining] of [["differential", 400], ["no_changes", 400], ["full_reboot", 1000]]) {
    const { ctrl, calls, timers } = controller({
      reload_erb: { snapshot: snapshot({ pending_input }), report: report({ outcome }) },
      submit_timeout: { epoch: 3, events: [], warnings: [] },
    });
    ctrl.applySnapshot(snapshot({ pending_input }));
    timers.advance(600);
    await ctrl.reloadErb();
    assert.equal(ctrl.state.countdown.remainingMs, remaining, outcome);
    timers.advance(remaining - 1);
    await flush();
    assert.equal(calls.filter(([cmd]) => cmd === "submit_timeout").length, 0, outcome);
    timers.advance(1);
    await flush();
    assert.equal(calls.filter(([cmd]) => cmd === "submit_timeout").length, 1, outcome);
    ctrl.dispose();
  }
});

test("a failed reload leaves the controller usable", async () => {
  let fail = true;
  const { ctrl } = controller({
    reload_erb: () => {
      if (fail) throw new Error("session thread stopped");
      return { snapshot: snapshot({ title: "B" }), report: report() };
    },
  });
  ctrl.applySnapshot(snapshot());
  await assert.rejects(ctrl.reloadErb(), /session thread stopped/);
  assert.equal(ctrl.state.busy, false);
  fail = false;
  await ctrl.reloadErb();
  assert.equal(ctrl.state.snapshot.title, "B");
  ctrl.dispose();
});

test("the erb-reloaded event notifies, and dispose unlistens", async () => {
  const notices = [];
  let handler = null;
  let unlistened = 0;
  const listen = async (name, fn) => {
    assert.equal(name, "erb-reloaded");
    handler = fn;
    return () => { unlistened += 1; };
  };
  const { ctrl } = controller({}, { listen, onNotify: (n) => notices.push(n) });
  const payload = report({ outcome: "full_reboot", fallback_reason: "csv_changed" });
  handler({ payload });
  assert.deepEqual(notices, [{
    kind: "erb-reloaded", report: payload, message: "差分再読込できないため再起動しました: CSV が変更されました",
  }]);
  assert.equal(ctrl.state.lastReload, payload);
  ctrl.dispose();
  await flush();
  assert.equal(unlistened, 1);
});
