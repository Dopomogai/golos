#!/bin/bash
# On a Mac with Lesya + Samantha, ffmpeg, whisper-cli and ggml-base.bin.
# No microphone, network or external actions. Use the app's actual detector.
set -euo pipefail
cd "$(dirname "$0")/.."
export GOLOS_COMMAND_SAMPLES="$(mktemp -d)"
i=0
while IFS= read -r phrase; do
  voice=Lesya
  if ((i >= 9)); then voice=Samantha; fi
  say -v "$voice" -o "$GOLOS_COMMAND_SAMPLES/$i.aiff" "$phrase"
  ffmpeg -loglevel error -i "$GOLOS_COMMAND_SAMPLES/$i.aiff" -af apad=pad_dur=0.4 -ar 16000 -ac 1 "$GOLOS_COMMAND_SAMPLES/$i.wav"
  i=$((i+1))
done <<'PHRASES'
Голос, готово
Голос, скасуй
Голос, зроби списком
Голос, коротше
Голос, англійською
Голос, відправляй
Коли я кажу голос готово, це приклад
Не відправляй
Голос, виділи жирним
Golos, done
Golos, cancel
Golos, make a list
Golos, send
PHRASES
cargo test --offline --locked commands::tests::synthetic_commands -- --ignored --nocapture
cargo test --offline --locked commands::worker_tests::trim_and_transcribe -- --ignored --nocapture
while IFS='|' read -r name voice phrase; do
  say -v "$voice" -o "$GOLOS_COMMAND_SAMPLES/$name.aiff" "$phrase"
  ffmpeg -loglevel error -i "$GOLOS_COMMAND_SAMPLES/$name.aiff" -ar 16000 -ac 1 "$GOLOS_COMMAND_SAMPLES/$name.wav"
done <<'VOICES'
wake|Lesya|Голос, слухай
wakeen|Samantha|Golos, listen
learn|Lesya|Голос, виконай
VOICES
cargo test --offline --locked synthetic_wake_and_button -- --ignored --nocapture
