const ja = document.documentElement.lang === "ja";
const t = (en, jp) => ja ? jp : en;
const assetRoot = new URL(".", document.currentScript.src);
const menu = document.querySelector(".menu");
const nav = document.querySelector("#nav");

function setMenu(open) {
  nav.classList.toggle("open", open);
  menu.setAttribute("aria-expanded", String(open));
  if (open) nav.querySelector("a").focus({ preventScroll: true });
}
document.addEventListener("click", (event) => {
  setMenu(menu.contains(event.target) && !nav.classList.contains("open"));
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && nav.classList.contains("open")) {
    setMenu(false);
    menu.focus();
  }
});
document.addEventListener("focusin", (event) => {
  if (!event.target.closest("header")) setMenu(false);
});

function openAnchor() {
  const target = document.getElementById(location.hash.slice(1));
  if (target?.matches("details")) {
    target.open = true;
    target.scrollIntoView();
  }
}
window.addEventListener("hashchange", openAnchor);
openAnchor();

// Each example keeps its own draft. Offer a preset repair only when it
// won't overwrite any edits made by the reader.
const source = document.querySelector("#source");
const gutter = document.querySelector(".lines");
const output = document.querySelector(".output");
const fix = document.querySelector("#fix");
const buttons = [...document.querySelectorAll(".switcher button")];
const examples = [source.value, ...Array.from(document.querySelectorAll("template"), el => el.content.textContent)];
const drafts = examples.slice();
const repaired = [
  examples[0].replace("0..=12", "0..=11"),
  examples[1].replace(t("Draft | pay", "下書き | 決済"), t("Ready | pay", "支払待ち | 決済")),
  examples[2] + t("\n| Team | → | 20  |", "\n| チーム | → | 20 |"),
];
let current = 0;
let worker, delay, timeout, running;

function showLine(number) {
  const lines = source.value.split("\n");
  const start = lines.slice(0, number - 1).reduce((sum, line) => sum + line.length + 1, 0);
  source.focus();
  source.setSelectionRange(start, start + (lines[number - 1]?.length || 0));
  source.scrollTop = (number - 3) * parseFloat(getComputedStyle(source).lineHeight);
}

function append(parent, tag, text, className = "") {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = className;
  parent.append(node);
  return node;
}

function highlight(numbers, color) {
  const height = parseFloat(getComputedStyle(source).lineHeight);
  const padding = parseFloat(getComputedStyle(source).paddingTop);
  const bands = numbers.map(n => {
    const y = padding + height * (n - 1);
    return `linear-gradient(transparent ${y}px, ${color} ${y}px ${y + height}px, transparent ${y + height}px)`;
  });
  source.style.backgroundImage = bands.join(",");
}

function report([diagnostics, metrics]) {
  output.replaceChildren();
  output.scrollTop = 0;
  if (!diagnostics.length) {
    append(output, "strong", t("✓ No findings", "✓ 指摘なし"), "pass");
    if (source.value === repaired[current]) {
      const before = examples[current].split("\n");
      const index = source.value.split("\n").findIndex((line, i) => line !== before[i]);
      highlight([index + 1], "#deeedf");
      append(output, "p", [
        t("Only the second row now covers month 12. The discount is 10.", "12 か月目に当てはまるのは 2 行目だけです。割引率は 10 に決まります。"),
        t("An order can now move from Ready to Paid.", "支払待ちの注文から決済済に進めるようになりました。"),
        t("The new row sets the Team fee to 20. Every plan now has a price.", "チームの料金を 20 に設定しました。これで全プランの料金が決まります。"),
      ][current]);
      return;
    }
    if (metrics.normative || metrics.decisions || metrics.machines) {
      append(output, "p", t(
        `Normative statements: ${metrics.normative} · Decision tables: ${metrics.decisions} · State machines: ${metrics.machines}`,
        `規範文 ${metrics.normative} 件 · 判定表 ${metrics.decisions} 件 · 状態遷移 ${metrics.machines} 件`
      ));
    } else {
      append(output, "p", t("No requirements or models recognized. Try an example above.", "要件やモデルが見つかりません。上の例を試してみてください。"));
    }
    return;
  }

  const first = diagnostics.find(d => d.severity === "error") || diagnostics[0];
  highlight([first.line, ...(first.related || []).map(r => r.line)], "#ffe6db");
  for (const diag of diagnostics) {
    const row = append(output, "div", "", diag.severity);
    const code = append(row, "a", diag.code);
    code.href = new URL("../rules.html#" + diag.code.toLowerCase(), assetRoot);
    const line = append(row, "button", t("Line " + diag.line, diag.line + " 行目"));
    line.onclick = () => showLine(diag.line);
    append(row, "p", diag.message);
    for (const note of diag.notes) append(row, "p", note, "note");
    if (diag.help) append(row, "p", diag.help, "hint");
  }
  fix.hidden = source.value !== examples[current];
}

function stop() {
  clearTimeout(timeout);
  worker?.terminate();
  worker = null;
  running = false;
}
function error() {
  stop();
  output.textContent = t("Couldn’t check this spec. Try a smaller example or use the CLI. ", "検査できませんでした。短い例か CLI をお試しください。");
  append(output, "button", t("Retry", "再試行")).onclick = run;
}
function run() {
  clearTimeout(delay);
  if (!source.value.trim()) {
    output.textContent = t("Enter Markdown to start checking.", "Markdown を入力すると検査が始まります。");
    return;
  }
  try {
    const initial = !worker;
    if (initial) {
      worker = new Worker(new URL("check-worker.js", assetRoot));
      worker.onerror = error;
      worker.onmessage = ({ data }) => {
        running = false;
        clearTimeout(timeout);
        if (data) report(data);
        else error();
      };
    }
    timeout = setTimeout(error, initial ? 30000 : 8000);
    running = true;
    worker.postMessage({ source: source.value, ja });
  } catch {
    error();
  }
}
function update(wait = 0) {
  if (running) stop();
  clearTimeout(delay);
  drafts[current] = source.value;
  gutter.textContent = source.value.split("\n").map((_, i) => i + 1).join("\n");
  gutter.scrollTop = source.scrollTop;
  source.style.backgroundImage = "";
  fix.hidden = true;
  output.textContent = t("Checking…", "検査中…");
  delay = setTimeout(run, wait);
}
function load(text) {
  source.value = text;
  source.scrollTop = source.scrollLeft = 0;
  update();
}
buttons.forEach((button, index) => {
  button.onclick = () => {
    buttons.forEach(b => b.setAttribute("aria-pressed", String(b === button)));
    current = index;
    load(drafts[index]);
  };
});
source.onscroll = () => { gutter.scrollTop = source.scrollTop; };
source.oninput = () => update(360);
document.querySelector("#reset").onclick = () => load(examples[current]);
fix.onclick = () => {
  load(repaired[current]);
  source.scrollTop = source.scrollHeight;
};

// Keep the compiler off the critical path and load it only on approach.
const near = new IntersectionObserver(([entry]) => {
  if (!entry.isIntersecting) return;
  near.disconnect();
  if (!worker) update();
}, { rootMargin: "100px" });
near.observe(source);
