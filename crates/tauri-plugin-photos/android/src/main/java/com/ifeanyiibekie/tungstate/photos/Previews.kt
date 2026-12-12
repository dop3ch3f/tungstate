package com.ifeanyiibekie.tungstate.photos

import android.app.Activity
import android.content.ContentUris
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.pdf.PdfRenderer
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.util.Log
import android.util.Size
import android.webkit.MimeTypeMap
import app.tauri.plugin.JSObject
import java.io.File
import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import kotlin.math.max
import kotlin.math.min

/**
 * Small pictures of files, by the phone's own decoders, so HEIC photos,
 * video frames, installer icons, song covers and PDF pages all come out,
 * rotated the way the camera meant; and text files drawn as a page.
 *
 * Each kind has more than one way to a picture, tried in turn. A phone that
 * cannot decode one video one way (an 8K HDR clip, say) often can another,
 * and every way that fails says why in logcat (tag `TungstatePreview`).
 *
 * No picture is one of two things, and the app treats them differently:
 * [Missed.forGood] when every way ran and none could make one (asked again
 * only once the file changes), or "not now" when a way took too long, the
 * phone was short of memory, or the file would not open (asked again in a
 * while).
 */
class Previews(private val activity: Activity) {
  companion object {
    private const val TAG = "TungstatePreview"
    /** As much of a text file as is ever drawn. */
    private const val TEXT_BYTES = 16 * 1024
    /** The longest one way may take. A decoder can hang on a clip it half
     *  understands, and a list waits on its answer. */
    private const val WAY_SECONDS = 8L
  }

  /** There is no picture: [forGood] if none can ever be made of this file. */
  class Missed(message: String, val forGood: Boolean) : Exception(message)

  private class TooLong : Exception()

  // Each way runs here, watched from the caller's thread, so a decoder that
  // never returns costs one of these threads and not a lane of the plugin.
  private val ways = Executors.newCachedThreadPool()

  /** Whether `shrink` will use a video decoder for this file: those go in a
   *  lane of their own, since a phone has only a few. */
  fun usesDecoder(path: String, how: String): Boolean =
    how == "start" || mimeOf(path).let { it.startsWith("video/") || it.startsWith("audio/") }

  /** `how`: "auto" by the file's ending, "text" as a page, or "start" for a
   *  video holding only its first frames (a partial copy from a connection).
   *  Throws [Missed] when there is no picture. */
  fun shrink(file: File, size: Int, how: String): Bitmap {
    val box = Size(size, size)
    // Free up lists photos by the library's own address rather than a path.
    if (file.path.startsWith("content:")) {
      if (Build.VERSION.SDK_INT < 29) throw Missed("no library thumbnails before Android 10", true)
      val uri = Uri.parse(file.path.replaceFirst("content:/", "content://"))
      return firstOf(file, "a library thumbnail", { activity.contentResolver.loadThumbnail(uri, box, null) })
    }
    if (how == "text") return firstOf(file, "a page of text", { textPage(file, size) })
    // Only the first frames are there: the start, never a second in.
    if (how == "start") return firstOf(file, "the first frame", { framed(file) { frameAt(size, 0L) } }, { softwareFrame(file, size) })
    val mime = mimeOf(file.path)
    return when {
      mime.startsWith("image/") -> firstOf(
        file, "a picture",
        { if (Build.VERSION.SDK_INT >= 29) ThumbnailUtils.createImageThumbnail(file, box, null) else sampled(file, size) },
        { fromLibrary(file, box, "images") },
      )
      mime.startsWith("video/") -> firstOf(
        file, "a frame",
        // The system's own thumbnail, the one the gallery shows, made once.
        { fromLibrary(file, box, "video") },
        { if (Build.VERSION.SDK_INT >= 29) ThumbnailUtils.createVideoThumbnail(file, box, null) else null },
        // A second in, past a fade from black; failing that, the very start.
        { framed(file) { frameAt(size, 1_000_000L) ?: frameAt(size, 0L) } },
        { if (Build.VERSION.SDK_INT >= 28) framed(file) { getFrameAtIndex(0)?.let { fit(it, size) } } else null },
        // The phone's hardware decoder refuses some clips outright; Android's
        // own software decoder is slower but reads what the format allows.
        { softwareFrame(file, size) },
      )
      mime.startsWith("audio/") -> firstOf(file, "a cover", { cover(file) }, { fromLibrary(file, box, "audio") })
      mime == "application/vnd.android.package-archive" -> firstOf(file, "an icon", { icon(file, size) })
      mime == "application/pdf" -> firstOf(file, "a page", { pdfPage(file, size) })
      else -> throw Missed("no picture for this kind of file", true)
    }
  }

