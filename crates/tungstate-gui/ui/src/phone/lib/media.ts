// A photo's, video's or song's details as Info lists them: plain names for
// codecs ("HEVC (H.265)", not `video/hevc`), and only what the file says.

import type { MediaInfo } from "../../engine/types";

const CODEC: Record<string, string> = {
  "video/hevc": "HEVC (H.265)",
  "video/avc": "H.264",
  "video/av01": "AV1",
  "video/x-vnd.on2.vp9": "VP9",
  "video/x-vnd.on2.vp8": "VP8",
  "video/mp4v-es": "MPEG-4",
  "video/3gpp": "H.263",
  "video/dolby-vision": "Dolby Vision",
  "video/mpeg2": "MPEG-2",
  "audio/mp4a-latm": "AAC",
  "audio/mpeg": "MP3",
  "audio/opus": "Opus",
  "audio/vorbis": "Vorbis",
  "audio/flac": "FLAC",
  "audio/raw": "PCM",
  "audio/ac3": "Dolby Digital",
  "audio/eac3": "Dolby Digital Plus",
  "audio/3gpp": "AMR",
  "audio/amr-wb": "AMR-WB",
};

/** A codec's everyday name, or its type with the `video/` taken off. */
export const codecName = (mime: string): string => CODEC[mime.toLowerCase()] ?? mime.replace(/^(video|audio)\/(x-)?/i, "").toUpperCase();

/** "1:02:03" or "4:05". */
export function clock(ms: number): string {
  const all = Math.round(ms / 1000);
  const h = Math.floor(all / 3600);
  const m = Math.floor((all % 3600) / 60);
  const s = String(all % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

function rate(bits: number): string {
  if (bits >= 1_000_000) return `${(bits / 1_000_000).toFixed(bits >= 10_000_000 ? 0 : 1)} Mbit/s`;
  return `${Math.round(bits / 1000)} kbit/s`;
}

/** The rows Info adds for a media file, as `[label, value]`. */
export function mediaRows(info: MediaInfo): [string, string][] {
  const rows: [string, string][] = [];
  if (info.mime) rows.push(["Format", info.mime]);
  if (info.durationMs) rows.push(["Length", clock(info.durationMs)]);
  if (info.width && info.height) {
    // Shown as it plays: a phone video filmed upright is stored on its side.
    const upright = info.rotation === 90 || info.rotation === 270;
    const [w, h] = upright ? [info.height, info.width] : [info.width, info.height];
    rows.push(["Picture", `${w} × ${h}`]);
  }
  if (info.frameRate) rows.push(["Frame rate", `${Math.round(info.frameRate * 100) / 100} fps`]);
  if (info.videoCodec) rows.push(["Video", codecName(info.videoCodec)]);
  if (info.audioCodec) {
    const extra = [info.sampleRate ? `${(info.sampleRate / 1000).toFixed(1)} kHz` : "", info.channels === 1 ? "mono" : info.channels === 2 ? "stereo" : info.channels ? `${info.channels} channels` : ""].filter(Boolean);
    rows.push(["Sound", [codecName(info.audioCodec), ...extra].join(", ")]);
  }
  if (info.bitrate) rows.push(["Bitrate", rate(info.bitrate)]);
  return rows;
}
