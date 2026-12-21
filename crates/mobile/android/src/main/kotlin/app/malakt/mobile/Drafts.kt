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
                require(source.optJSONObject("values")!=null)
                if(source.text("kind")=="chat") require(source.text("bot").isNotEmpty() && values.keys().asSequence().all {it=="message"})
                ResumeDraft(source,values.keys().asSequence().associateWith { values.getString(it) })
            }
        }

        fun write(folder:File,profile:String,entries:List<ResumeDraft>) {
            val data=JSONArray()
            entries.forEach { draft->
                val chat=draft.source.text("kind")=="chat"
                val meta=if(chat) JSONObject().apply {
                    for(k in listOf("kind","title","id","bot","workspace")) put(k,draft.source.text(k))
                    put("values",JSONObject().put("message",""))
                } else draft.source
                val values=if(chat)mapOf("message" to draft.values["message"].orEmpty())else draft.values.filterKeys {it!="token"}
                data.put(JSONObject().put("source",meta).put("values",JSONObject(values)))
            }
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
