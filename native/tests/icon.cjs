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
    const page = await browser.newPage({
      viewport: { width: 1024, height: 1024 },
    });
    await page.setContent(
      "<style>*{margin:0}svg{display:block;width:100%}</style>" +
        fs.readFileSync("ui/golos.svg", "utf8"),
    );
    // Keep the viewport fixed. Some Chromium builds repeat tiles after a resize.
    async function verify(file, width) {
      const png = fs.readFileSync(file).toString("base64");
      const ok = await page.evaluate(
        async ({ png, width }) => {
          const img = new Image();
          img.src = "data:image/png;base64," + png;
          await img.decode();
          if (img.width !== width || img.height !== width) return false;
          const canvas = document.createElement("canvas");
          canvas.width = canvas.height = width;
          const ctx = canvas.getContext("2d");
          ctx.drawImage(img, 0, 0);
          const pixel = (x, y) => ctx.getImageData(x, y, 1, 1).data;
          const c = width / 2;
          return (
            pixel(c, c)[0] > 160 &&
            pixel(c, c)[1] > 145 &&
            pixel(c, c)[2] < 125 &&
            [
              pixel(0, c),
              pixel(width - 1, c),
              pixel(c, 0),
              pixel(c, width - 1),
            ].every((p) => !p[3]) &&
            [
              pixel(c, c / 3),
              pixel(c, 1.67 * c),
              pixel(c / 3, c),
              pixel(1.67 * c, c),
            ].every((p) => p[3] > 240)
          );
        },
        { png, width },
      );
      if (!ok) throw Error("Invalid icon " + file);
    }
    const sizes = new Map();
    for (const size of [16, 32, 128, 256, 512]) {
      for (const scale of [1, 2]) {
        const width = size * scale;
        await page.locator("svg").evaluate((svg, width) => {
          svg.style.width = width + "px";
        }, width);
        const png = await page.screenshot({
          omitBackground: true,
          clip: { x: 0, y: 0, width, height: width },
        });
        sizes.set(
          "icon_" + size + "x" + size + (scale === 2 ? "@2x" : "") + ".png",
          width,
        );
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
    const check = path.join(base, "decoded.iconset");
    execFileSync("/usr/bin/iconutil", [
      "-c",
      "iconset",
      "-o",
      check,
      path.join(dir, "golos.icns"),
    ]);
    for (const [file, width] of sizes)
      await verify(path.join(check, file), width);
    console.log(sizes.size, "decoded macOS icon representations verified");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
