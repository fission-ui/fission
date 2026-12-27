// A seekable, silent test pattern, generated locally without external media.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

function createClip() {
  const temp = mkdtempSync(join(tmpdir(), "island-video-"));
  const file = join(temp, "clip.webm");
  try {
    execFileSync("ffmpeg", [
      "-loglevel", "error", "-f", "lavfi", "-i", "color=c=teal:s=160x90:r=10:d=12",
      "-an", "-c:v", "libvpx", "-g", "10", "-threads", "1", file,
    ]);
    return readFileSync(file);
  } finally {
    rmSync(file, { force: true });
    rmdirSync(temp);
  }
}

// Browsers use range requests for metadata and seeking. Serve a fresh range
// from one small buffer instead of depending on any particular host server.
export function mediaResponse() {
  const clip = createClip();
  return (req, res) => {
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range || "");
    const start = range ? Number(range[1]) : 0;
    const end = range?.[2] ? Math.min(Number(range[2]), clip.length - 1) : clip.length - 1;
    res.setHeader("Accept-Ranges", "bytes");
    res.setHeader("Content-Type", "video/webm");
    if (start > end) {
      res.writeHead(416, { "Content-Range": "bytes */" + clip.length }).end();
      return;
    }
    res.setHeader("Content-Length", end - start + 1);
    if (range) res.writeHead(206, { "Content-Range": `bytes ${start}-${end}/${clip.length}` });
    res.end(clip.subarray(start, end + 1));
  };
}
