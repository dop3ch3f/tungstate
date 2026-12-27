# Slice F3a tour: the smart search gate

The plan put a test before any smart-search work. Can the phone read text
in pictures (OCR) and match photos to words ("a receipt", "cats on a sofa")
on its own, at a size and speed worth shipping? If not, stop and re-plan.

**It passed.** It also changed one plan decision: we don't need ONNX Runtime.

## 1. One engine, not two

The plan said OCR with `ocrs` and the photo model through ONNX Runtime
(`ort`). `ocrs` runs on its own pure-Rust engine, `rten`, and `rten` loads
ONNX files and runs CLIP models too. So both jobs run on `rten`:

- no native ONNX Runtime library to build for Android, ship and keep
  updated;
- it cross-compiled to Android arm64 on the first try with the NDK linker;
- it uses the phone's ARM SIMD (NEON) and all its cores.

## 2. Which photo model

| Model | Licence | Download (quantized) | Verdict |
|---|---|---|---|
| MobileCLIP-S0 (Apple) | research only, "does not include … use in any commercial product" | 55 MB | ruled out |
| CLIP ViT-B/32 (OpenAI) | MIT | 154 MB (89 MB photo side, 64.5 MB text side) | used |

The OCR models are another 12 MB (2.5 MB finding text, 9.7 MB reading it).
OCR reads the Latin alphabet only, as the plan expected.

## 3. Numbers

Measured with `docs/spikes/f3a-smart` (a small program, not the app) on the
Mac and on the arm64 emulator (4 cores):

| Step | Mac | Emulator |
|---|---|---|
| CLIP, one photo (512 px thumbnail) | ~30 ms | 88 ms |
| CLIP, one full 12 MP photo | | 237 ms |
| CLIP, one search phrase | 7 ms | 15–25 ms |
| OCR, a receipt | 138 ms | 565 ms |
| OCR, a thumbnail | | 140 ms |
| OCR, a full 12 MP photo | | 492 ms |
| Peak memory | | 195 MB (thumbnails), 350 MB (12 MP) |
| Added to the app's code | | 5.9 MB, about 2.3 MB compressed |

Correctness: every test picture's best match was the right phrase (horses,
cats on a sofa, a receipt, an app icon), with identical scores on the Mac
and the emulator. OCR read the receipt's lines, prices, total and date.
One price came out as "4. 20", so search must match numbers loosely.

## 4. What this means for F3b–F3e

- **Read thumbnails, not originals.** Android hands out ready-made 512 px
  thumbnails. They make CLIP 2.7× faster and OCR 3.5× faster, and cut memory
  nearly in half.
- **A rough budget for 10,000 photos** if the S24 is about 1.5× slower than
  the emulator: CLIP about 25 minutes; OCR on every photo another 25 to 80.
  That fits the planned user-started, pausable job. F3c may decide to OCR
  only pictures likely to hold text (screenshots, documents, ones CLIP
  scores as paper or a screen).
- **Matches are close calls.** Right answers scored about 0.26 to 0.30 and
  wrong ones 0.16 to 0.22. Search should rank rather than cut off at a fixed
  score.
- **Host the models ourselves, with pinned hashes.** `ocrs` says its
  download links aren't guaranteed to last. The CLIP files' tokenizer also
  needed one field added (`ignore_merges`) before `rten-text` would read it.
  We'd ship that fixed copy.

## 5. Not checked

- **A real phone.** The emulator runs on the Mac's own cores, so these are
  estimates for the S24. The spike rebuilds in one command (below) and runs
  over `adb` on any phone.
- **Battery and heat** over a long run.

## Rerunning it

```sh
cd docs/spikes/f3a-smart
NDK=~/Library/Android/sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/darwin-x86_64/bin
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$NDK/aarch64-linux-android24-clang \
  cargo build --release --target aarch64-linux-android
# push the binary, the models and some pictures to /data/local/tmp, then:
./smart-spike ocr text-detection.onnx text-recognition.onnx receipt.jpg
./smart-spike clip vision_model_quantized.onnx text_model_quantized.onnx tokenizer-fixed.json \
  --images a.jpg b.jpg --captions "a receipt" "a dog"
```

Models: `https://ocrs-models.s3-accelerate.amazonaws.com/text-{detection,recognition}.onnx`
and `Xenova/clip-vit-base-patch32` on Hugging Face (`onnx/vision_model_quantized.onnx`,
`onnx/text_model_quantized.onnx`, `tokenizer.json`).
