import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { Script } from "node:vm";
import { parseHTML } from "linkedom";

const panel = new Script(readFileSync("panel.js", "utf8"), { filename: "panel.js" });
const row = { label: "Sign in", detail: "Session restored", status: "passed" };
const report = { kind: "report", title: "Smoke test", rows: [row] };

function render(payload, lang = "en-US") {
  const forbidden = [];
  function block() {
    forbidden.push("blocked");
    throw Error("Offline panel cannot use the network or compile scripts");
  }
  const guards = {
    fetch: block, WebSocket: block, XMLHttpRequest: block,
    Function: new Proxy(Function, { construct: block, apply: block }),
  };
  const { window, document } = parseHTML(
    '<!doctype html><html><body><div id="root"><p>Summary</p></div></body></html>',
    guards,
  );
  document.documentElement.lang = lang;
  const root = document.getElementById("root");
  if (payload !== undefined) {
    root.dataset.payload = typeof payload === "string" ? payload : JSON.stringify(payload);
  }
  for (const [name, guard] of Object.entries(guards)) {
    assert.equal(window[name], guard, "guard window." + name);
    assert.equal(document.defaultView[name], guard, "guard document.defaultView." + name);
  }
  panel.runInNewContext({
    window, document, console, navigator: window.navigator, performance, setTimeout, clearTimeout,
    queueMicrotask, structuredClone, ...guards,
  }, { contextCodeGeneration: { strings: false, wasm: false } });
  assert.deepEqual(forbidden, [], "render must not attempt network access or dynamic code");
  return root;
}

// Four checks exercise all states. The summary counts two passes, one failure
// and one untested item. Localize the chrome without translating host text.
test("renders a bilingual, explicitly simulated smoke report", () => {
  const mixed = { ...report, rows: [
    row, { ...row, status: "failed" }, { ...row, status: "uncovered" }, row,
  ] };
  for (const [lang, mock, labels] of [
    ["zh-CN", "模拟数据", ["通过", "失败", "未覆盖"]],
    ["en-US", "Mock data", ["Passed", "Failed", "Uncovered"]],
  ]) {
    const root = render(mixed, lang);
    assert.ok(root.textContent.includes(mock), "simulation label must remain visible");
    assert.equal(root.querySelector("h1")?.textContent, report.title, "preserve title");
    assert.deepEqual([...root.querySelectorAll("dt")].map(el => el.textContent), labels,
      "show each status explicitly");
    assert.deepEqual([...root.querySelectorAll("dd")].map(el => el.textContent), ["2", "1", "1"],
      "uncovered items must not count as passed or failed");
    assert.deepEqual([...root.querySelectorAll("li .status")].map(el => el.textContent),
      [labels[0], labels[1], labels[2], labels[0]], "preserve row order and translated statuses");
    assert.ok(!root.textContent.includes("Summary"), "replace the fallback after success");
  }
});

// No rows means no verdict. Render a localized empty state with the simulation label.
test("empty reports contain no success or failure counts", () => {
  const root = render({ ...report, rows: [] }, "zh");
  assert.match(root.textContent, /模拟数据/, "label the empty fixture");
  assert.match(root.textContent, /暂无检查结果/, "explain absence of results");
  assert.equal(root.querySelector("li, dl"), null, "omit the results list and counts");
});

// Embed HTML, Markdown, and OpenUI fragments in the report fields and verify that
// the built panel displays the original text, including newlines, without actions.
test("payload cannot add markup, links, scripts or OpenUI expressions", () => {
  const detail = '<img src=x onerror=alert(1)>\nroot = Button("go", @Run(x))\n[a](https://example.org)';
  const root = render({ ...report, rows: [{ ...row, label: "<button>", detail }] });
  assert.ok(root.querySelector("li")?.textContent.includes(detail), "preserve literal details");
  assert.ok(root.querySelector("li")?.textContent.includes("<button>"), "preserve literal label");
  assert.equal(root.querySelector("a, button, img, input, form, iframe, script, [onclick]"), null,
    "do not mount interactive elements or scripts");
});

// Host accepts 96, 120 and 600 Unicode scalar values and 40 rows. Use non-BMP
// characters so that an accidental UTF-16 length check rejects this valid fixture.
test("accepts host boundaries including long unbroken text", () => {
  const full = { ...row, label: "L".repeat(120), detail: "📦".repeat(600) };
  const payload = { ...report, title: "测".repeat(96), rows: [full, ...Array(39).fill(row)] };
  assert.ok(Buffer.byteLength(JSON.stringify(payload)) <= 32 * 1024, "respect host byte cap");
  const root = render(payload);
  assert.equal(root.querySelectorAll("li").length, 40, "keep every check");
  assert.ok(root.querySelector("li")?.textContent.includes(full.detail), "do not truncate details");
});

