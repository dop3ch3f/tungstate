package com.ifeanyiibekie.tungstate.photos

import android.app.Activity
import android.content.ContentUris
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.pdf.PdfRenderer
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
 */
class Previews(private val activity: Activity) {
  companion object {
    private const val TAG = "TungstatePreview"
    /** As much of a text file as is ever drawn. */
    private const val TEXT_BYTES = 16 * 1024
  }

  /** `how`: "auto" by the file's ending, "text" as a page, or "start" for a
   *  video holding only its first frames (a partial copy from a connection). */
  fun shrink(file: File, size: Int, how: String): Bitmap? {
    val box = Size(size, size)
    // Free up lists photos by the library's own address rather than a path.
    if (file.path.startsWith("content:")) {
      if (Build.VERSION.SDK_INT < 29) return null
      return activity.contentResolver.loadThumbnail(Uri.parse(file.path.replaceFirst("content:/", "content://")), box, null)
    }
    if (how == "text") return textPage(file, size)
    if (how == "start") return firstOf(file, "the first frame", { frame(file, size, 0L) })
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
        { frame(file, size, 1_000_000L) ?: frame(file, size, 0L) },
      )
      mime.startsWith("audio/") -> firstOf(file, "a cover", { cover(file) }, { fromLibrary(file, box, "audio") })
      mime == "application/vnd.android.package-archive" -> firstOf(file, "an icon", { icon(file, size) })
      mime == "application/pdf" -> firstOf(file, "a page", { pdfPage(file, size) })
      else -> null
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

  private fun firstOf(file: File, what: String, vararg ways: () -> Bitmap?): Bitmap? {
    for ((i, way) in ways.withIndex()) {
      try {
        way()?.let { return it }
        Log.i(TAG, "way ${i + 1} to $what of ${file.name} gave nothing")
      } catch (e: Exception) {
        Log.w(TAG, "way ${i + 1} to $what of ${file.name} failed: $e")
      } catch (e: OutOfMemoryError) {
        Log.w(TAG, "way ${i + 1} to $what of ${file.name} ran out of memory")
      }
    }
    Log.w(TAG, "no picture of ${file.name} (${mimeOf(file.path)}, ${file.length()} bytes)")
    return null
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

  /** The key frame nearest `atMicros`, scaled by the decoder where it can. */
  private fun frame(file: File, size: Int, atMicros: Long): Bitmap? = MediaMetadataRetriever().run {
    try {
      setDataSource(file.path)
      if (Build.VERSION.SDK_INT >= 27) {
        getScaledFrameAtTime(atMicros, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, size, size)
      } else {
        getFrameAtTime(atMicros, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)?.let { fit(it, size) }
      }
    } finally {
      release()
    }
  }

  private fun cover(file: File): Bitmap? = MediaMetadataRetriever().run {
    try {
      setDataSource(file.path)
      embeddedPicture?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }
    } finally {
      release()
    }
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
