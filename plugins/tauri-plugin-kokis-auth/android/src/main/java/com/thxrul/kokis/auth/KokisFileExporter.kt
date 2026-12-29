package com.thxrul.kokis.auth

import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException

/** Result returned by [KokisFileExporter.exportFile]. */
data class ExportResult(
    val exported: Boolean,
    val displayPath: String?
)

/**
 * Exports a local downloaded/generated file into Android's Downloads storage without requiring
 * runtime storage permissions.
 *
 * - API 29+ (`Build.VERSION_CODES.Q`): writes atomically to `MediaStore.Downloads` under
 *   `Downloads/Kokis Mobile/` using `IS_PENDING = 1` -> stream -> `IS_PENDING = 0` (deleting
 *   the pending row on any failure).
 * - API 24–28: writes atomically (temp file + rename) into
 *   `context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)/Kokis Mobile/`.
 */
object KokisFileExporter {

    private const val EXPORT_SUBDIR = "Kokis Mobile"
    private const val COPY_BUFFER_BYTES = 65_536

    fun exportFile(
        context: Context,
        sourcePath: String,
        suggestedName: String,
        mimeType: String
    ): ExportResult {
        if (!isValidExportSourcePath(sourcePath)) {
            throw IllegalArgumentException("Rejected invalid export source path")
        }

        val safeName = sanitizeExportFilename(suggestedName)
            ?: throw IllegalArgumentException("Rejected invalid export filename")
        val safeMimeType = sanitizeMimeType(mimeType)

        val sourceFile = File(sourcePath)
        val canonicalSource = try {
            sourceFile.canonicalFile
        } catch (_: IOException) {
            throw IllegalArgumentException("Could not resolve export source path")
        }
        if (!canonicalSource.exists() || !canonicalSource.isFile || !canonicalSource.canRead()) {
            throw IOException("Export source file does not exist or is unreadable")
        }

        val appContext = context.applicationContext
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            exportViaMediaStore(appContext, canonicalSource, safeName, safeMimeType)
        } else {
            exportViaExternalFilesDir(appContext, canonicalSource, safeName)
        }
    }

    private fun exportViaMediaStore(
        context: Context,
        sourceFile: File,
        safeName: String,
        safeMimeType: String
    ): ExportResult {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            throw IllegalStateException("MediaStore.Downloads requires API 29+")
        }

        val relativePath = "${Environment.DIRECTORY_DOWNLOADS}/$EXPORT_SUBDIR"
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, safeName)
            put(MediaStore.MediaColumns.MIME_TYPE, safeMimeType)
            put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }

        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IOException("Failed to create MediaStore Downloads entry")

        try {
            val outputStream = resolver.openOutputStream(uri, "w")
                ?: throw IOException("Failed to open destination stream for export")

            FileInputStream(sourceFile).use { input ->
                outputStream.use { output ->
                    input.copyTo(output, COPY_BUFFER_BYTES)
                    output.flush()
                }
            }

            val finalName = queryDisplayName(context, uri) ?: safeName
            val publishValues = ContentValues().apply {
                put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
            resolver.update(uri, publishValues, null, null)

            return ExportResult(
                exported = true,
                displayPath = "Downloads/$EXPORT_SUBDIR/$finalName"
            )
        } catch (ex: Throwable) {
            runCatching { resolver.delete(uri, null, null) }
            throw ex
        }
    }

    private fun queryDisplayName(context: Context, uri: android.net.Uri): String? {
        return try {
            context.contentResolver.query(
                uri,
                arrayOf(MediaStore.MediaColumns.DISPLAY_NAME),
                null,
                null,
                null
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val idx = cursor.getColumnIndex(MediaStore.MediaColumns.DISPLAY_NAME)
                    if (idx >= 0) cursor.getString(idx)?.takeIf { it.isNotBlank() } else null
                } else {
                    null
                }
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun exportViaExternalFilesDir(
        context: Context,
        sourceFile: File,
        safeName: String
    ): ExportResult {
        val downloadsRoot = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
            ?: throw IOException("App external downloads directory is unavailable")
        val targetDir = File(downloadsRoot, EXPORT_SUBDIR)
        if (!targetDir.exists() && !targetDir.mkdirs()) {
            throw IOException("Failed to create export directory")
        }

        val destination = resolveUniqueDestination(targetDir, safeName)
        val tempFile = File.createTempFile(".kokis-export-", ".tmp", targetDir)
        try {
            FileInputStream(sourceFile).use { input ->
                FileOutputStream(tempFile).use { output ->
                    input.copyTo(output, COPY_BUFFER_BYTES)
                    output.flush()
                    output.fd.sync()
                }
            }
            if (!tempFile.renameTo(destination)) {
                throw IOException("Failed to finalize exported file")
            }
            return ExportResult(
                exported = true,
                displayPath = "Downloads/$EXPORT_SUBDIR/${destination.name}"
            )
        } catch (ex: Throwable) {
            runCatching { tempFile.delete() }
            throw ex
        }
    }

    private fun resolveUniqueDestination(targetDir: File, safeName: String): File {
        val initial = File(targetDir, safeName)
        if (!initial.exists()) return initial

        val dotIdx = safeName.lastIndexOf('.')
        val stem = if (dotIdx > 0) safeName.substring(0, dotIdx) else safeName
        val ext = if (dotIdx > 0) safeName.substring(dotIdx) else ""

        for (index in 1..999) {
            val candidateName = "$stem ($index)$ext"
            if (candidateName.toByteArray(Charsets.UTF_8).size <= MAX_EXPORT_FILENAME_BYTES) {
                val candidate = File(targetDir, candidateName)
                if (!candidate.exists()) return candidate
            }
        }
        throw IOException("Too many exported files with the same name")
    }
}
