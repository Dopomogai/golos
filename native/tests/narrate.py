"""Prepare only the fixed public demo script. Default to an offline cost estimate.

Run from the video toolkit's Python environment. --generate requests paid TTS
only after a full quota check. The key stays inside the existing el-tts helper.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import tempfile

native = Path(__file__).resolve().parents[1]
out = native.parent / "dist" / "eleven"
voice = "Xb7hH8MSUJpSbSDYk0k2"
model = "eleven_flash_v2_5"


def render():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate", action="store_true")
    args = parser.parse_args()
    lines = json.loads(subprocess.check_output(
        ["node", "tests/demo.cjs", "--script"], cwd=native, text=True))
    pending = []
    for index, text in enumerate(lines):
        if not text:
            continue  # The demo WAV has a separate track.
        clip = out / f"line{index}.mp3"
        fingerprint = hashlib.sha256((voice + model + text).encode()).hexdigest()
        stamp = clip.with_suffix(".sha256")
        if clip.exists() and stamp.exists() and stamp.read_text() == fingerprint:
            continue
        pending.append((text, clip, stamp, fingerprint))
    # Reserve enough for each clip rounded up individually.
    cost = sum(math.ceil(len(row[0]) / 2) for row in pending)
    print(f"{len(pending)} pending clips, reserve {cost} Flash credits")
    if not args.generate or not pending:
        return

    import requests
    import runpy
    helper = runpy.run_path(str(Path.home() / "video-toolkit/el-tts.py"))
    headers = {"xi-api-key": helper["load_key"]()}
    response = requests.get("https://api.elevenlabs.io/v1/user/subscription",
                            headers=headers, timeout=15, allow_redirects=False)
    response.raise_for_status()
    usage = response.json()
    if usage["character_limit"] - usage["character_count"] < cost:
        raise SystemExit("Insufficient included credits. No speech requested.")
    out.mkdir(parents=True, exist_ok=True)
    for text, clip, stamp, fingerprint in pending:
        response = requests.post(
            f"https://api.elevenlabs.io/v1/text-to-speech/{voice}",
            headers=headers, timeout=60, allow_redirects=False,
            json={"text": text, "language_code": "uk", "model_id": model})
        if response.status_code != 200 or not response.headers.get("Content-Type", "").startswith("audio/"):
            raise SystemExit(f"Speech generation stopped at {clip.name} (HTTP {response.status_code})")
        with tempfile.NamedTemporaryFile(dir=out) as tmp:
            tmp.write(response.content)
            tmp.flush()
            subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", tmp.name,
                            "-f", "null", "-"], check=True)
            clip.write_bytes(response.content)
        stamp.write_text(fingerprint)


if __name__ == "__main__":
    render()