  /** What Info lists for a photo, video or song. Fields the file does not
   *  carry are left out rather than guessed. */
  fun mediaInfo(file: File): JSObject {
    val out = JSObject()
    val mime = mimeOf(file.path)
    if (mime.startsWith("image/")) {
      val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
      BitmapFactory.decodeFile(file.path, bounds)
      if (bounds.outWidth > 0) {
        out.put("width", bounds.outWidth)
        out.put("height", bounds.outHeight)
      }
      (bounds.outMimeType ?: mime).let { out.put("mime", it) }
      return out
    }
    MediaMetadataRetriever().run {
      try {
        setDataSource(file.path)
        fun number(key: Int) = extractMetadata(key)?.toDoubleOrNull()
        extractMetadata(MediaMetadataRetriever.METADATA_KEY_MIMETYPE)?.let { out.put("mime", it) }
        number(MediaMetadataRetriever.METADATA_KEY_DURATION)?.let { out.put("durationMs", it.toLong()) }
        number(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.let { out.put("width", it.toInt()) }
        number(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.let { out.put("height", it.toInt()) }
        number(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.let { out.put("rotation", it.toInt()) }
        number(MediaMetadataRetriever.METADATA_KEY_BITRATE)?.let { out.put("bitrate", it.toLong()) }
        number(MediaMetadataRetriever.METADATA_KEY_CAPTURE_FRAMERATE)?.let { out.put("frameRate", it) }
      } catch (e: Exception) {
        Log.w(TAG, "no details of ${file.name}: $e")
      } finally {
        release()
      }
    }
    // The codecs, and the frame rate where the container gives none: only
    // the tracks know them.
    val tracks = MediaExtractor()
    try {
      tracks.setDataSource(file.path)
      for (i in 0 until tracks.trackCount) {
        val format = tracks.getTrackFormat(i)
        val type = format.getString(MediaFormat.KEY_MIME) ?: continue
        if (type.startsWith("video/") && !out.has("videoCodec")) {
          out.put("videoCodec", type)
          if (!out.has("frameRate") && format.containsKey(MediaFormat.KEY_FRAME_RATE)) {
            out.put("frameRate", runCatching { format.getInteger(MediaFormat.KEY_FRAME_RATE).toDouble() }.getOrElse { format.getFloat(MediaFormat.KEY_FRAME_RATE).toDouble() })
          }
        } else if (type.startsWith("audio/") && !out.has("audioCodec")) {
          out.put("audioCodec", type)
          if (format.containsKey(MediaFormat.KEY_SAMPLE_RATE)) out.put("sampleRate", format.getInteger(MediaFormat.KEY_SAMPLE_RATE))
          if (format.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) out.put("channels", format.getInteger(MediaFormat.KEY_CHANNEL_COUNT))
        }
      }
    } catch (e: Exception) {
      Log.w(TAG, "no tracks of ${file.name}: $e")
    } finally {
      tracks.release()
    }
    return out
  }

  /** The first of `tries` to give a picture, each held to [WAY_SECONDS].
   *  Throws [Missed]: for good if every way ran and gave nothing, "not now"
   *  if any was cut short or the file would not open, so it is asked for
   *  again later. */
  private fun firstOf(file: File, what: String, vararg tries: () -> Bitmap?): Bitmap {
    var cutShort = false
    for ((i, way) in tries.withIndex()) {
      val n = i + 1
      try {
        within(way)?.let { return it }
        Log.i(TAG, "way $n to $what of ${file.name} gave nothing")
      } catch (e: TooLong) {
        cutShort = true
        Log.w(TAG, "way $n to $what of ${file.name} took over ${WAY_SECONDS}s")
      } catch (e: OutOfMemoryError) {
        cutShort = true
        Log.w(TAG, "way $n to $what of ${file.name} ran out of memory")
      } catch (e: Exception) {
        // Android's thumbnail calls say "cannot decode this" with an
        // IOException too, so a failure only counts as "not now" below, if
        // the file itself would not open.
        Log.w(TAG, "way $n to $what of ${file.name} failed: $e")
      }
    }
    // On a card being unmounted, say. A library address is not a file here.
    if (!file.path.startsWith("content:") && runCatching { file.inputStream().use { it.read() } }.isFailure) cutShort = true
    Log.w(TAG, "no picture of ${file.name} (${mimeOf(file.path)}, ${file.length()} bytes)${if (cutShort) ", for now" else ""}")
    throw Missed(if (cutShort) "no picture of ${file.name} yet" else "no picture of ${file.name}", !cutShort)
  }

  /** `way`, given [WAY_SECONDS]. A native decoder ignores being interrupted,
   *  so one that hangs is left on its thread and the answer goes on without it. */
  private fun within(way: () -> Bitmap?): Bitmap? {
    val running = ways.submit(Callable { way() })
    try {
      return running.get(WAY_SECONDS, TimeUnit.SECONDS)
    } catch (e: TimeoutException) {
      running.cancel(true)
      throw TooLong()
    } catch (e: ExecutionException) {
      throw e.cause ?: e
    }
  }

  private fun mimeOf(path: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(path.substringAfterLast('.', "").lowercase()) ?: "*/*"

  /** The media library's thumbnail of a file it has indexed, found by path. */
  private fun fromLibrary(file: File, box: Size, kind: String): Bitmap? {
    if (Build.VERSION.SDK_INT < 29) return null
    val volume = MediaStore.VOLUME_EXTERNAL
    val collection = when (kind) {
      "video" -> MediaStore.Video.Media.getContentUri(volume)
      "audio" -> MediaStore.Audio.Media.getContentUri(volume)
      else -> MediaStore.Images.Media.getContentUri(volume)
    }
    // DATA is deprecated for writing, still answered for reading.
    @Suppress("DEPRECATION")
    val id = activity.contentResolver.query(
      collection, arrayOf(MediaStore.MediaColumns._ID), "${MediaStore.MediaColumns.DATA} = ?", arrayOf(file.path), null,
    )?.use { if (it.moveToFirst()) it.getLong(0) else null } ?: return null
    return activity.contentResolver.loadThumbnail(ContentUris.withAppendedId(collection, id), box, null)
  }

  /** Android 9 and earlier: decode at the nearest power of two above `size`. */
  private fun sampled(file: File, size: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, bounds)
    var sample = 1
    while (bounds.outWidth / (sample * 2) >= size && bounds.outHeight / (sample * 2) >= size) sample *= 2
    return BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample })
  }

  /** `use` on a retriever opened on the file's descriptor. A path is refused
   *  for some files that the app can open itself, under scoped storage. */
  private fun <T> framed(file: File, use: MediaMetadataRetriever.() -> T?): T? {
    val retriever = MediaMetadataRetriever()
    try {
      ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
        retriever.setDataSource(fd.fileDescriptor)
        return retriever.use()
      }
    } finally {
      retriever.release()
    }
  }

