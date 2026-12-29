package com.thxrul.kokis.platform

import android.content.Context
import android.net.Uri
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.lang.ref.WeakReference

/** Listener invoked when Android Auto requests playback of a synced library item. */
fun interface AutomotivePlayListener {
    fun onPlayItem(id: String, kind: String)
}

/**
 * Thread-safe Android Auto browse tree repository backed by an in-memory cache and atomic JSON
 * persistence at `File(context.filesDir, "kokis_auto_library.json")`.
 *
 * Tree hierarchy:
 * - Root: [ROOT_ID] (`"kokis_root"`) -> browsable section folders `"section:<id>"`
 * - Section folder: `"section:<id>"` -> playable track/playlist/album items (`"<kind>:<id>"`)
 */
class KokisAutoBrowseTree(context: Context) {

    private val appContext: Context = context.applicationContext
    private val cacheLock = Any()
    private val ioLock = Any()

    private var loadedFromDisk: Boolean = false
    private var cachedSections: List<AutomotiveSectionData> = emptyList()
    private var playListenerRef: WeakReference<AutomotivePlayListener>? = null

    init {
        setActiveInstance(this)
    }

    /** Registers the listener that receives play requests from Android Auto. */
    fun setPlayListener(listener: AutomotivePlayListener) {
        synchronized(cacheLock) {
            playListenerRef = WeakReference(listener)
        }
    }

    /** Clears the play listener if it matches [listener]. */
    fun clearPlayListener(listener: AutomotivePlayListener) {
        synchronized(cacheLock) {
            if (playListenerRef?.get() === listener) {
                playListenerRef = null
            }
        }
    }

    /**
     * Sanitizes [sections], updates the in-memory browse cache, and atomically persists the JSON
     * file (`temp + sync + rename`) into `filesDir/kokis_auto_library.json`.
     */
    fun updateSections(sections: List<AutomotiveSectionData>): List<AutomotiveSectionData> {
        val sanitized = sanitizeAutomotiveSections(sections)
        synchronized(cacheLock) {
            cachedSections = sanitized
            loadedFromDisk = true
        }
        persistAtomically(sanitized)
        return sanitized
    }

    /** Returns the current sanitized browse sections, loading from disk on first access. */
    fun getSections(): List<AutomotiveSectionData> {
        synchronized(cacheLock) {
            if (loadedFromDisk) {
                return cachedSections
            }
        }
        val fromDisk = readFromDisk()
        synchronized(cacheLock) {
            if (!loadedFromDisk) {
                cachedSections = fromDisk
                loadedFromDisk = true
            }
            return cachedSections
        }
    }

    /** Builds the Media3 root folder [MediaItem] (`ROOT_ID = "kokis_root"`). */
    fun getRootItem(): MediaItem {
        val metadata = MediaMetadata.Builder()
            .setTitle(ROOT_TITLE)
            .setIsBrowsable(true)
            .setIsPlayable(false)
            .setMediaType(MediaMetadata.MEDIA_TYPE_FOLDER_MIXED)
            .build()
        return MediaItem.Builder()
            .setMediaId(ROOT_ID)
            .setMediaMetadata(metadata)
            .build()
    }

    /** Returns direct Media3 children for [ROOT_ID] or a `"section:<id>"` folder. */
    fun getChildren(parentId: String): List<MediaItem> {
        val sections = getSections()
        if (parentId == ROOT_ID) {
            return sections.map { buildSectionMediaItem(it) }
        }
        if (parentId.startsWith(SECTION_ID_PREFIX)) {
            val sectionId = parentId.removePrefix(SECTION_ID_PREFIX)
            val section = sections.firstOrNull { it.id == sectionId } ?: return emptyList()
            return section.items.map { buildPlayableMediaItem(it) }
        }
        return emptyList()
    }

    /** Resolves a Media3 [MediaItem] by root ID, `"section:<id>"`, `"<kind>:<id>"`, or raw item ID. */
    fun getItem(mediaId: String): MediaItem? {
        if (mediaId == ROOT_ID) {
            return getRootItem()
        }
        val sections = getSections()
        if (mediaId.startsWith(SECTION_ID_PREFIX)) {
            val sectionId = mediaId.removePrefix(SECTION_ID_PREFIX)
            val section = sections.firstOrNull { it.id == sectionId } ?: return null
            return buildSectionMediaItem(section)
        }
        val item = findItem(sections, mediaId) ?: return null
        return buildPlayableMediaItem(item)
    }

