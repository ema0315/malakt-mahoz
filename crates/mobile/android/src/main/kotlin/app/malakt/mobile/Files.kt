package app.malakt.mobile

import android.content.ActivityNotFoundException
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException

class Files : ContentProvider() {
    companion object {
        private const val PLACE = "app.malakt.mobile.files"

        private fun kind(file: File) = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"

        fun open(context: Context, file: File, choose: Boolean = false) {
            val uri = Uri.Builder().scheme("content").authority(PLACE).appendPath(file.parentFile!!.name).appendPath(file.name).build()
            val show = Intent(Intent.ACTION_VIEW).setDataAndType(uri, kind(file)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            try { context.startActivity(if (choose) Intent.createChooser(show, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) else show) } catch (_: ActivityNotFoundException) { error(tr("このファイルを開けるアプリがありません")) }
        }
    }

    private fun file(uri: Uri): File {
        val root = File(context!!.cacheDir, "open").canonicalFile
        val found = File(root, uri.pathSegments.joinToString("/")).canonicalFile
        if (!found.path.startsWith(root.path + "/") || !found.isFile) throw FileNotFoundException()
        return found
    }

    override fun onCreate() = true
    override fun getType(uri: Uri) = kind(file(uri))
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor = ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY)

    override fun query(uri: Uri, names: Array<String>?, chosen: String?, values: Array<String>?, order: String?): MatrixCursor {
        val shown = file(uri)
        val columns = names ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(columns).apply {
            addRow(columns.map { if (it == OpenableColumns.DISPLAY_NAME) shown.name else if (it == OpenableColumns.SIZE) shown.length() else null })
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun update(uri: Uri, values: ContentValues?, chosen: String?, names: Array<String>?) = 0
    override fun delete(uri: Uri, chosen: String?, names: Array<String>?) = 0
}