  /** The key frame nearest `atMicros`, scaled by the decoder where it can. */
  private fun MediaMetadataRetriever.frameAt(size: Int, atMicros: Long): Bitmap? =
    if (Build.VERSION.SDK_INT >= 27) {
      getScaledFrameAtTime(atMicros, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, size, size)
    } else {
      getFrameAtTime(atMicros, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)?.let { fit(it, size) }
    }

  private fun cover(file: File): Bitmap? = framed(file) { embeddedPicture?.let { BitmapFactory.decodeByteArray(it, 0, it.size) } }

  /**
   * The first key frame through one of Android's software decoders
   * (`c2.android.*`), for a clip the hardware decoders refuse. Only that frame
   * is fed in, then the end of the stream, so the decoder gives it up at once
   * rather than waiting on the frames that would follow it.
   */
  private fun softwareFrame(file: File, size: Int): Bitmap? {
    if (Build.VERSION.SDK_INT < 29) return null
    val extractor = MediaExtractor()
    var codec: MediaCodec? = null
    try {
      ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { extractor.setDataSource(it.fileDescriptor) }
      val track = (0 until extractor.trackCount).firstOrNull {
        extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true
      } ?: return null
      val format = extractor.getTrackFormat(track)
      val mime = format.getString(MediaFormat.KEY_MIME)!!
      val software = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { info ->
        !info.isEncoder && info.isSoftwareOnly && info.supportedTypes.any { it.equals(mime, ignoreCase = true) }
      } ?: return null
      extractor.selectTrack(track)
      extractor.seekTo(0, MediaExtractor.SEEK_TO_NEXT_SYNC)
      format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
      val decoder = MediaCodec.createByCodecName(software.name).also { codec = it }
      decoder.configure(format, null, null, 0)
      decoder.start()
      val info = MediaCodec.BufferInfo()
      var fed = false
      var ended = false
      // Bounded, as well as timed by `within`: a decoder that keeps answering
      // "try again" must not spin here for good.
      repeat(1000) {
        if (Thread.currentThread().isInterrupted) return null
        if (!ended) {
          val input = decoder.dequeueInputBuffer(10_000)
          if (input >= 0) {
            val read = if (fed) -1 else extractor.readSampleData(decoder.getInputBuffer(input)!!, 0)
            if (read > 0) {
              decoder.queueInputBuffer(input, 0, read, extractor.sampleTime, 0)
              fed = true
            } else {
              decoder.queueInputBuffer(input, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
              ended = true
            }
          }
        }
        val output = decoder.dequeueOutputBuffer(info, 10_000)
        if (output >= 0) {
          val picture = if (info.size > 0) decoder.getOutputImage(output)?.use { toBitmap(it, size) } else null
          decoder.releaseOutputBuffer(output, false)
          if (picture != null) return upright(picture, format)
          if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return null
        }
      }
      return null
    } finally {
      codec?.let { runCatching { it.stop() }; it.release() }
      extractor.release()
    }
  }

  /** An 8-bit YUV frame as a bitmap about `size` on its long side, reading
   *  only the pixels kept: a 4K frame for a list is one pixel in fifteen. */
  private fun toBitmap(image: Image, size: Int): Bitmap? {
    // A 10-bit HDR frame comes in another layout; its picture is left to the
    // ways before this one.
    if (image.format != ImageFormat.YUV_420_888) return null
    val crop = image.cropRect
    val step = max(1, max(crop.width(), crop.height()) / size)
    val w = max(1, crop.width() / step)
    val h = max(1, crop.height() / step)
    val (yp, up, vp) = image.planes
    val (ys, us, vs) = Triple(yp.buffer, up.buffer, vp.buffer)
    val pixels = IntArray(w * h)
    for (oy in 0 until h) {
      val y = crop.top + oy * step
      for (ox in 0 until w) {
        val x = crop.left + ox * step
        val luma = (ys.get(y * yp.rowStride + x * yp.pixelStride).toInt() and 0xff) - 16
        val cb = (us.get((y / 2) * up.rowStride + (x / 2) * up.pixelStride).toInt() and 0xff) - 128
        val cr = (vs.get((y / 2) * vp.rowStride + (x / 2) * vp.pixelStride).toInt() and 0xff) - 128
        // BT.601 video range, in fixed point (×1024).
        val c = max(0, luma) * 1192
        val r = ((c + 1634 * cr) shr 10).coerceIn(0, 255)
        val g = ((c - 833 * cr - 400 * cb) shr 10).coerceIn(0, 255)
        val b = ((c + 2066 * cb) shr 10).coerceIn(0, 255)
        pixels[oy * w + ox] = (0xff shl 24) or (r shl 16) or (g shl 8) or b
      }
    }
    return Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888)
  }

