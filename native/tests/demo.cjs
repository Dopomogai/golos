// Offline renderer. ElevenLabs clips are produced separately from the public script.
const fs = require("node:fs"),
  path = require("node:path"),
  { execFileSync: run, spawn } = require("node:child_process"),
  { once } = require("node:events");
const en = process.argv.includes("--en");
const short = process.argv.includes("--teaser");
const dir = path.resolve(
  en ? "../dist/preview-en" : short ? "../dist/eleven" : "../dist/preview",
);
const src = en
  ? path.resolve("../dist/eleven-en/phrase.wav")
  : short
    ? path.join(dir, "teaser.wav")
    : process.env.GOLOS_DEMO_WAV || path.resolve("../dist/eleven/phrase.wav");

const phrase = en
  ? "Remind me about the team meeting on Friday at ten in the morning."
  : short
    ? "Затисніть fn. Говоріть. Відпустіть, і текст уже на місці."
    : "Нагадай, будь ласка, про зустріч команди в п’ятницю о десятій ранку.";
const parts = en
  ? [
      [
        "setup",
        "Type with your voice",
        "Choose English or Ukrainian in the top bar.",
        "Writing an email or talking to an AI assistant? With Golos, you can dictate right where you would normally type.",
      ],
      [
        "install",
        "Install Golos",
        "Drag Golos into Applications.",
        "Drag Golos into Applications and open it. Follow the prompts to allow microphone access and accessibility. Check that the shortcut is active.",
      ],
      [
        "providers",
        "Connect a model",
        "Choose a provider, save, and run a test.",
        "Pick a provider and test the connection. If you want your audio to stay on your Mac, choose a local Whisper model.",
      ],
      [
        "settings",
        "Hold fn to talk",
        "Release to insert. Press Esc to cancel.",
        "Click in a text field, hold down the function key, and start talking. Release the key to insert the text. Here’s an example.",
      ],
      ["wave", "", "", null],
      [
        "setup",
        "Go hands-free",
        "Press fn and Space. Press fn again to finish.",
        "For longer messages, press the space bar while holding the function key. Let go of both keys. Tap the function key again when you’re done.",
      ],
      [
        "thread",
        "Fix a name",
        "Edit in place or use Thread → Edit.",
        "If a name comes out wrong, correct it in the same text field. If the app doesn’t let Golos read your changes, edit the entry in Thread.",
      ],
      [
        "dictionary",
        "Teach Golos",
        "Review corrections or let Helium choose.",
        "With local history on, you can approve corrections yourself, or let Helium choose which names to remember. You can undo a change at any time.",
      ],
      [
        "commands",
        "Voice commands",
        "Skills → Voice commands",
        "In Skills, enable voice commands and save. Dictate hands-free, pause for a second, then say, Golos, done.",
      ],
      [
        "selection",
        "Edit a selection",
        "Select text · fn + Space · “Golos, shorter”",
        "Allow selection editing. Highlight a paragraph, press function and space, and say, Golos, shorter. Helium receives the selection and returns a shorter version.",
      ],
      [
        "training",
        "Teach a button",
        "Point for six seconds. Save the action.",
        "Choose Show a button, switch apps and point at a button. Check the name and save. Start hands-free and say, Golos, run action. Confirm in the menu bar.",
      ],
      [
        "voice-start",
        "Start by voice",
        "Five minutes · Esc to stop",
        "Enable voice start. Focus a text field and say, Golos, listen. Wait for the wings before speaking. Escape stops listening.",
      ],
    ]
  : [
      [
        "setup",
        "Голос замість набору",
        "Затисніть fn і скажіть фразу.",
        "Пишете листа чи спілкуєтесь із чатботом? Замість набирати текст, просто продиктуйте його.",
      ],
      [
        "install",
        "Встановлення",
        "Перетягніть Golos до Applications.",
        "Перетягніть Голос до папки програм і відкрийте його. Дозвольте доступ до мікрофона й функцій доступності. Перевірте, чи активна клавіша.",
      ],
      [
        "providers",
        "Підключення",
        "Виберіть сервіс, збережіть і перевірте.",
        "Для хмарного диктування виберіть підключення. Щоб звук залишився на комп’ютері, налаштуйте локальну модель.",
      ],
      [
        "settings",
        "Затисніть fn",
        "Відпустіть для вставки. Esc скасовує.",
        "Поставте курсор у поле для тексту. Утримуйте еф ен і говоріть. Коли відпустите клавішу, з’явиться текст.",
      ],
      ["wave", "", "", null],
      [
        "setup",
        "Без утримання",
        "fn + пробіл — почати. Ще раз fn — завершити.",
        "Для довгої думки затисніть еф ен, натисніть пробіл і відпустіть обидві клавіші. Щоб завершити, ще раз натисніть еф ен.",
      ],
      [
        "thread",
        "Виправте назву",
        "У полі вставки або у вкладці «Тред».",
        "Помітили помилку в назві? Виправте її прямо в полі вставки. Якщо програма не дає читати зміни, відкрийте тред і натисніть «Виправити».",
      ],
      [
        "dictionary",
        "Ваш словник",
        "Оберіть, хто додає слова.",
        "У словнику можна підтверджувати заміни вручну або довірити вибір моделі. Будь-яку таку заміну можна скасувати.",
      ],
      [
        "commands",
        "Голосові команди",
        "Навички → Голосові команди",
        "У навичках увімкніть голосові команди й збережіть. Диктуйте без утримання. Зробіть паузу на секунду і скажіть окремо. Голос, готово.",
      ],
      [
        "selection",
        "Скоротіть абзац",
        "Виділіть текст · fn + пробіл · «Голос, коротше»",
        "Дозвольте редагування виділеного. Виділіть абзац, натисніть еф ен і пробіл. Скажіть, Голос, коротше. Хеліум отримає виділений текст і поверне скорочену версію.",
      ],
      [
        "training",
        "Покажіть кнопку",
        "Наведіть курсор за шість секунд",
        "Натисніть «Показати кнопку». Перейдіть у програму, наведіть курсор на кнопку й збережіть дію. У режимі без утримання скажіть, Голос, виконай. Підтвердьте дію в меню.",
      ],
      [
        "voice-start",
        "Старт голосом",
        "П’ять хвилин · Esc вимикає очікування",
        "Увімкніть голосовий запуск. Виберіть поле і скажіть, Голос, слухай. Коли з’являться крила, диктуйте. Ескейп вимикає очікування.",
      ],
    ];