    /**
     * Dispatches a play request for [mediaId] (accepting `"<kind>:<id>"` or a raw item ID from the
     * synced library) to the registered [AutomotivePlayListener].
     *
     * Returns `true` if a valid item was dispatched to an active listener, `false` otherwise.
     */
    fun dispatchPlay(mediaId: String): Boolean {
        val sections = getSections()
        val matched = findItem(sections, mediaId)
        val resolvedPair: Pair<String, String> = if (matched != null) {
            matched.id to matched.kind
        } else {
            parseQualifiedMediaId(mediaId) ?: return false
        }

        val (id, kind) = resolvedPair
        if (!isValidAutomotiveId(id) || kind !in VALID_AUTOMOTIVE_KINDS) {
            return false
        }

        val listener = synchronized(cacheLock) { playListenerRef?.get() } ?: return false
        listener.onPlayItem(id, kind)
        return true
    }

    private fun buildSectionMediaItem(section: AutomotiveSectionData): MediaItem {
        val title = section.title.ifBlank { section.id }
        val metadata = MediaMetadata.Builder()
            .setTitle(title)
            .setIsBrowsable(true)
            .setIsPlayable(false)
            .setMediaType(MediaMetadata.MEDIA_TYPE_FOLDER_MIXED)
            .build()
        return MediaItem.Builder()
            .setMediaId("$SECTION_ID_PREFIX${section.id}")
            .setMediaMetadata(metadata)
            .build()
    }

    private fun buildPlayableMediaItem(item: AutomotiveItemData): MediaItem {
        val mediaType = when (item.kind) {
            "playlist" -> MediaMetadata.MEDIA_TYPE_PLAYLIST
            "album" -> MediaMetadata.MEDIA_TYPE_ALBUM
            else -> MediaMetadata.MEDIA_TYPE_MUSIC
        }

        val metadataBuilder = MediaMetadata.Builder()
            .setTitle(item.title.ifBlank { item.id })
            .setSubtitle(item.subtitle)
            .setIsBrowsable(false)
            .setIsPlayable(true)
            .setMediaType(mediaType)

        if (isAllowedArtworkUrl(item.artworkUrl)) {
            metadataBuilder.setArtworkUri(Uri.parse(item.artworkUrl))
        }

        return MediaItem.Builder()
            .setMediaId(formatItemMediaId(item.kind, item.id))
            .setMediaMetadata(metadataBuilder.build())
            .build()
    }

    private fun findItem(
        sections: List<AutomotiveSectionData>,
        mediaId: String
    ): AutomotiveItemData? {
        for (section in sections) {
            for (item in section.items) {
                if (formatItemMediaId(item.kind, item.id) == mediaId) {
                    return item
                }
            }
        }
        for (section in sections) {
            for (item in section.items) {
                if (item.id == mediaId) {
                    return item
                }
            }
        }
        return null
    }

    private fun parseQualifiedMediaId(mediaId: String): Pair<String, String>? {
        val colonIdx = mediaId.indexOf(':')
        if (colonIdx <= 0 || colonIdx == mediaId.lastIndex) return null
        val kind = mediaId.substring(0, colonIdx)
        val id = mediaId.substring(colonIdx + 1)
        if (kind !in VALID_AUTOMOTIVE_KINDS || !isValidAutomotiveId(id)) return null
        return id to kind
    }

    private fun persistAtomically(sections: List<AutomotiveSectionData>) {
        val jsonPayload = serializeSectionsJson(sections).toByteArray(Charsets.UTF_8)
        synchronized(ioLock) {
            val dir = appContext.filesDir
            if (!dir.exists() && !dir.mkdirs()) {
                throw IOException("Failed to create application files directory")
            }
            val targetFile = File(dir, LIBRARY_FILE_NAME)
            val tempFile = File(dir, "$LIBRARY_FILE_NAME.tmp")
            try {
                FileOutputStream(tempFile).use { output ->
                    output.write(jsonPayload)
                    output.flush()
                    try {
                        output.fd.sync()
                    } catch (_: IOException) {
                        // Best-effort fsync on filesystems that support descriptor sync.
                    }
                }
                if (!tempFile.renameTo(targetFile)) {
                    if (targetFile.exists() && !targetFile.delete()) {
                        throw IOException("Failed to replace existing automotive library file")
                    }
                    if (!tempFile.renameTo(targetFile)) {
                        throw IOException("Failed to atomically move automotive library file")
                    }
                }
            } catch (ex: IOException) {
                if (tempFile.exists()) {
                    tempFile.delete()
                }
                throw ex
            }
        }
    }

