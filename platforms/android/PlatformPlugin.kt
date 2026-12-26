package rs.maui.file_manager

import android.app.Activity
import android.content.*
import android.os.Build
import android.provider.DocumentsContract as DC
import android.provider.DocumentsContract.Document as D
import org.json.*
import rs.maui.generated.MauiPluginHost

object PlatformPlugin {
    fun attach() {
        MauiPluginHost.register("file_manager") { activity, _, args, finish ->
            val request = args.getJSONObject(0)
            if (args.length() > 1) request.put("buffer", args.get(1))
            invoke(activity, request, finish)
        }
    }

    fun detach() {}

    private val io = java.util.concurrent.Executors.newFixedThreadPool(2)

    private fun invoke(a: Activity, r: JSONObject, done: (Any?, String?) -> Unit) {
        val op = r.getString("op")
        val resolver = a.contentResolver
        if (op == "capabilities") {
            val pick =
                Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).resolveActivity(a.packageManager) != null
            done(
                JSONObject()
                    .put("pickDirectory", pick)
                    .put("persistDirectory", pick)
                    .put("shareWorkspaces", SharedWorkspaces.enabled(a))
                    .put("openInFileManager", true),
                null,
            )
            return
        }
        if (op in listOf("open", "directory", "save")) {
            val intent =
                Intent(
                    when (op) {
                        "directory" -> Intent.ACTION_OPEN_DOCUMENT_TREE
                        "save" -> Intent.ACTION_CREATE_DOCUMENT
                        else -> Intent.ACTION_OPEN_DOCUMENT
                    }
                )
            if (op != "directory") {
                val types = mutableSetOf<String>()
                val filters = r.getJSONArray("types")
                for (i in 0 until filters.length()) {
                    val g = filters.getJSONObject(i)
                    val ext = g.getJSONArray("extensions")
                    for (j in 0 until ext.length()) android.webkit.MimeTypeMap.getSingleton()
                        .getMimeTypeFromExtension(ext.getString(j).lowercase())
                        ?.let { types.add(it) }
                    val mimes = g.getJSONArray("mimeTypes")
                    for (j in 0 until mimes.length()) types.add(mimes.getString(j))
                }
                intent.addCategory(Intent.CATEGORY_OPENABLE)
                intent.type = types.singleOrNull() ?: "*/*"
                if (types.size > 1) intent.putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
                if (op == "open")
                    intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, r.getBoolean("multiple"))
                if (op == "save")
                    intent.putExtra(Intent.EXTRA_TITLE, r.optString("suggestedName", "download"))
            }
            val initial = r.opt("initialDirectory") as? String
            if (initial != null && Build.VERSION.SDK_INT >= 26)
                intent.putExtra(
                    android.provider.DocumentsContract.EXTRA_INITIAL_URI,
                    android.net.Uri.parse(initial),
                )
            intent.addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
            )
            MauiPluginHost.launch(intent) { status, data ->
                if (status != Activity.RESULT_OK || data == null) {
                    done(JSONArray(), null)
                    return@launch
                }
                val uris = linkedSetOf<android.net.Uri>()
                data.data?.let { uris.add(it) }
                data.clipData?.let { c ->
                    for (i in 0 until c.itemCount) c.getItemAt(i).uri?.let { uris.add(it) }
                }
                io.execute {
                    try {
                        val entries = JSONArray()
                        for (uri in uris) {
                            if (r.getBoolean("persistent"))
                                resolver.takePersistableUriPermission(uri, data.flags and 3)
                            val item = stat(resolver, doc(uri)).put("path", uri.toString())
                            if (r.getBoolean("persistent")) item.put("bookmark", uri.toString())
                            entries.put(item)
                        }
                        done(entries, null)
                    } catch (e: Exception) {
                        done(null, MauiPluginHost.failure(e))
                    }
                }
            }
            return
        }
        if (op == "share" || op == "shared" || op == "sharing") {
            io.execute {
                try {
                    when (op) {
                        "sharing" -> done(SharedWorkspaces.enabled(a), null)
                        "shared" -> done(JSONArray(SharedWorkspaces.load(a).entries()), null)
                        else -> {
                            val roots = r.getJSONArray("roots")
                            val list =
                                (0 until roots.length()).map { i ->
                                    val root = roots.getJSONObject(i)
                                    listOf("id", "name", "path").associateWith {
                                        root.getString(it)
                                    }
                                }
                            SharedWorkspaces.replace(a, list, r.getBoolean("readOnly"))
                            done(null, null)
                        }
                    }
                } catch (e: Exception) {
                    done(null, MauiPluginHost.failure(e))
                }
            }
            return
        }
        if (op == "revoke") {
            val uri = android.net.Uri.parse(r.getString("bookmark"))
            val grant = resolver.persistedUriPermissions.firstOrNull { it.uri == uri }
            if (grant != null)
                resolver.releasePersistableUriPermission(
                    uri,
                    (if (grant.isReadPermission) 1 else 0) or
                        (if (grant.isWritePermission) 2 else 0),
                )
            done(null, null)
            return
        }
        val uri =
            android.net.Uri.parse(
                if (op == "restore") r.getString("bookmark") else r.getString("path")
            )
        if (op == "reveal") {
            val target =
                if (uri.scheme == "content") doc(uri)
                else
                    SharedWorkspaces.load(a).directoryUri(a, r.getString("path"))
                        ?: error("Share this workspace first")
            a.startActivity(
                Intent(Intent.ACTION_VIEW)
                    .setDataAndType(target, D.MIME_TYPE_DIR)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            )
            done(null, null)
            return
        }
        io.execute {
            try {
                done(operation(resolver, doc(uri), op, r), null)
            } catch (e: Exception) {
                done(null, MauiPluginHost.failure(e))
            }
        }
    }

    private fun doc(uri: android.net.Uri): android.net.Uri =
        if (uri.pathSegments.size == 2 && uri.pathSegments[0] == "tree")
            DC.buildDocumentUriUsingTree(uri, DC.getTreeDocumentId(uri))
        else uri

    private val columns =
        arrayOf(
            D.COLUMN_DOCUMENT_ID,
            D.COLUMN_DISPLAY_NAME,
            D.COLUMN_SIZE,
            D.COLUMN_MIME_TYPE,
            D.COLUMN_LAST_MODIFIED,
        )

    private fun item(uri: android.net.Uri, c: android.database.Cursor) =
        JSONObject()
            .put("path", uri.toString())
            .put("name", c.getString(1) ?: uri.lastPathSegment)
            .put("size", if (c.isNull(2)) null else c.getLong(2))
            .put("mime", c.getString(3))
            .put("directory", c.getString(3) == D.MIME_TYPE_DIR)
            .put("modified", if (c.isNull(4)) null else c.getLong(4))

    private fun stat(res: ContentResolver, u: android.net.Uri): JSONObject =
        res.query(u, columns, null, null, null)?.use {
            check(it.moveToFirst())
            item(u, it)
        } ?: error("Missing document")

    private fun list(res: ContentResolver, u: android.net.Uri): List<JSONObject> {
        val out = mutableListOf<JSONObject>()
        val children = DC.buildChildDocumentsUriUsingTree(u, DC.getDocumentId(u))
        res.query(children, columns, null, null, null)?.use { c ->
            while (c.moveToNext()) out.add(item(DC.buildDocumentUriUsingTree(u, c.getString(0)), c))
        } ?: error("Cannot list folder")
        return out
    }

    private fun operation(
        res: ContentResolver,
        u: android.net.Uri,
        op: String,
        r: JSONObject,
    ): Any? {
        return when (op) {
            "copy" -> {
                val target = doc(android.net.Uri.parse(r.getString("destination")))
                require(target.scheme == "content") { "Expected a writable document URI" }
                if (u != target) {
                    val input =
                        if (u.scheme == null) java.io.File(r.getString("path")).inputStream()
                        else res.openInputStream(u) ?: error("Unable to open source")
                    input.use { source ->
                        val output =
                            res.openOutputStream(target, "wt")
                                ?: error("Unable to open destination")
                        output.use { sink -> source.copyTo(sink, 128 * 1024) }
                    }
                }
                null
            }
            "stat" -> stat(res, u)
            "restore" ->
                stat(res, u)
                    .put("path", r.getString("bookmark"))
                    .put("bookmark", r.getString("bookmark"))
            "list" -> JSONArray(list(res, u))
            "child",
            "install" -> {
                val name = r.getString("name")
                val old = list(res, u).firstOrNull { it.getString("name") == name }
                if (old != null && op == "install" && !r.getBoolean("overwrite"))
                    error("File exists")
                val dir = op == "child"
                if (old != null) check(dir == old.getBoolean("directory"))
                if (dir && old == null) check(r.getBoolean("create"))
                val uri =
                    if (old != null) android.net.Uri.parse(old.getString("path"))
                    else
                        DC.createDocument(
                            res,
                            u,
                            if (dir) D.MIME_TYPE_DIR else "application/octet-stream",
                            name,
                        ) ?: error("Create failed")
                if (dir) stat(res, uri) else operation(res, uri, "write", r)
            }
            "read" ->
                res.openInputStream(u)!!.use { stream ->
                    var offset = r.getLong("offset")
                    while (offset > 0) {
                        val n = stream.skip(offset)
                        if (n > 0) offset -= n else if (stream.read() < 0) return byteArrayOf() else offset--
                    }
                    val b = ByteArray(r.getInt("count"))
                    val n = stream.read(b)
                    if (n <= 0) byteArrayOf() else b.copyOf(n)
                }
            "write" -> {
                res.openOutputStream(u, "wt")!!.use {
                    val data = r.get("buffer") as ByteArray
                    var offset = 0
                    while (offset < data.size) {
                        val count = minOf(256 * 1024, data.size - offset)
                        it.write(data, offset, count)
                        offset += count
                    }
                }
                null
            }
            "release" -> null
            else -> error("Unsupported file operation")
        }
    }
}