if (short) parts.splice(0, parts.length, parts[4]);
if (process.argv.includes("--script")) {
  console.log(JSON.stringify(parts.map((part) => part[3] || phrase)));
  process.exit(0);
}
const { chromium } = require("playwright-core");
const frames = JSON.parse(fs.readFileSync(path.join(dir, "frames.json")));
const cues = [];
const time = (seconds) =>
  new Date(Math.round(seconds * 1000)).toISOString().slice(11, 23);
let inputs = [],
  filters = [],
  total = 0;
const shots = {};
for (let [i, [key, , , words]] of parts.entries()) {
  let f = src;
  if (words) {
    if (process.argv.includes("--legacy-preview")) {
      f = path.join(dir, "line" + i + ".aiff");
      run("/usr/bin/say", ["-v", "Lesya", "-r", "180", "-o", f, words]);
    } else {
      f = path.resolve(
        (en ? "../dist/eleven-en/line" : "../dist/eleven/line") + i + ".mp3",
      );
      if (!fs.existsSync(f)) throw Error("Missing ElevenLabs narration: " + f);
    }
    shots[key] =
      "data:image/png;base64," +
      fs
        .readFileSync(
          path.join(dir, (key === "selection" ? "training" : key) + ".png"),
        )
        .toString("base64");
  }
  const dur = +run("ffprobe", [
    "-v",
    "quiet",
    "-show_entries",
    "format=duration",
    "-of",
    "csv=p=0",
    f,
  ]);
  parts[i].push(total);
  const delay = total * 50 + (words ? 300 : 0);
  const line = (words || phrase)
    .replaceAll("еф ен", "fn")
    .replace("Перетягніть Голос", "Перетягніть Golos");
  const sentences = line.match(/[^.!?]+[.!?]?/gu).map((s) => s.trim());
  let at = delay / 1000;
  for (const sentence of sentences) {
    const end =
      at +
      (dur * sentence.length) / sentences.reduce((n, w) => n + w.length, 0);
    cues.push(time(at) + " --> " + time(end) + "\n" + sentence);
    at = end;
  }
  inputs.push("-i", f);
  filters.push(
    "[" + (i + 1) + ":a]aresample=44100,adelay=" + delay + ":all=1[a" + i + "]",
  );
  total += words
    ? Math.max(86, Math.ceil(20 * (dur + 0.85)))
    : short
      ? 154
      : Math.ceil(20 * (dur + 4.2));
}
filters.push(
  parts.map((_, i) => "[a" + i + "]").join("") +
    "amix=inputs=" +
    parts.length +
    ":duration=longest:normalize=0,alimiter=limit=0.92,apad[a]",
);
console.log("duration", total / 20, "cues", cues.length);
fs.writeFileSync(
  path.join(dir, en ? "en.vtt" : "uk.vtt"),
  "WEBVTT\n\n" + cues.join("\n\n") + "\n",
);
fs.writeFileSync(
  path.join(dir, "script.txt"),
  parts
    .map(
      ([key, title, caption, words, start]) =>
        time(start / 20).slice(3, 8) +
        "  " +
        (title || (en ? "Sample dictation" : "Приклад диктування")) +
        "\n" +
        (words || phrase),
    )
    .join("\n\n") + "\n",
);
(async () => {
  const browser = await chromium.launch({
    executablePath:
      process.env.CHROME ||
      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    headless: true,
  });
  try {
    const p = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    await p.setContent(`<style>
*{box-sizing:border-box}body{margin:0;font-family:-apple-system,BlinkMacSystemFont,Helvetica,Arial,sans-serif;background:#f4f1ea;color:#141413}
header,footer{position:absolute;display:flex;justify-content:space-between;align-items:center}
header{top:0;left:0;right:0;padding:0 46px;height:62px;background:#2f3a8f;color:#e9e6dc}
header span{background:#e8cf3a;color:#141413;padding:5px 9px}
span{font:700 14px Menlo,monospace;letter-spacing:1px;color:#2f3a8f}
footer{bottom:30px;left:50px;right:50px;color:#555760;font:15px Menlo,monospace;border-top:2px solid #141413;padding-top:15px}
#copy{position:absolute;left:50px;top:248px;width:348px}
h1{font-size:49px;font-weight:760;line-height:1.08;letter-spacing:-1px;margin:20px 0}
p{font-size:22px;line-height:1.4;margin:0;color:#44444a}
img{position:absolute;width:779px;right:54px;top:50%;transform:translateY(-50%);box-shadow:5px 5px #141413;border:2px solid #141413}
aside{position:absolute;right:54px;width:779px;top:360px;padding:24px 28px;background:#faf8f3;box-shadow:5px 5px #141413;border:2px solid #141413}
aside h2{font-size:30px;line-height:1.2;margin:12px 0}
aside span{background:#e8cf3a;color:#141413;padding:5px}
#voice{position:absolute;top:168px;left:163px;width:954px;text-align:center}
#field{border:2px solid #141413;box-shadow:4px 4px #141413;margin-top:29px;background:#faf8f3;padding:36px;font-size:37px;letter-spacing:-.5px;text-align:left;line-height:1.38;min-height:180px}
canvas{position:absolute;top:0;left:225px;width:830px;height:48px}
#bar{height:7px;background:#2f3a8f;position:absolute;bottom:0}
#field i{display:inline-block;border-right:3px solid #2f3a8f;height:43px;vertical-align:middle}</style>
<header>${fs.readFileSync("ui/product.svg", "utf8").replace("<svg ", '<svg width="116" height="28" ')} <span>ALPHA 12　 /　 DEMO</span></header><section id="screen"><div id="copy"><span id="num"></span><h1 id="title"></h1><p id="caption"></p></div><img><aside hidden><span></span><h2></h2><p></p></aside></section><div id="voice"><span id="mode"></span><h1 id="action"></h1><div id="field"></div></div><canvas width="1106" height="64"></canvas><footer><div>macOS　 /　 Apple silicon</div><div>${en ? "Sample data　 ·　 Voice by ElevenLabs" : "Тестові дані　 ·　 Голос ElevenLabs"}</div></footer><div id="bar"></div>`);
    await p.evaluate(
      async ({ shots, parts, frames, total, phrase, short, en }) => {
        const $ = (x) => document.querySelector(x),
          img = $("img"),
          c = $("canvas").getContext("2d");
        c.scale(2, 2);
        const preload = Object.values(shots).map((s) => {
          let im = new Image();
          im.src = s;
          return im.decode();
        });
        await Promise.all(preload);
        window.frame = async (i) => {
          let j = parts.findLastIndex((a) => a[4] <= i),
            [k, t, d, , start] = parts[j],
            f = i - start,
            w = k === "wave";
          $("#screen").hidden = w;
          $("#voice").hidden = !w;
          $("canvas").hidden = !w;
          $("#bar").style.width = ((i + 1) * 100) / total + "%";
          if (!w) {
            const steps = {
              selection: en
                ? [
                    "fn + space",
                    "I think we should probably meet at ten.",
                    "Golos, shorter",
                    "Let’s meet at ten.",
                  ]
                : [
                    "fn + пробіл",
                    "Я думаю, що нам варто зустрітися о десятій.",
                    "Голос, коротше",
                    "Зустріньмося о десятій.",
                  ],
              training: en
                ? [
                    "Notes",
                    "New Note",
                    "Golos, run action",
                    "Confirm in the Golos menu within 15 seconds.",
                  ]
                : [
                    "Нотатки",
                    "Нова нотатка",
                    "Голос, виконай",
                    "Підтвердьте в меню Golos протягом 15 секунд.",
                  ],
              "voice-start": en
                ? [
                    "MIC · 05:00",
                    "Golos, listen",
                    "Wait for the wings",
                    "Start dictating. Esc stops listening.",
                  ]
                : [
                    "MIC · 05:00",
                    "Голос, слухай",
                    "Дочекайтеся крил",
                    "Диктуйте. Esc вимикає очікування.",
                  ],
            }[k];
            $("aside").hidden = !steps;
            if (steps) {
              const after = f > 70;
              $("aside span").textContent = steps[0];
              const quote = (t) => (en ? "“" + t + "”" : "«" + t + "»");
              $("aside h2").textContent =
                k === "voice-start"
                  ? after
                    ? steps[2]
                    : quote(steps[1])
                  : after
                    ? quote(steps[2])
                    : steps[1];
              $("aside p").textContent = after ? "→ " + steps[3] : "";
            }
            if (!f) {
              const crop = {
                commands: [0.106, 0.234],
                selection: [0.106, 0.725],
                training: [0.28, 0.53],
                "voice-start": [0.506, 0.345],
              }[k];
              img.style.clipPath = crop
                ? "inset(" + crop[0] * 100 + "% 0 " + crop[1] * 100 + "% 0)"
                : "";
              img.style.top = crop
                ? (steps ? 241 : 360) + 378 * (crop[1] - crop[0]) + "px"
                : "50%";
              img.src = shots[k];
              await img.decode();
            }
            $("#num").textContent =
              String(j + 1).padStart(2, "0") + "   /   " + parts.length;
            $("#title").textContent = t;
            $("#caption").textContent = d;
            $("#screen").style.opacity = Math.min(1, 0.6 + f / 10);
            img.style.transform =
              "translateY(-50%) translateX(" + Math.max(0, 12 - f * 2) + "px)";
          } else {
            let [phase, bars] =
              frames[Math.min(short && f > 87 ? f + 30 : f, frames.length - 1)];
            c.clearRect(0, 0, 553, 32);
            c.fillStyle = "#030609";
            c.beginPath();
            c.roundRect(184, -14, 185, 46, 11);
            c.fill();
            for (let [idx, [h, r, g, b, a]] of bars.entries()) {
              c.fillStyle =
                "rgba(" + [r * 255, g * 255, b * 255, a].join(",") + ")";
              for (let x of [178 - 7 * idx, 371 + 7 * idx]) {
                c.beginPath();
                c.rect(x, (32 - h) / 2, 4, h);
                c.fill();
              }
            }
            $("#mode").textContent = short
              ? "GOLOS   /   macOS　　 ·　　 ELEVENLABS"
              : en
                ? "05   /   12　　GEMINI HELIUM　 ·　 SAMPLE WAV"
                : "05   /   12　　GEMINI HELIUM　 ·　 ТЕСТ WAV";
            $("#action").textContent =
              phase === 1
                ? en
                  ? "Speak now"
                  : short && f < 26
                    ? "Затисніть fn"
                    : "Говоріть"
                : phase === 3
                  ? en
                    ? "Key released"
                    : "Клавішу відпущено"
                  : en
                    ? "Text inserted"
                    : "Готовий текст";
            $("#field").textContent =
              phase === 4
                ? en
                  ? phrase.replace("ten in", "10:00 in")
                  : phrase
                : "";
            if (phase !== 4) $("#field").innerHTML = "<i></i>";
          }
        };
      },
      { shots, parts, frames, total, phrase, short, en },
    );
    const ff = spawn(
      "ffmpeg",
      [
        "-loglevel",
        "error",
        "-y",
        "-f",
        "image2pipe",
        "-framerate",
        "20",
        "-i",
        "pipe:0",
        ...inputs,
        "-filter_complex",
        filters.join(";"),
        "-map",
        "0:v",
        "-map",
        "[a]",
        "-t",
        String(total / 20),
        "-c:v",
        "libx264",
        "-preset",
        "fast",
        "-crf",
        "17",
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        path.join(dir, "Golos.mp4"),
      ],
      { stdio: ["pipe", "inherit", "inherit"] },
    );
    let done = once(ff, "exit"),
      buffer;
    for (let i = 0; i < total; i++) {
      let j = parts.findLastIndex((a) => a[4] <= i),
        f = i - parts[j][4];
      if (parts[j][0] === "wave" || f < 8 || i % 6 === 0) {
        await p.evaluate((i) => window.frame(i), i);
        buffer = await p.screenshot({ type: "jpeg", quality: 94 });
        if (parts[j][0] === "wave" && f === 57)
          await p.screenshot({ path: path.join(dir, "wings.png") });
      }
      if (!ff.stdin.write(buffer)) await once(ff.stdin, "drain");
    }
    ff.stdin.end();
    if ((await done)[0] !== 0) throw Error("video encode");
  } finally {
    await browser.close();
  }
})()
  .then(() => process.exit(0))
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
