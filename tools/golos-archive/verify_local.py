"""Explicit local integration check. Compares a real pair, prints counts only."""
import argparse
import asyncio
import base64
import io
import json
from pathlib import Path
import re
import wave

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

from golos_archive import ID, NAME, ROOT, read_entry


async def verify(key):
    if not re.fullmatch(ID, key):
        raise ValueError("Invalid ID")
    meta, _ = read_entry(ROOT, key)
    if meta["transcript"] is None or meta["wav"] is None:
        raise ValueError("Both files required")
    txt, wav = (ROOT / (key + suffix) for suffix in (".txt", ".wav"))
    before = [p.stat() for p in (txt, wav)]
    exe = Path(__file__).resolve().with_name("golos-archive")
    params = StdioServerParameters(command=str(exe), env={"HOME": str(Path.home())})
    async with stdio_client(params) as pipes, ClientSession(*pipes) as session:
        await session.initialize()
        if [t.name for t in (await session.list_tools()).tools] != [NAME]:
            raise RuntimeError("Unexpected tool set")
        result = await session.call_tool(NAME, {"id": key})
        if result.isError or len(result.content) != 1 or json.loads(result.content[0].text) != meta:
            raise RuntimeError("Metadata mismatch")
        if meta["transcript"].encode() != txt.read_bytes():
            raise RuntimeError("TXT mismatch")
        pieces = 0
        offset = 0
        with wave.open(str(wav)) as original:
            while offset is not None:
                result = await session.call_tool(NAME, {"id": key, "audio_start_s": offset})
                if result.isError or len(result.content) != 2 or pieces >= 180:
                    raise RuntimeError("Audio page missing")
                data = base64.b64decode(result.content[1].data, validate=True)
                with wave.open(io.BytesIO(data)) as clip:
                    if (clip.getparams()[:3] != original.getparams()[:3]
                            or original.tell() != offset * original.getframerate()
                            or clip.readframes(clip.getnframes()) != original.readframes(clip.getnframes())):
                        raise RuntimeError("PCM mismatch")
                offset = json.loads(result.content[0].text)["next_start_s"]
                pieces += 1
            if original.tell() != original.getnframes():
                raise RuntimeError("Incomplete audio")
    for prior, p in zip(before, (txt, wav)):
        now = p.stat()
        if (prior.st_ino, prior.st_size, prior.st_mtime_ns) != (now.st_ino, now.st_size, now.st_mtime_ns):
            raise RuntimeError("File changed")
    print("OK", len(meta["transcript"]), "chars,", pieces, "pages,", meta["wav"]["samples"], "samples")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("id")
    asyncio.run(verify(parser.parse_args().id))