  /** Turned as the clip plays: a phone held upright records sideways and
   *  says so in the track. */
  private fun upright(picture: Bitmap, format: MediaFormat): Bitmap {
    val degrees = if (format.containsKey(MediaFormat.KEY_ROTATION)) format.getInteger(MediaFormat.KEY_ROTATION) else 0
    if (degrees % 360 == 0) return picture
    val turned = Bitmap.createBitmap(picture, 0, 0, picture.width, picture.height, Matrix().apply { postRotate(degrees.toFloat()) }, true)
    if (turned !== picture) picture.recycle()
    return turned
  }

  /** An installer's icon. Android reads it from the archive only once told
   *  where the archive is, hence the two source paths. */
  private fun icon(file: File, size: Int): Bitmap? {
    val pm = activity.packageManager
    val info = pm.getPackageArchiveInfo(file.path, 0)?.applicationInfo ?: return null
    info.sourceDir = file.path
    info.publicSourceDir = file.path
    val drawable = info.loadIcon(pm)
    val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
    // White behind it, since JPEG has no transparency and black would swallow dark icons.
    bitmap.eraseColor(Color.WHITE)
    drawable.setBounds(0, 0, size, size)
    drawable.draw(Canvas(bitmap))
    return bitmap
  }

  /** A PDF's first page, on white as it prints. A locked PDF throws, and
   *  keeps its mark. */
  private fun pdfPage(file: File, size: Int): Bitmap? =
    ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { fd ->
      val pdf = PdfRenderer(fd)
      try {
        if (pdf.pageCount == 0) return null
        val page = pdf.openPage(0)
        try {
          val scale = size.toFloat() / max(page.width, page.height)
          val bitmap = Bitmap.createBitmap(max(1, (page.width * scale).toInt()), max(1, (page.height * scale).toInt()), Bitmap.Config.ARGB_8888)
          bitmap.eraseColor(Color.WHITE)
          page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
          bitmap
        } finally {
          page.close()
        }
      } finally {
        pdf.close()
      }
    }

