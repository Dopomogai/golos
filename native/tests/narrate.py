"""Prepare only the fixed public demo script. Default to an offline cost estimate.

Supply ELEVENLABS_API_KEY via the approved environment. --generate requests paid TTS
only after a full quota check. Only the business workspace is used.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

native = Path(__file__).resolve().parents[1]
voice = "Xb7hH8MSUJpSbSDYk0k2"
model = "eleven_flash_v2_5"


def render():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate", action="store_true")
    parser.add_argument("--en", action="store_true")
    args = parser.parse_args()
    lang = "en" if args.en else "uk"
    out = native.parent / "dist" / ("eleven-en" if args.en else "eleven")
    key = os.environ.pop("ELEVENLABS_API_KEY", None)
    lines = json.loads(subprocess.check_output(
        ["node", "tests/demo.cjs", "--script"] + (["--en"] if args.en else []), cwd=native, text=True))
    pending = []
    for index, text in enumerate(lines):
        if not text:
            continue
        clip = out / f"line{index}.mp3"
        fingerprint = hashlib.sha256((voice + model + (lang if args.en else "") + text).encode()).hexdigest()
        stamp = clip.with_suffix(".sha256")
        if clip.exists() and stamp.exists() and stamp.read_text() == fingerprint:
            continue
        pending.append((text, clip, stamp, fingerprint))
    # Reserve enough for each clip rounded up individually.
    cost = sum(math.ceil(len(row[0]) / 2) for row in pending)
    print(f"{len(pending)} pending clips, reserve {cost} Flash credits")
    if not args.generate:
        return

    import requests
    if not key:
        raise SystemExit("Supply the ElevenLabs workspace key through the environment.")
    headers = {"xi-api-key": key}
    response = requests.get("https://api.elevenlabs.io/v1/user/subscription",
                            headers=headers, timeout=15, allow_redirects=False)
    response.raise_for_status()
    usage = response.json()
    if usage.get("tier") != "growing_business" or usage.get("status") != "active":
        raise SystemExit("Expected the active business workspace. No speech requested.")
    if usage["character_limit"] - usage["character_count"] < cost:
        raise SystemExit("Insufficient included credits. No speech requested.")
    out.mkdir(parents=True, exist_ok=True)
    for text, clip, stamp, fingerprint in pending:
        response = requests.post(
            f"https://api.elevenlabs.io/v1/text-to-speech/{voice}",
            headers=headers, timeout=60, allow_redirects=False,
            json={"text": text, "language_code": lang, "model_id": model})
        if response.status_code != 200 or not response.headers.get("Content-Type", "").startswith("audio/"):
            raise SystemExit(f"Speech generation stopped at {clip.name} (HTTP {response.status_code})")
        with tempfile.NamedTemporaryFile(dir=out) as tmp:
            tmp.write(response.content)
            tmp.flush()
            subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", tmp.name,
                            "-f", "null", "-"], check=True)
            clip.write_bytes(response.content)
        stamp.write_text(fingerprint)
        print("Ready", clip.name, flush=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(out / "line4.mp3"),
                    "-ar", "24000", "-ac", "1", "-c:a", "pcm_s16le",
                    str(out / "phrase.wav")], check=True)


if __name__ == "__main__":
    render()
