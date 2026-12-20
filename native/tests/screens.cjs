/* Run from native with playwright-core and Chrome. No desktop capture. */
const { chromium } = require("playwright-core"),
  fs = require("node:fs"),
  path = require("node:path"),
  { pathToFileURL } = require("node:url"),
  assert = require("node:assert/strict");
const en = process.argv.includes("--en");
const out = path.resolve(en ? "../dist/preview-en" : "../dist/preview"),
  { turns } = require("./acp-sample.json");
const shot = (p) => path.join(out, p + ".png");
const fixture = {
  ready: true,
  commandReady: true,
  presets: [
    {
      learned: "Голос, виконай",
      done: "Голос, готово",
      cancel: "Голос, скасуй",
      list: "Голос, зроби списком",
      shorten: "Голос, коротше",
      english: "Голос, англійською",
      bold: "Голос, виділи жирним",
      send: "Голос, відправляй",
    },
    {
      learned: "Golos, run action",
      done: "Golos, done",
      cancel: "Golos, cancel",
      list: "Golos, make a list",
      shorten: "Golos, shorter",
      english: "Golos, translate to English",
      bold: "Golos, bold",
      send: "Golos, send",
    },
  ],
  listening: true,
  permissions: { mic: true, ax: true, screen: false },
  agy: true,
  whisper: true,
  local: ["Models/ggml-base.bin"],
  models: [],
  busy: false,
  notice: "",
  session: { id: "demo-013", used: 1106, size: 1048576, turns: 1 },
  config: {
    commands: { enabled: false, en, silence: 0, phrases: {} },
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
          audio: i === 3,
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
if (en) {
  fixture.english = true;
  fixture.config.skills = [
    "Keep the original spelling of app names.",
    "Put short commands in quotes.",
  ];
  fixture.config.pairs = [["Healium", "Helium"]];
  fixture.suggestions[0].pair = ["Tower sit", "Tower seat"];
  Object.assign(fixture.rows[0], {
    app: "Notes",
    text: "Remind me about the team meeting on Friday at 10:00 in the morning.",
  });
  Object.assign(fixture.rows[1], {
    text: "Any news about the Tower sit?",
    edit: "Any news about the Tower seat?",
    edit_source: "field",
  });
  fixture.rows[3].text =
    "Can you summarize the changes to Golos and list the next steps?";
}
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
    fixture.config.commands.phrases = { ...fixture.presets[Number(en)] };
    await p.goto(
      pathToFileURL(path.resolve(process.env.GOLOS_UI || "ui/index.html")).href,
    );
    await p.evaluate((f) => {
      demo = true;
      receive(f);
    }, fixture);
    const click = (a) =>
      p
        .locator('[data-a="' + a + '"]')
        .first()
        .click({ timeout: 2200 });
    await click("language");
    assert.deepEqual(await p.evaluate(() => events.at(-1)), {
      action: "language",
      english: !en,
    });
    await click("language");
    await click("skills");
    assert.equal(await p.locator("[data-voice=auto_send]").isChecked(), false);
    await p.locator("[data-voice=auto_send]").check();
    await p.locator("[data-voice=enabled]").check();
    await p.locator("[data-voice=silence]").selectOption("5");
    await p.locator("[data-phrase=done]").fill("My final words");
    await p.locator("[data-voice=en]").selectOption(en ? "uk" : "en");
    assert.equal(
      await p.locator("[data-phrase=done]").inputValue(),
      "My final words",
    );
    await p.locator("[data-phrase=send]").fill("MY, FINAL WORDS!");
    await click("save");
    assert.equal(await p.locator("#dialog").isVisible(), true);
    await click("cancel");
    await p.locator("[data-phrase=send]").fill("");
    const rule = p.locator('[data-field="skills"]');
    await rule.fill("Golos · Привіт!");
    await click("language");
    assert.equal(await rule.inputValue(), "Golos · Привіт!");
    await click("language");
    await click("save");
    assert.equal(
      (await p.evaluate(() => events.at(-1))).config.language,
      "auto",
    );
    const voice = (await p.evaluate(() => events.at(-1))).config.commands;
    assert.equal(voice.enabled, true);
    assert.equal(voice.auto_send, true);
    assert.equal(voice.silence, 5);
    assert.equal(voice.en, !en);
    assert.equal(voice.phrases.done, "My final words");
    assert.equal(voice.phrases.send, "");
    await p.evaluate((f) => {
      f.appPath = "/Applications/Golos.app";
      f.permissions = { mic: false, ax: false };
      f.listening = false;
      receive(f);
      go("setup");
    }, fixture);
    assert.equal(await p.locator('[data-id="keys"]').count(), 0);
    for (const kind of ["ax", "mic"]) {
      await p.locator('[data-a="permission"][data-id="' + kind + '"]').click();
      assert.deepEqual(await p.evaluate(() => events.at(-1)), {
        action: "permission",
        kind,
      });
      assert(
        await p
          .locator('[data-a="privacy"][data-id="' + kind + '"]')
          .isVisible(),
      );
    }
    assert.equal(await p.locator("#shortcutState .warn").count(), 1);
    assert.equal(
      await p.locator(".bundle b").textContent(),
      "/Applications/Golos.app",
    );
    await p.evaluate(() =>
      receive({ ...state, permissions: { ...state.permissions, mic: true } }),
    );
    assert.equal(await p.locator('[data-id="mic"]').count(), 0);
    assert.equal(await p.locator(".setup .ok").count(), 1);
    await click("revealApp");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "revealApp");
    await p.evaluate((f) => receive(f), fixture);
    assert.equal(await p.locator("#shortcutState .ok").count(), 1);
    assert.equal(await p.locator(".setup .ok").count(), 2);
    assert.equal(await p.locator(".setup [data-a=permission]").count(), 0);
    await p.evaluate(() => receive({ ...state, listening: false }));
    assert.equal(await p.locator("#shortcutState .warn").count(), 1);
    assert.equal(await p.locator(".setup [data-a=permission]").count(), 0);
    await p.evaluate((f) => receive(f), fixture);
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
        const ui = await p.evaluate(() => {
          const css = (selector) =>
            getComputedStyle(document.querySelector(selector));
          return [
            css("body").backgroundColor,
            css(".topbar").backgroundColor,
            css("nav .active").borderRadius,
            document.querySelectorAll(".route i.on").length,
            [...document.images].every((i) => i.naturalWidth > 0),
            document.body.scrollWidth <= innerWidth &&
              document.body.scrollHeight <= innerHeight,
            !document.getElementById("actions").children.length ||
              document.querySelector("main").getBoundingClientRect().bottom <=
                document.querySelector("#actions").getBoundingClientRect().top,
          ];
        });
        assert.deepEqual(
          ui,
          [
            "rgb(244, 241, 234)",
            "rgb(47, 58, 143)",
            "0px",
            1,
            true,
            true,
            true,
          ],
          name + " portal and office styles",
        );
        if (en) {
          assert.doesNotMatch(
            await p.locator("main").innerText(),
            /[а-яіїє]/iu,
          );
          if (name === "settings")
            for (const key of ["turns", "idle", "sensitivity"])
              assert.equal(
                await p.locator('[data-field="' + key + '"]').count(),
                1,
              );
        }
        if (width === 960)
          await p.screenshot({ path: shot(name), animations: "disabled" });
        if (width === 960 && name === "skills") {
          await p.setViewportSize({ width: 960, height: 930 });
          await p.locator("[data-voice=enabled]").check();
          await p.locator("[data-voice=enabled]").blur();
          await p
            .locator(".commands")
            .evaluate((el) => el.scrollIntoView({ block: "start" }));
          await p.screenshot({
            path: shot("commands"),
            animations: "disabled",
          });
          await p.locator("[data-voice=selection]").check();
          await p.locator("[data-voice=selection]").blur();
          await p
            .locator(".selection")
            .evaluate((el) => el.scrollIntoView({ block: "start" }));
          await click("save");
          assert.equal(
            (await p.evaluate(() => events.at(-1))).config.commands.selection,
            true,
          );
          await click("teach");
          assert.equal((await p.evaluate(() => events.at(-1))).action, "teach");
          await p.evaluate(() =>
            receive({
              ...state,
              candidateButton: {
                app: "Notes",
                label: english ? "New Note" : "Нова нотатка",
                bundle: "demo.notes",
              },
              config: structuredClone(c),
            }),
          );
          await p
            .locator(".selection")
            .evaluate((el) => el.scrollIntoView({ block: "start" }));
          await p.screenshot({
            path: shot("training"),
            animations: "disabled",
          });
          await click("keepButton");
          assert.equal(
            (await p.evaluate(() => events.at(-1))).action,
            "keepButton",
          );
          await p.evaluate(() =>
            receive({
              ...state,
              candidateButton: null,
              buttons: [state.candidateButton],
            }),
          );
          await click("wake");
          assert.equal(await p.locator("#dialog").isVisible(), true);
          await click("confirm");
          assert.equal((await p.evaluate(() => events.at(-1))).action, "wake");
          await p.evaluate(() => receive({ ...state, wakeArmed: true }));
          await p
            .locator(".selection")
            .evaluate((el) => el.scrollIntoView({ block: "start" }));
          await p.screenshot({
            path: shot("voice-start"),
            animations: "disabled",
          });
          await click("forgetButton");
          await click("confirm");
          assert.equal(
            (await p.evaluate(() => events.at(-1))).bundle,
            "demo.notes",
          );
          await p.setViewportSize({ width: 960, height: 660 });
          await p.locator("[data-voice=enabled]").uncheck();
          await p.evaluate((f) => {
            dirty = false;
            receive(f);
          }, fixture);
        }
      }
    }
    await p.evaluate((f) => {
      f.config.provider = "local";
      f.config.key = "command";
      receive(f);
      go("setup");
    }, fixture);
    assert(
      await p.evaluate(() =>
        [...document.querySelectorAll(".topbar,.menu,.hero,.status")].every(
          (n) => n.scrollWidth <= n.clientWidth,
        ),
      ),
    );
    await p.evaluate((f) => receive(f), fixture);
    await p.evaluate((f) => {
      f.listening = false;
      receive(f);
      go("setup");
    }, fixture);
    assert(await p.getByText(en ? /is inactive/ : /не підключена/).count());
    await p.evaluate((f) => receive(f), fixture);
    await click("skills");
    await p.locator('[data-id="exact"]').click();
    await click("save");
    assert.equal((await p.evaluate(() => events.at(-1))).config.mode, "exact");
    const delivery = en ? "The send button is disabled." : "Кнопка надсилання неактивна.";
    const withDelivery = structuredClone(fixture);
    withDelivery.rows.at(-1).delivery = delivery;
    await p.evaluate((f) => receive(f), withDelivery);
    await click("thread");
    assert.equal(await p.locator("[data-delivery]").textContent(), delivery);
    await click("audio");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "audio");
    await p
      .locator("details")
      .filter({ has: p.locator('[data-a="removeAudio"]') })
      .locator("summary")
      .click();
    await click("removeAudio");
    await click("cancel");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "audio");
    await click("fix");
    await p.locator("#edited").fill("Виправлений текст");
    await click("confirm");
    assert.equal(
      (await p.evaluate(() => events.at(-1))).text,
      "Виправлений текст",
    );
    await click("dictionary");
    await p.selectOption("#learn", "helium");
    assert(await p.locator("#reviewHint").isVisible());
    await click("save");
    assert.equal(
      (await p.evaluate(() => events.at(-1))).config.learn,
      "helium",
    );
    await p.selectOption("#learn", "instant");
    await click("save");
    assert.equal(
      (await p.evaluate(() => events.at(-1))).config.learn,
      "instant",
    );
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
    await p.selectOption("#scope", "app");
    await p.setViewportSize({ width: 960, height: 660 });
    await p
      .locator("#scope")
      .evaluate((el) => el.scrollIntoView({ block: "center" }));
    await p.mouse.move(1, 1);
    await p.screenshot({ path: shot("memory"), animations: "disabled" });
    await p.locator('[data-field="archive"]').check();
    assert(await p.locator('[data-field="retain"]').isChecked());
    assert(await p.locator('[data-field="history"]').isChecked());
    await click("openArchive");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "openArchive");
    await p.selectOption("#key", "ca:k");
    await p.selectOption("#handsfree", "ca:k");
    await click("save");
    assert.ok(await p.locator("dialog[open]").count());
    await click("cancel");
    await p.selectOption("#handsfree", "f13");
    await click("save");
    const saved = (await p.evaluate(() => events.at(-1))).config;
    assert.equal(saved.key, "ca:k");
    assert.equal(saved.archive, true);
    assert(saved.per_app && saved.continuous && !("scope" in saved));
    await p.selectOption("#scope", "single");
    await click("save");
    assert(!(await p.evaluate(() => events.at(-1))).config.continuous);
    await p.evaluate(() => releaseInfo("test", true));
    await click("confirm");
    assert.equal((await p.evaluate(() => events.at(-1))).action, "release");
    assert.equal(saved.handsfree, "f13");
    await click("dictionary");
    assert.ok(
      await p
        .getByText(en ? /Edited in the original field/ : /Виправлено в треді/)
        .count(),
    );
    await p.evaluate(() => {
      state.updateAvailable = true;
      render();
    });
    assert.equal(await p.locator(".notice [data-a=updates]").count(), 1);
    await p.locator(".notice [data-a=updates]").click();
    assert.equal((await p.evaluate(() => events.at(-1))).action, "updates");
    assert.deepEqual(errors, []);
    console.log(
      "6 screens x 2 viewports, 6 providers, edit, approve and save OK",
    );
    p = await browser.newPage({ viewport: { width: 680, height: 430 } });
    const logo = fs
      .readFileSync("ui/wordmark-on-dark.svg", "utf8")
      .replace(
        'width="1220" height="180"',
        'x="279" y="16" width="122" height="18"',
      );
    const background = `<svg width="680" height="430" xmlns="http://www.w3.org/2000/svg">
<rect width="680" height="430" fill="#f4f1ea"/><rect width="680" height="50" fill="#2f3a8f"/>${logo}
<rect x="26" y="80" width="628" height="233" stroke="#141413" fill="#faf8f3"/>
<path fill="#e8cf3a" stroke="#1b1d22" stroke-width="3" d="M291 177H355V162H368V174H381V186H394V198H381V210H368V222H355V207H291Z"/>
<text fill="#141413" x="340" y="361" text-anchor="middle" font-family="-apple-system, system-ui" font-size="20" font-weight="750">${en ? "Drag Golos into Applications" : "Перетягніть Golos до Applications"}</text>
<text fill="#555760" x="340" y="390" text-anchor="middle" font-family="Menlo, monospace" font-size="12">macOS 13+   ·   Apple silicon   ·   0.4.0 alpha 19</text></svg>`;
    await p.setContent("<style>body{margin:0}</style>" + background);
    await p.screenshot({ path: shot("background") });
    const icon = fs
      .readFileSync("../dist/preview/icon-1024.png")
      .toString("base64");
    await p.evaluate(
      (icon) =>
        document.body.insertAdjacentHTML(
          "beforeend",
          '<style>img,.folder,b,aside{position:absolute}b{font:500 13px Helvetica;top:259px;text-align:center;width:145px;color:#15191e}.folder{left:456px;top:145px;width:128px;height:88px;border-radius:10px;background:linear-gradient(#a3efff,#47b3f1);box-shadow:inset 0 3px #c2f4ff;color:#1685c2;font:600 52px/88px Helvetica;text-align:center}.folder:before{content:"";position:absolute;top:-11px;background:#58c7ef;border-radius:6px 10px 0 0;left:0;width:55px;height:15px;z-index:-1}aside{top:17px;right:22px;font:600 11px Helvetica;letter-spacing:1px;color:#e8cf3a}</style><img style="left:96px;top:121px" width="128" src="data:image/png;base64,' +
            icon +
            '"><div class="folder">A</div><b style="left:87px">Golos</b><b style="left:447px">Applications</b><aside>DEMO</aside>',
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
