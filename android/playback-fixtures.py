"""Generate a synthetic HLS playlist for Android TV playback checks."""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
from urllib.parse import urlsplit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="Directory to create")
    parser.add_argument("base_url", help="HTTP address serving the output directory")
    parser.add_argument("--seconds", type=int, default=180, help="Duration per channel")
    args = parser.parse_args()
    url = urlsplit(args.base_url)
    if url.scheme not in ("http", "https") or not url.hostname or url.query or url.fragment:
        parser.error("base_url must be an HTTP(S) directory URL")
    if args.seconds < 2:
        parser.error("duration must be at least two seconds")
    if args.output.exists():
        parser.error("output directory already exists")
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        parser.error("ffmpeg is required")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        fixtures = Path(temp) / "fixtures"
        fixtures.mkdir()
        playlist = ["#EXTM3U"]
        for fps in (25, 50, 60):
            channel = f"{fps}fps"
            channel_dir = fixtures / channel
            channel_dir.mkdir()
            subprocess.run([
                ffmpeg, "-nostdin", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", f"testsrc2=size=1280x720:rate={fps}",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
                "-t", str(args.seconds), "-c:v", "libx264", "-preset", "veryfast",
                "-crf", "20", "-pix_fmt", "yuv420p", "-g", str(fps * 2),
                "-sc_threshold", "0", "-c:a", "aac", "-af", "volume=0.2",
                "-f", "hls", "-hls_time", "2", "-hls_playlist_type", "event",
                "-hls_flags", "independent_segments", "stream.m3u8",
            ], cwd=channel_dir, check=True)
            playlist.append(f'#EXTINF:-1 group-title="Playback checks",{fps} fps — H.264')
            playlist.append(f"{args.base_url.rstrip('/')}/{channel}/stream.m3u8")
        (fixtures / "playback.m3u").write_text("\n".join(playlist) + "\n", encoding="utf-8")
        fixtures.rename(args.output)
    print(f"Playlist: {args.base_url.rstrip('/')}/playback.m3u")


if __name__ == "__main__":
    main()