  /** The first lines of a text file, drawn on a page. Nothing for a file
   *  that turns out to be binary under a text ending. */
  private fun textPage(file: File, size: Int): Bitmap? {
    val bytes = ByteArray(min(TEXT_BYTES.toLong(), file.length()).toInt())
    val read = file.inputStream().use { input ->
      var n = 0
      while (n < bytes.size) {
        val got = input.read(bytes, n, bytes.size - n)
        if (got < 0) break
        n += got
      }
      n
    }
    if (read == 0) return null
    if ((0 until read).count { bytes[it] == 0.toByte() } > read / 100) return null
    val lines = String(bytes, 0, read, Charsets.UTF_8).replace("\t", "  ").lines()
    val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(bitmap)
    canvas.drawColor(Color.rgb(0xFB, 0xF8, 0xEE))
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      typeface = Typeface.MONOSPACE
      color = Color.rgb(0x22, 0x22, 0x22)
      textSize = size / 15f
    }
    val pad = size / 14f
    var y = pad + paint.textSize
    for (line in lines) {
      if (y > size - pad / 2) break
      canvas.drawText(line, 0, min(line.length, 120), pad, y, paint)
      y += paint.textSize * 1.3f
    }
    return bitmap
  }

  private fun fit(picture: Bitmap, size: Int): Bitmap {
    val scale = size.toFloat() / max(picture.width, picture.height)
    if (scale >= 1f) return picture
    return Bitmap.createScaledBitmap(picture, max(1, (picture.width * scale).toInt()), max(1, (picture.height * scale).toInt()), true)
  }
}