    private fun readFromDisk(): List<AutomotiveSectionData> {
        val raw = synchronized(ioLock) {
            val targetFile = File(appContext.filesDir, LIBRARY_FILE_NAME)
            if (!targetFile.exists() || !targetFile.isFile) {
                return emptyList()
            }
            try {
                targetFile.readText(Charsets.UTF_8)
            } catch (_: IOException) {
                return emptyList()
            }
        }
        return deserializeSectionsJson(raw)
    }

    companion object {
        const val ROOT_ID: String = "kokis_root"
        const val SECTION_ID_PREFIX: String = "section:"
        const val LIBRARY_FILE_NAME: String = "kokis_auto_library.json"
        private const val ROOT_TITLE: String = "Kokis"
        private const val SCHEMA_VERSION: Int = 1

        private val instanceLock = Any()
        private var activeTreeRef: WeakReference<KokisAutoBrowseTree>? = null

        fun formatItemMediaId(kind: String, id: String): String = "$kind:$id"

        fun activeInstance(): KokisAutoBrowseTree? = synchronized(instanceLock) {
            activeTreeRef?.get()
        }

        private fun setActiveInstance(tree: KokisAutoBrowseTree) = synchronized(instanceLock) {
            activeTreeRef = WeakReference(tree)
        }

        internal fun serializeSectionsJson(sections: List<AutomotiveSectionData>): String {
            val sectionsArray = JSONArray()
            for (section in sections) {
                val itemsArray = JSONArray()
                for (item in section.items) {
                    val itemObj = JSONObject().apply {
                        put("id", item.id)
                        put("title", item.title)
                        put("subtitle", item.subtitle)
                        put("kind", item.kind)
                        if (item.artworkUrl != null) {
                            put("artworkUrl", item.artworkUrl)
                        } else {
                            put("artworkUrl", JSONObject.NULL)
                        }
                    }
                    itemsArray.put(itemObj)
                }
                val sectionObj = JSONObject().apply {
                    put("id", section.id)
                    put("title", section.title)
                    put("items", itemsArray)
                }
                sectionsArray.put(sectionObj)
            }

            return JSONObject().apply {
                put("version", SCHEMA_VERSION)
                put("sections", sectionsArray)
            }.toString()
        }

        internal fun deserializeSectionsJson(raw: String): List<AutomotiveSectionData> {
            if (raw.isBlank()) return emptyList()
            val root = try {
                JSONObject(raw)
            } catch (_: JSONException) {
                return emptyList()
            }
            val sectionsArray = root.optJSONArray("sections") ?: return emptyList()
            val parsed = ArrayList<AutomotiveSectionData>(sectionsArray.length())

            for (i in 0 until sectionsArray.length()) {
                val sectionObj = sectionsArray.optJSONObject(i) ?: continue
                val sectionId = sectionObj.optString("id", "")
                val sectionTitle = sectionObj.optString("title", "")
                val itemsArray = sectionObj.optJSONArray("items")
                val items = ArrayList<AutomotiveItemData>(itemsArray?.length() ?: 0)

                if (itemsArray != null) {
                    for (j in 0 until itemsArray.length()) {
                        val itemObj = itemsArray.optJSONObject(j) ?: continue
                        val artworkUrl = if (itemObj.isNull("artworkUrl")) {
                            null
                        } else {
                            itemObj.optString("artworkUrl", "").takeIf { it.isNotEmpty() }
                        }
                        items.add(
                            AutomotiveItemData(
                                id = itemObj.optString("id", ""),
                                title = itemObj.optString("title", ""),
                                subtitle = itemObj.optString("subtitle", ""),
                                kind = itemObj.optString("kind", ""),
                                artworkUrl = artworkUrl
                            )
                        )
                    }
                }

                parsed.add(
                    AutomotiveSectionData(
                        id = sectionId,
                        title = sectionTitle,
                        items = items
                    )
                )
            }

            return sanitizeAutomotiveSections(parsed)
        }
    }
}