// Missing, malformed, oversized and unknown data must leave the original DOM intact.
// Exceed each limit by one scalar or one row, and also try an unregistered action.
test("invalid input preserves the native summary", () => {
  for (const payload of [
    undefined, "{", { ...report, kind: "button" }, { ...report, title: "" },
    { ...report, title: "A".repeat(97) }, { ...report, rows: Array(41).fill(row) },
    ...[{ label: "" }, { label: "  " }, { label: "A".repeat(121) }, { detail: "A".repeat(601) },
      { label: "A\nB" }, { detail: "a\0" }, { status: "skip" }, { detail: 4 }, { action: "run" }].map(fields =>
      ({ ...report, rows: [{ ...row, ...fields }] })),
  ]) {
    const root = render(payload);
    assert.equal(root.innerHTML, "<p>Summary</p>", "reject malformed or unsupported input");
  }
});

// Compare the same three options in both locales. Preserve names, line breaks
// and recommendation order without inheriting smoke counters or progress bars.
test("comparison lists trade-offs with localized, read-only recommendations", () => {
  const rows = ["preferred", "alternative", "deferred"].map((status, index) => ({
    label: "Plan " + index, detail: "Fast\nCosts 2 days\n" + "X".repeat(340), status,
  }));
  for (const [lang, states] of [
    ["zh-CN", ["推荐", "备选", "暂缓"]], ["en", ["Preferred", "Alternative", "Deferred"]],
  ]) {
    const root = render({ kind: "comparison", title: "Choices", rows }, lang);
    assert.equal(root.querySelector("h1")?.textContent, "Choices", "show comparison title");
    assert.deepEqual([...root.querySelectorAll("li .status")].map(el => el.textContent), states,
      "render all recommendation labels in host order");
    assert.equal(root.querySelector("li p")?.textContent, rows[0].detail, "keep full trade-offs");
    assert.equal(root.querySelector("dl, progress, a, button, [style]"), null,
      "no smoke counts, progress bar, action or inline styling");
  }
});

// Two of four rows are done. Verify the numeric count, native progress value
// and localized item states. Neither an active nor a pending item contributes.
test("progress counts only finished items and never uses an inline width", () => {
  const rows = ["done", "done", "active", "pending"].map(status => ({ ...row, status }));
  for (const [lang, states] of [
    ["zh", ["已完成", "已完成", "进行中", "待开始"]],
    ["en", ["Done", "Done", "In progress", "Pending"]],
  ]) {
    const root = render({ kind: "progress", title: "Checklist", rows }, lang);
    const bar = root.querySelector("progress");
    assert.equal(bar?.getAttribute("value"), "2", "count two completed items");
    assert.equal(bar?.getAttribute("max"), "4", "include all four items in total");
    assert.match(root.textContent, /2\s*\/\s*4/, "display the counts as text");
    assert.deepEqual([...root.querySelectorAll("li .status")].map(el => el.textContent), states,
      "localize item states");
    assert.equal(root.querySelector("dl, a, button, [style]"), null, "use only static CSS");
  }
});

// Without rows there is no verdict, ratio or implied progress. Both new kinds
// keep the title and mock badge and explain exactly which data is missing.
test("empty comparison and progress panels retain their mock labels", () => {
  for (const [kind, message] of [["comparison", "暂无可比较的方案"], ["progress", "暂无进度记录"]]) {
    const root = render({ kind, title: "Preview", rows: [] }, "zh");
    assert.equal(root.querySelector("h1")?.textContent, "Preview", "keep title");
    assert.match(root.textContent, /模拟数据/, "keep mock label");
    assert.equal(root.querySelector(".empty")?.textContent, message, "use kind-specific copy");
    assert.equal(root.querySelector("progress, li, dl"), null, "no misleading empty ratio");
  }
});

// Inject a status belonging to each of the two other panels. Reject the whole
// message instead of presenting partial or misleading totals.
test("status sets are isolated by panel kind", () => {
  for (const [kind, valid, foreign] of [
    ["report", "passed", ["active", "preferred"]],
    ["comparison", "preferred", ["done", "failed"]],
    ["progress", "pending", ["alternative", "uncovered"]],
  ]) {
    for (const status of foreign) {
      const rows = [{ ...row, status: valid }, { ...row, status }];
      const root = render({ kind, title: "No", rows });
      assert.equal(root.innerHTML, "<p>Summary</p>", "preserve fallback on cross-kind states");
    }
  }
});

// Production assets must omit the SDK's optional Node telemetry and development
// tools entirely, including code that is otherwise unreachable in WKWebView.
test("offline bundle omits network and development integrations", () => {
  const script = readFileSync("panel.js", "utf8");
  const integrations = ["OPENUI_POSTHOG", "node:child_process", "fetch(", "XMLHttpRequest",
    "new WebSocket", "sendBeacon", "openui.devtools", "import("];
  assert.deepEqual(integrations.filter(name => script.includes(name)), [],
    "keep SDK telemetry, devtools and network integrations out of the bundle");
});
