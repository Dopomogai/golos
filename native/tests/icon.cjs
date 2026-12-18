// Build the macOS iconset at each native resolution from the offline vector.
const { chromium } = require("playwright-core"),
  path = require("node:path"),
  fs = require("node:fs"),
  { execFileSync } = require("node:child_process");
(async () => {
  const dir = path.resolve("../dist/preview");
  fs.mkdirSync(dir, { recursive: true });
  const base = fs.mkdtempSync(
    path.join(require("node:os").tmpdir(), "golos-icon-"),
  );
  const set = path.join(base, "golos.iconset");
  fs.mkdirSync(set);
  const browser = await chromium.launch({
    headless: true,
    executablePath:
      process.env.CHROME ||
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  });
  try {
    const page = await browser.newPage();
    await page.setContent(
      "<style>*{margin:0}svg{display:block;width:100%}</style>" +
        fs.readFileSync("ui/golos.svg", "utf8"),
    );
    for (const size of [16, 32, 128, 256, 512]) {
      for (const scale of [1, 2]) {
        const width = size * scale;
        await page.setViewportSize({ width, height: width });
        const png = await page.screenshot({ omitBackground: true });
        fs.writeFileSync(
          path.join(
            set,
            "icon_" + size + "x" + size + (scale === 2 ? "@2x" : "") + ".png",
          ),
          png,
        );
        if ([128, 256, 1024].includes(width))
          fs.writeFileSync(path.join(dir, "icon-" + width + ".png"), png);
      }
    }
    execFileSync("/usr/bin/iconutil", [
      "-c",
      "icns",
      "-o",
      path.join(dir, "golos.icns"),
      set,
    ]);
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
