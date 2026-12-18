// Preview only the checked-out site on an ephemeral loopback server.
const http = require("node:http"),
  fs = require("node:fs"),
  path = require("node:path"),
  assert = require("node:assert/strict"),
  { chromium } = require("playwright-core");
const root = path.resolve(__dirname, "../../site");
const server = http.createServer((req, res) => {
  const file = path.resolve(
    root,
    "." + new URL(req.url, "http://localhost").pathname,
  );
  if (
    !file.startsWith(root + path.sep) ||
    !fs.existsSync(file) ||
    !fs.statSync(file).isFile()
  ) {
    res.writeHead(404);
    res.end();
    return;
  }
  res.setHeader(
    "Content-Type",
    {
      ".html": "text/html; charset=UTF-8",
      ".css": "text/css",
      ".js": "text/javascript",
      ".vtt": "text/vtt; charset=UTF-8",
      ".mp4": "video/mp4",
      ".png": "image/png",
      ".svg": "image/svg+xml",
    }[path.extname(file)] || "application/octet-stream",
  );
  res.setHeader("Content-Length", fs.statSync(file).size);
  fs.createReadStream(file).pipe(res);
});
server.listen(0, "127.0.0.1", async () => {
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      executablePath:
        process.env.CHROME ||
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    });
    for (const width of [1340, 390]) {
      const p = await browser.newPage({
        viewport: { width, height: 900 },
        reducedMotion: "reduce",
      });
      const errors = [];
      p.on("pageerror", (e) => errors.push(e.message));
      await p.goto(
        "http://127.0.0.1:" +
          server.address().port +
          "/index.html#rust-preview",
      );
      const section = p.locator("#rust-preview");
      await p.evaluate(() => {
        document.documentElement.style.scrollBehavior = "auto";
        document
          .querySelector("#rust-preview")
          .scrollIntoView({ behavior: "instant" });
      });
      assert.equal(
        await section.evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
        true,
      );
      await section.screenshot({
        path: path.resolve("../dist/preview/site-" + width + ".png"),
        animations: "disabled",
      });
      for (const language of ["en", "uk"]) {
        await p.locator('[data-video="' + language + '"]').click();
        assert.equal(await section.locator("video:visible").count(), 1);
        assert.equal(
          await section.locator("video:visible track").getAttribute("srclang"),
          language,
        );
        await p.evaluate(() => {
          let v = document.querySelector("video:not([hidden])");
          v.muted = true;
          v.textTracks[0].mode = "hidden";
          v.load();
          return v.play();
        });
        await p.waitForFunction(
          () => {
            const v = document.querySelector("video:not([hidden])");
            return v.currentTime > 0 && v.textTracks[0].cues?.length >= 10;
          },
          null,
          { timeout: 6500 },
        );
        const seconds = await p.evaluate(() => {
          const v = document.querySelector("video:not([hidden])");
          v.pause();
          return v.duration;
        });
        assert.ok(seconds > 55 && seconds < 125);
        assert.deepEqual(errors, []);
        console.log(width, language, seconds, "s · playback + subtitles OK");
      }
      await p.close();
    }
  } catch (e) {
    console.error(e);
    process.exitCode = 1;
  } finally {
    if (browser) await browser.close();
    server.close();
  }
});
