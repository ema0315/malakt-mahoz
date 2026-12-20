package app.malakt.mobile

import android.util.AtomicFile
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

class ResumeDraft(val source:JSONObject,val values:Map<String,String>) {
    val label=listOfNotNull(source.text("title"),listOf(values["title"],values["name"]).firstOrNull { !it.isNullOrBlank() }).joinToString(" · ")

    companion object {
        private fun location(folder:File,profile:String)=AtomicFile(File(folder,"drafts-$profile.json"))

        fun read(folder:File,profile:String):List<ResumeDraft> {
            val file=location(folder,profile)
            if(!file.baseFile.exists() && !File(file.baseFile.path+".bak").exists()) return emptyList()
            val entries=JSONArray(file.readFully().toString(Charsets.UTF_8))
            return List(entries.length()) { i ->
                val entry=entries.getJSONObject(i)
                val values=entry.getJSONObject("values")
                val source=entry.getJSONObject("source")
                require(source.text("kind")!="chat" && source.optJSONObject("values")!=null)
                ResumeDraft(source,values.keys().asSequence().associateWith { values.getString(it) })
            }
        }

        fun write(folder:File,profile:String,entries:List<ResumeDraft>) {
            val data=JSONArray()
            entries.forEach { data.put(JSONObject().put("source",it.source).put("values",JSONObject(it.values))) }
            val file=location(folder,profile)
            val output=file.startWrite()
            try {
                output.write(data.toString().toByteArray())
                file.finishWrite(output)
            } catch(e:Exception) {
                file.failWrite(output)
                throw e
            }
        }
    }
}
