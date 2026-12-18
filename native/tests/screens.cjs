/* Run from native with playwright-core and Chrome. No desktop capture. */
const { chromium } = require("playwright-core"),
  fs = require("node:fs"),
  path = require("node:path"),
  { pathToFileURL } = require("node:url"),
  assert = require("node:assert/strict");
const out = path.resolve("../dist/preview"),
  { turns } = require("./acp-sample.json");
const shot = (p) => path.join(out, p + ".png");
const fixture = {
  permissions: { mic: true, keys: true, ax: false, screen: false },
  agy: true,
  whisper: true,
  local: ["Models/ggml-base.bin"],
  models: [],
  busy: false,
  notice: "",
  session: { id: "demo-013", used: 1106, size: 1048576, turns: 1 },
  config: {
    key: "fn",
    handsfree: "",
    provider: "helium",
    mode: "clean",
    language: "auto",
    skills: [
      "Залишай назви застосунків мовою оригіналу.",
      "Пиши короткі команди в лапках.",
    ],
    terms: ["Golos", "Codex", "OpenRouter", "Dopomogai"],
    pairs: [["Хеліум", "Helium"]],
    learn: "suggest",
    history: true,
    continuous: true,
    restore: true,
    context: false,
    screen: false,
    retain: false,
    handover: false,
    corner: false,
    sensitivity: 1,
    idle: 90,
    turns: 12,
    model: "",
  },
  suggestions: [
    { pair: ["Тауер сіт", "Tower seat"], examples: [1, 1797588120000] },
  ],
  rows: [turns[0], turns.at(-3), null, turns.at(-1)].map((r, i) =>
    r
      ? {
          app: ["Нотатки", "Slack", "", "Codex"][i],
          status: "sample",
          provider: "helium",
          mode: i === 3 ? "ai" : "clean",
          id: 1797588000000 + i * 120000,
          ms: r.seconds * 1000,
          text: i === 1 ? "Що там із тауерсіт?" : r.result,
          edit: i === 1 ? r.result : "",
          edit_source: i === 1 ? "thread" : "",
          session: i === 3 ? "demo-013" : "demo-012",
        }
      : { status: "compact" },
  ),
};
(async () => {
  fs.mkdirSync(out, { recursive: true });
  const browser = await chromium.launch({
    executablePath:
      process.env.CHROME ||
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    headless: true,
  });
  try {
    let p = await browser.newPage({
      viewport: { width: 960, height: 660 },
      deviceScaleFactor: 2,
      timezoneId: "Europe/Kyiv",
    });
    let errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    await p.addInitScript(() => {
      window.events = [];
      window.webkit = {
        messageHandlers: {
          golos: { postMessage: (m) => window.events.push(JSON.parse(m)) },
        },
      };
    });
    await p.goto(pathToFileURL(path.resolve("ui/index.html")).href);
    await p.evaluate((f) => {
      demo = true;
      receive(f);
    }, fixture);
    const click = (a) =>
      p
        .locator('[data-a="' + a + '"]')
        .first()
        .click({ timeout: 2200 });
    for (let width of [960, 790]) {
      await p.setViewportSize({ width, height: width === 960 ? 660 : 550 });
      for (let name of [
        "setup",
        "thread",
        "providers",
        "dictionary",
        "skills",
        "settings",
      ]) {
        await click(name);
        assert.equal(
          await p.evaluate(
            () =>
              document.querySelector("main").scrollWidth <=
              document.querySelector("main").clientWidth + 1,
          ),
          true,
          name + " layout " + width,
        );
        if (width === 960)
          await p.screenshot({ path: shot(name), animations: "disabled" });
      }
    }
    await click("skills");
    await p.locator('[data-id="exact"]').click();
    await click("save");
    assert.equal((await p.evaluate(() => events.at(-1))).config.mode, "exact");
    await click("thread");
    await click("fix");
    await p.locator("#edited").fill("Виправлений текст");
    await click("confirm");
    assert.equal(
      (await p.evaluate(() => events.at(-1))).text,
      "Виправлений текст",
    );
    await click("dictionary");
    await click("approve");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "approve");
    await click("providers");
    for (let id of [
      "local",
      "openrouter",
      "openai",
      "gemini",
      "deepgram",
      "helium",
    ])
      await p.locator('[data-id="' + id + '"]').click();
    await click("settings");
    await p.selectOption("#key", "ca:k");
    await p.selectOption("#handsfree", "ca:k");
    await click("save");
    assert.ok(await p.locator("dialog[open]").count());
    await click("cancel");
    await p.selectOption("#handsfree", "f13");
    await click("save");
    const saved = (await p.evaluate(() => events.at(-1))).config;
    assert.equal(saved.key, "ca:k");
    assert.equal(saved.handsfree, "f13");
    await click("dictionary");
    assert.ok(await p.getByText(/Виправлено в треді/).count());
    assert.deepEqual(errors, []);
    console.log(
      "6 screens x 2 viewports, 6 providers, edit, approve and save OK",
    );
    p = await browser.newPage({ viewport: { width: 680, height: 430 } });
    const background = fs
      .readFileSync("../assets/dmg-background.svg", "utf8")
      .replace(
        "Drag golos to Applications",
        "Перетягніть Golos Rust до Applications",
      )
      .replace(
        "macOS 13+  ·  right-click → Open on first launch",
        "macOS 13+   ·   Apple silicon   ·   локальна збірка",
      );
    await p.setContent("<style>body{margin:0}</style>" + background);
    await p.screenshot({ path: shot("background") });
    const icon = fs
      .readFileSync("../dist/preview/icon-1024.png")
      .toString("base64");
    await p.evaluate(
      (icon) =>
        document.body.insertAdjacentHTML(
          "beforeend",
          '<style>img,.folder,b,aside{position:absolute}b{font:500 13px Helvetica;top:259px;text-align:center;width:145px;color:#15191e}.folder{left:456px;top:145px;width:128px;height:88px;border-radius:10px;background:linear-gradient(#a3efff,#47b3f1);box-shadow:inset 0 3px #c2f4ff;color:#1685c2;font:600 52px/88px Helvetica;text-align:center}.folder:before{content:"";position:absolute;top:-11px;background:#58c7ef;border-radius:6px 10px 0 0;left:0;width:55px;height:15px;z-index:-1}aside{top:25px;right:30px;font:600 11px Helvetica;letter-spacing:1px;color:#adc1cd}</style><img style="left:96px;top:121px" width="128" src="data:image/png;base64,' +
            icon +
            '"><div class="folder">A</div><b style="left:87px">Golos Rust</b><b style="left:447px">Applications</b><aside>DEMO</aside>',
        ),
      icon,
    );
    await p.screenshot({ path: shot("install") });
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
