package app.malakt.mobile

import androidx.compose.ui.test.*
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.ViewModelProvider
import android.graphics.Bitmap
import org.json.JSONObject
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.content.ContentValues
import android.view.View
import android.view.ViewGroup
import android.view.inspector.WindowInspector
import android.webkit.WebView
import java.util.concurrent.atomic.AtomicBoolean
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import kotlinx.coroutines.*

class NativeTest {
    @get:Rule val ui = createAndroidComposeRule<Main>()

    private fun ready() {
        ui.waitForIdle()
        ui.waitUntil(15000) { !ViewModelProvider(ui.activity)[Mobile::class.java].busy }
        ui.waitForIdle()
    }

    private fun capture(index: Int) {
        ready()
        val screenshot=InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        ui.activity.openFileOutput("screen-$index.png",0).use {
            assertTrue(screenshot.compress(Bitmap.CompressFormat.PNG,100,it))
        }
        screenshot.recycle()
    }

    private fun previewIn(view: View): WebView? {
        if (view is WebView) return view
        if (view is ViewGroup) {
            for (index in 0 until view.childCount) previewIn(view.getChildAt(index))?.let { return it }
        }
        return null
    }

    private fun expectPreview(title: String, body: String) {
        val matched=AtomicBoolean(false)
        var started=false
        ui.waitUntil(15000) {
            ui.runOnUiThread {
                val view=WindowInspector.getGlobalWindowViews().firstNotNullOfOrNull(::previewIn)
                if (!started && view!=null && view.progress==100 && view.title==title) {
                    started=true
                    view.setFindListener { _, count, complete ->
                        if (complete) {
                            view.clearMatches()
                            if (count>0) view.postVisualStateCallback(1,object : WebView.VisualStateCallback() {
                                override fun onComplete(requestId: Long) {
                                    view.postOnAnimation { view.postOnAnimation { matched.set(true) } }
                                }
                            })
                        }
                    }
                    view.findAllAsync(body)
                }
            }
            matched.get()
        }
    }

    private fun tap(tag: String) {
        ready()
        ui.onNodeWithTag(tag).performClick()
        ready()
    }

    private fun save(key: String, text: String) {
        ui.onNodeWithTag("input-$key").performTextInput(text)
        ui.onNodeWithText("保存").performClick()
        ready()
        ui.onNodeWithText(text,substring=true).assertExists()
    }

    private fun calendarRoundTrip() {
        val resolver=ui.activity.contentResolver
        val account=java.util.UUID.randomUUID().toString()
        val uri=Calendars.CONTENT_URI.buildUpon()
            .appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER,"true")
            .appendQueryParameter(Calendars.ACCOUNT_NAME,account)
            .appendQueryParameter(Calendars.ACCOUNT_TYPE,CalendarContract.ACCOUNT_TYPE_LOCAL)
            .build()
        val created=resolver.insert(uri,ContentValues().apply {
            put(Calendars.ACCOUNT_NAME,account)
            put(Calendars.ACCOUNT_TYPE,CalendarContract.ACCOUNT_TYPE_LOCAL)
            put(Calendars.OWNER_ACCOUNT,account)
            put(Calendars.NAME,account)
            put(Calendars.CALENDAR_DISPLAY_NAME,account)
            put(Calendars.CALENDAR_COLOR,0xff487ab1.toInt())
            put(Calendars.CALENDAR_ACCESS_LEVEL,Calendars.CAL_ACCESS_OWNER)
            put(Calendars.CALENDAR_TIME_ZONE,java.time.ZoneId.systemDefault().id)
            put(Calendars.VISIBLE,1)
            put(Calendars.SYNC_EVENTS,1)
        })!!
        val calendar=created.lastPathSegment!!
        try {
            val day=java.time.LocalDate.now().plusDays(33).toString()
            val task=JSONObject().put("id","p6u4l1").put("title","吾輩は猫である。").put("due",day).put("description","名前はまだ無い。")
            val event=writeEvent(resolver,calendar,task,null,true)
            assertTrue(events(resolver,calendar,days=30).isEmpty())
            val row=events(resolver,calendar,days=90,alerts=true).single()
            assertEquals(event,row.text("id"))
            assertEquals(day,row.text("due"))
            assertFalse(CalendarChange(row,task,false,false).selectable)
            task.put("due",day+" 13:25")
            val change=CalendarChange(task,row,false,true)
            assertEquals("更新　期限",change.diff)
            assertTrue(runCatching {change.verifyTask(row,task)}.isFailure)
            assertEquals(event,writeEvent(resolver,calendar,task,row,true))
            val updated=events(resolver,calendar,days=365,alerts=true).single()
            assertEquals(day+" 13:25",updated.text("due"))
            assertEquals(3600000L,updated.getLong("duration"))
            val series=resolver.insert(CalendarContract.Events.CONTENT_URI,ContentValues().apply{
                put(CalendarContract.Events.CALENDAR_ID,calendar.toLong())
                put(CalendarContract.Events.TITLE,"vu75bp")
                put(CalendarContract.Events.DTSTART,updated.getLong("start"))
                put(CalendarContract.Events.EVENT_TIMEZONE,java.time.ZoneId.systemDefault().id)
                put(CalendarContract.Events.DURATION,"PT1H")
                put(CalendarContract.Events.RRULE,"FREQ=DAILY;COUNT=2")
            })!!
            assertNotNull(series.lastPathSegment)
            assertEquals(1,events(resolver,calendar).size)
            val occurrences=events(resolver,calendar,recurring=true).filter {it.text("id").startsWith("occurrence.")}
            assertEquals(2,occurrences.size)
            val instance=occurrences.first()
            assertEquals(instance.toString(),events(resolver,calendar,instance.text("id"),recurring=true).single().toString())
            assertTrue(events(resolver,calendar,instance.text("id")).isEmpty())
            assertEquals(1,resolver.query(CalendarContract.Reminders.CONTENT_URI,arrayOf(CalendarContract.Reminders._ID),
                "event_id=?",arrayOf(event),null)!!.use {it.count})
        } finally {
            resolver.delete(uri,"_id=? AND account_name=?",arrayOf(calendar,account))
        }
    }

    private fun privateDraftsAndDownloads() {
        val folder=java.nio.file.Files.createTempDirectory(ui.activity.cacheDir.toPath(),"drafts").toFile()
        try{
            val record=JSONObject().put("kind","chat").put("bot","f56r4g").put("instructions","v8sd53")
            val draft=ResumeDraft(record,mapOf("message" to "p94ds5","token" to "c6t5vg","expanded_read" to "true"))
            ResumeDraft.write(folder,"ub45zr",listOf(draft))
            val saved=ResumeDraft.read(folder,"ub45zr").single()
            assertEquals(mapOf("message" to "p94ds5"),saved.values)
            assertEquals("f56r4g",saved.source.text("bot"))
            assertTrue(ResumeDraft.read(folder,"q59c4a").isEmpty())
            val raw=folder.listFiles()!!.single().readText()
            assertFalse(raw.contains("c6t5vg") || raw.contains("v8sd53") || raw.contains("expanded_read"))
        }finally{folder.deleteRecursively()}
        val site="https://a7k4bv.invalid/"
        assertTrue(sameDownloadOrigin(site,"https://a7k4bv.invalid:443/a"))
        assertFalse(sameDownloadOrigin(site,"https://a7k4bv.invalid:9443/a"))
        assertFalse(sameDownloadOrigin(site,"https://q5m38g.invalid/a"))
    }
    @Test fun editAndRestore() {
        privateDraftsAndDownloads()
        calendarRoundTrip()
        ready()
        ui.onNodeWithText("＋ ワークスペース").performScrollTo().performClick()
        ready()
        save("name","q8ab5n")
        tap("add")
        save("title","吾輩は猫である。")
        ui.runOnIdle {
            val model = ViewModelProvider(ui.activity)[Mobile::class.java]
            val workspace = model.workspace
            model.workspace = "unfiled"
            model.refresh()
            model.workspace = workspace
            model.refresh()
        }
        ready()
        capture(1)
        val app=ui.activity.application
        val storage=app.getSharedPreferences("profiles",0)
        val target=storage.getString("current","data")!!
        val scheduler=app.getSystemService(android.app.job.JobScheduler::class.java)
        val mobile=ViewModelProvider(ui.activity)[Mobile::class.java]
        runBlocking {
            val catalog=mobile.send(native("plugin").put("command","list"))
            val pkg=catalog.rows("packages").first()
            val details=org.json.JSONObject().put("id",pkg.text("id"))
            mobile.send(native("plugin").put("command","enable").put("values",details))
            val task=catalog.rows("task").first{it.text("name")=="吾輩は猫である。"}
            val form=mobile.send(native("edit").put("kind","task").put("id",task.text("id")))
            assertEquals("copy",form.rows("plugins").first().rows("actions").first().text("id"))
            assertTrue(mobile.send(native("console").put("line","tools")).text("output").contains("task-markdown__checklist"))
            mobile.send(native("plugin").put("command","disable").put("values",details))
            val bytes=InstrumentationRegistry.getInstrumentation().context.assets.open("pipe.b64").use{it.readBytes()}
            val temp=java.io.File.createTempFile("v7u9be",".wasm",app.cacheDir)
            temp.writeBytes(android.util.Base64.decode(bytes,android.util.Base64.DEFAULT))
            val list=mobile.send(native("program").put("command","install").put("name","t9df2x").put("path",temp.path))
            temp.delete()
            val pipe=mobile.send(native("console").put("line","tasks | grep 吾輩 | run t9df2x k8q4bw")).text("output")
            assertTrue(pipe.startsWith("k8q4bw") && pipe.contains("吾輩"))
            val hash=list.rows("items").first{it.text("id")=="t9df2x"}.text("hash")
            mobile.send(native("program").put("command","remove").put("name","t9df2x").put("path",hash))
            val testTask=mobile.send(native("console").put("line","add 吾輩"))
            val issueArgs=org.json.JSONObject().put("task_id",testTask.text("created"))
            val issued=mobile.send(native("console").put("line","issue_ticket "+issueArgs))
            val token=org.json.JSONObject(issued.text("output")).getString("ticket")
            val ticketCheck=mobile.send(native("ticket").put("secret",token))
            assertEquals("吾輩",ticketCheck.text("title"))
            val ticketDone=mobile.send(native("ticket").put("secret",token).put("expected",ticketCheck.text("stamp")).put("body","名前はまだ無い。"))
            assertTrue(ticketDone.text("id").isNotEmpty())
            val cmd=mobile.send(native("shell").put("line","printf 'q2sg9v' | tr a-z A-Z"))
            assertEquals("Q2SG9V",cmd.text("output"))
            val stdin=mobile.send(native("shell").put("line","tr a-z A-Z").put("input","x84jmw"))
            assertEquals("X84JMW",stdin.text("output"))
            withContext(Dispatchers.Main){
                storage.edit().putBoolean("background.$target",true).remove("last.$target.tick").apply()
                assertTrue(BackgroundWork.schedule(app))
                assertNotNull(scheduler.getPendingJob(BackgroundWork.id))
                assertTrue(BackgroundWork.perform(app))
                assertTrue(storage.getLong("last.$target.tick",0)>0)
                assertTrue(BackgroundWork.history(app,target).any {it.contains("定時・繰り返し")})
                assertTrue(BackgroundWork.begin(target))
                try {assertFalse(BackgroundWork.perform(app,manual=true))} finally {BackgroundWork.finish(target)}
                val service=android.content.Intent(app,ActiveWork::class.java)
                app.startForegroundService(service)
                withTimeout(10_000){while(!BackgroundWork.active)delay(50)}
                app.startService(service.setAction("stop"))
                withTimeout(10_000){while(BackgroundWork.active)delay(50)}
                storage.edit().putBoolean("background.$target",false).apply()
                assertTrue(BackgroundWork.schedule(app))
                assertNull(scheduler.getPendingJob(BackgroundWork.id))
            }
        }
        ui.runOnIdle {
            storage.edit().putBoolean("resume.$target",true).apply()
            mobile.windows[0]=mobile.windows[0].copy(name="吾輩",back=listOf(Location("more")))
            mobile.query="吾輩"
            mobile.windows[0].terminal.panes[0].input="tasks"
            mobile.selectWindow(0,true)
            assertTrue(mobile.windows[mobile.active].terminal.panes[0].input.isEmpty())
            assertEquals("tasks",mobile.windows[0].terminal.panes[0].input)
            assertFalse(mobile.windows[0].toRecord().toString().contains("\"input\""))
        }
        ready()
        ui.runOnIdle {
            mobile.query="名前"
            mobile.reorderWindow(mobile.active,0)
            val restored=Mobile(app,worker=true)
            restored.restoreWindows()
            assertEquals(2,restored.windows.size)
            assertEquals(0,restored.active)
            assertEquals("名前",restored.query)
            assertEquals("吾輩",restored.windows[1].query)
            assertEquals(listOf(Location("more")),restored.windows[0].back)
            mobile.closeWindow(0)
        }
        ready()
        ui.runOnIdle {
            assertEquals("吾輩",mobile.query)
            mobile.windows[0]=WorkWindow()
            mobile.query=""
            mobile.refresh()
        }
        ready()
        tap("complete")
        ui.activityRule.scenario.recreate()
        ready()
        ui.onNodeWithTag("complete").assertIsOn()
        tap("bots")
        tap("add")
        ui.onNodeWithTag("input-instructions").performTextInput("名前はまだ無い。")
        save("name","h6zm9r")
        capture(2)
        runBlocking {
            val id=mobile.home.rows("bots").first {it.text("name")=="h6zm9r"}.text("id")
            val original=mobile.send(native("edit").put("kind","bot").put("id",id)).getJSONObject("values")
            val next=JSONObject(original.toString()).put("background","image:dusk sparkle:#ffeecc,shape=star,count=18")
            mobile.send(native("save").put("kind","bot").put("id",id).put("original",original).put("values",next))
            val layers=mobile.send(native("conversation").put("bot",id)).getJSONObject("look").rows("layers")
            assertEquals("image",layers.first().text("kind"))
            assertEquals("star",layers.last().text("shape"))
            val acp=InstrumentationRegistry.getInstrumentation().context.assets.open("acp.b64").use{it.readBytes()}
            val wasm=java.io.File.createTempFile("q7rj3v",".wasm",app.cacheDir)
            wasm.writeBytes(android.util.Base64.decode(acp,android.util.Base64.DEFAULT))
            val agent=mobile.send(native("program").put("command","install").put("name","b3qc8w").put("path",wasm.path))
            wasm.delete()
            val digest=agent.rows("items").first{it.text("id")=="b3qc8w"}.text("hash")
            val local=Connection(localAgent+"b3qc8w/"+digest,"default")
            val remote=Connection("wss://rj5h92.example/r6sq5b","default","yx7q6k","/vm4dy8")
            mobile.connections.write("st6kw7",remote)
            assertEquals(remote,mobile.connections.read("st6kw7"))
            mobile.connections.write("st6kw7",local)
            assertEquals(local,mobile.connections.read("st6kw7"))
            mobile.connections.write("st6kw7",null)
            val info=mobile.send(native("acp").put("values",local.json()))
            assertEquals(listOf("xn3v7k"),info.strings("models"))
            val start=mobile.send(native("conversation").put("bot",id))
            val agents=start.rows("fields").first{it.text("id")=="acpAgent"}.rows("choices")
            assertTrue(agents.any { it.text("id")==local.endpoint })
            val question=local.json().put("message","名前はまだ無い。").put("include","true").put("acpAgent",local.endpoint)
            val answer=mobile.send(native("ask").put("original",start).put("values",question))
            assertEquals("吾輩は猫である。",answer.rows("history").last().text("t"))
            assertEquals(local.endpoint,answer.getJSONObject("values").text("acpAgent"))
            assertEquals("コンテキスト 73 / 8192 トークン",answer.text("acpUsage"))
            mobile.send(native("program").put("command","remove").put("name","b3qc8w").put("path",digest))
        }
        ui.onAllNodesWithText("新しい会話").onFirst().performClick()
        ready()
        ui.runOnIdle {
            assertEquals("false",mobile.editorValues["propose"])
            assertEquals("false",mobile.editorValues["tools"])
            assertTrue(mobile.form!!.rows("fields").any { it.text("id")=="propose" && it.text("input")=="toggle" })
        }
        ui.onNodeWithText("送信").assertExists()
        ui.onNodeWithTag("chat-message").assertExists()
        ui.onNodeWithText("今回だけタスクとプラグインの読み取りを許可").assertDoesNotExist()
        ui.onNodeWithTag("chat-history").performClick()
        ui.onNodeWithText("検索").assertExists()
        ui.onNodeWithTag("chat-history").performClick()
        ui.onNodeWithContentDescription("今回の送信設定").performClick()
        ui.onNodeWithText("今回だけタスクとプラグインの読み取りを許可").performScrollTo().assertExists()
        ui.onNodeWithText("完了").performClick()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        tap("sync")
        ui.onNodeWithText("ワークスペースとタスク").performClick()
        ui.onNodeWithText("bot のみ").performClick()
        tap("sync")
        ui.onNodeWithText("bot のみ").assertExists()
        ui.onNodeWithTag("add").assertDoesNotExist()
        capture(3)
        tap("more")
        capture(4)
        tap("settings")
        capture(5)
        val model=ViewModelProvider(ui.activity)[Mobile::class.java]
        val categories=model.form!!.rows("pages")
        assertEquals(11,categories.size)
        assertEquals(34,categories.sumOf {it.rows("sections").size})
        fun openSetting(id:String) {
            ui.onNodeWithTag("settings-list").performScrollToNode(hasTestTag("setting-"+id))
            tap("setting-"+id)
        }
        fun openThemes() {
            openSetting("Appearance")
            openSetting("Theme")
        }
        openSetting("Appearance")
        openSetting("Look")
        capture(8)
        ui.onNodeWithText("フォント").performClick()
        ui.waitUntil(15000) { ui.onAllNodesWithText("あいうえお  AaBb  012345").fetchSemanticsNodes().isNotEmpty() }
        capture(9)
        ui.onNodeWithText("閉じる").performClick()
        ui.onNodeWithText("アクセント").performScrollTo().performClick()
        ui.onNodeWithTag("brightness").performSemanticsAction(SemanticsActions.SetProgress) { it(0.54f) }
        capture(10)
        ui.onNodeWithText("選択").performClick()
        ui.runOnIdle {
            val picked=model.editorValues["Accent"].orEmpty()
            assertTrue(picked.matches(Regex("#[0-9A-F]{6}")))
            val color=android.graphics.Color.parseColor(picked)
            val expected=android.graphics.Color.HSVToColor(floatArrayOf(0f,0f,0.54f))
            assertEquals(android.graphics.Color.red(expected),maxOf(android.graphics.Color.red(color),android.graphics.Color.green(color),android.graphics.Color.blue(color)))
        }
        ui.onNodeWithText("戻る").performClick()
        openSetting("Display")
        ui.onNodeWithTag("numeric-input").performTextReplacement("126")
        ui.runOnIdle {assertEquals("126",model.editorValues["TextZoom"])}
        ui.onNodeWithTag("numeric-input").performTextReplacement("8r7")
        ui.runOnIdle {assertEquals("126",model.editorValues["TextZoom"])}
        ui.onNodeWithText("戻る").performClick()
        ui.onNodeWithText("保存").performClick()
        ready()
        tap("settings")
        ui.runOnIdle {
            assertEquals("126",model.editorValues["TextZoom"])
            assertTrue(model.editorValues["Accent"].orEmpty().matches(Regex("#[0-9a-fA-F]{6}")))
            model.editorValues["TextZoom"]="100"
            model.editorValues["Accent"]=""
        }
        openThemes()
        ui.runOnIdle { model.editorValues["presetName"]="f8x2kw" }
        ui.onNodeWithText("保存").performClick()
        ready()
        tap("settings")
        openThemes()
        ui.onNodeWithText("保存したテーマを管理").performScrollTo().performClick()
        ui.onNodeWithText("削除する").performScrollTo().performClick()
        ui.onNodeWithText("削除を取り消す").performScrollTo().performClick()
        ui.runOnIdle {
            assertFalse(model.editorValues.containsKey("remove.saved-0"))
            model.editorValues["rename.saved-0"]="pv73tq"
        }
        ui.onNodeWithText("保存").performClick()
        ready()
        tap("settings")
        openThemes()
        ui.onNodeWithText("保存したテーマを管理").performScrollTo().performClick()
        ui.onNodeWithText("削除する").performScrollTo().performClick()
        ui.onNodeWithText("保存時に削除　pv73tq").assertExists()
        ui.onNodeWithText("保存").performClick()
        ui.onNodeWithText("削除して保存").performClick()
        ready()
        tap("settings")
        ui.runOnIdle {assertEquals("[]",model.editorValues["savedThemes"])}
        openSetting("Ai")
        openSetting("AiBots")
        ui.onNodeWithText("bot を追加・編集・会話").assertExists()
        ui.onNodeWithText("戻る").performClick()
        ready()
        ui.onNodeWithTag("ai-service-picker").assertExists()
        fun selectService(name:String) {
            ui.onNodeWithTag("ai-service-picker").performScrollTo().performClick()
            ui.onNodeWithTag("choice-query").performTextInput(name)
            ui.onNode(hasAnyAncestor(hasTestTag("choice-list")) and hasText(name)).performClick()
        }
        val services=model.form!!.rows("services")
        val standard=services.first{it.text("id")=="openai"}
        val planRow=services.first{it.text("id")=="chatgpt"}
        ui.runOnIdle {
            val profile="ws7a4k"
            val store=model.connections
            val api=Connection.make(standard).copy(token="z42jq6")
            store.saveChoice(profile,services,null,api)
            val plan=store.choice(profile,services,api,planRow)
            assertTrue(plan.plan && plan.token.isEmpty() && plan.model.isNotEmpty())
            assertTrue(runCatching{store.saveChoice(profile,services,api,plan)}.isFailure)
            assertEquals(api,store.read(profile))
            store.savePlan(profile,JSONObject().put("secret","v5d4mb"))
            store.saveChoice(profile,services,api,plan)
            assertEquals(plan,store.read(profile))
            assertEquals(api,store.choice(profile,services,plan,standard))
            assertEquals("v5d4mb",store.read("plan.$profile")?.token)
            assertEquals("モデルを一覧から選択するか、モデル名を入力してください",runCatching{plan.copy(model="").validate()}.exceptionOrNull()?.message)
            assertTrue(modelGroups(planRow.rows("models"),plan.model.uppercase()).containsKey("おすすめ"))
            listOf(profile,"option.openai.$profile","plan.$profile").forEach{store.write(it,null)}
        }
        ui.onNodeWithText("API キー").assertExists()
        ui.onNodeWithTag("ai-service-picker").performScrollTo().performClick()
        ui.onNodeWithTag("choice-query").performTextInput("ChatGPT")
        ui.onNodeWithText("サブスク").assertExists()
        ui.onNode(hasAnyAncestor(hasTestTag("choice-list")) and hasText("API")).assertExists()
        ui.onNode(hasAnyAncestor(hasTestTag("choice-list")) and hasText(standard.text("name"))).assertExists()
        ui.onNode(hasAnyAncestor(hasTestTag("choice-list")) and hasText(planRow.text("name"))).performClick()
        ui.onNodeWithText("ChatGPT にサインイン").assertExists()
        ui.onNodeWithText("API キー").assertDoesNotExist()
        ui.onNodeWithTag("ai-model-picker").performScrollTo().performClick()
        ui.onNodeWithText("おすすめ").assertExists()
        val second=planRow.rows("models")[1]
        ui.onNodeWithTag("choice-query").performTextInput(second.text("id").uppercase())
        ui.onNodeWithText(second.text("name")).performClick()
        ui.onNodeWithTag("ai-model-picker").assertTextContains(second.text("name"))
        selectService("ACP・端末内")
        ui.onNodeWithText("選択・追加").assertExists()
        ui.onNodeWithText("API キー").assertDoesNotExist()
        selectService("ACP・WebSocket")
        ui.onNodeWithText("サーバーの WSS URL").assertExists()
        selectService(standard.text("name"))
        ui.onNodeWithText("API キー").assertExists()
        ui.onNodeWithText("戻る").performClick()
        ready()
        openSetting("Security")
        openSetting("Lock")
        ui.onNodeWithText("今すぐロック").performScrollTo().assertIsNotEnabled()
        ui.onNodeWithText("保存").performClick()
        ready()
        ui.onNodeWithText("統計").performClick()
        ready()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        ui.onNodeWithText("アーティファクト").performScrollTo().performClick()
        ready()
        ui.onNodeWithText("アーティファクトを追加").performClick()
        ready()
        ui.onNodeWithTag("input-title").performTextInput("名前はまだ無い。")
        ui.onNodeWithTag("input-body").performScrollTo().performTextInput("# 吾輩は猫である。")
        ready()
        ui.activityRule.scenario.recreate()
        ready()
        ui.onNodeWithTag("input-title").assertTextContains("名前はまだ無い。")
        ui.onNodeWithTag("input-body").performScrollTo().assertTextContains("# 吾輩は猫である。")
        ui.onNodeWithText("後で続ける").performClick()
        ready()
        val folder=ui.activity.application.noBackupFilesDir
        val draft=ResumeDraft.read(folder,model.profile).single()
        assertEquals("名前はまだ無い。",draft.values["title"])
        assertEquals("# 吾輩は猫である。",draft.values["body"])
        assertTrue(ResumeDraft.read(folder,"68hr7f").isEmpty())
        ui.onNodeWithText("再開 · ",substring=true).performClick()
        ready()
        ui.onNodeWithTag("input-title").assertTextContains("名前はまだ無い。")
        ui.onNodeWithTag("input-body").performScrollTo().assertTextContains("# 吾輩は猫である。")
        ui.onNodeWithText("保存").performClick()
        ready()
        assertTrue(ResumeDraft.read(folder,model.profile).isEmpty())
        ui.onNodeWithText("名前はまだ無い。").performClick()
        ready()
        capture(6)
        ui.onNodeWithTag("preview").assertIsDisplayed().assertIsEnabled().performClick()
        ready()
        ui.runOnIdle {
            val model = ViewModelProvider(ui.activity)[Mobile::class.java]
            assertTrue(model.preview?.text("html")?.contains("<h1>吾輩は猫である。</h1>")==true)
        }
        ui.onNodeWithText("プレビューを閉じる").assertExists()
        try {
            expectPreview("名前はまだ無い。","吾輩は猫である。")
            val automation=InstrumentationRegistry.getInstrumentation().uiAutomation
            ui.waitUntil(10000) {
                val screen=automation.takeScreenshot()
                val shot=screen.copy(Bitmap.Config.ARGB_8888,false)
                screen.recycle()
                try {
                    fun hasText(top: Int, bottom: Int): Boolean {
                        val colors=HashSet<Int>()
                        for (y in top until bottom step 2) {
                            for (x in shot.width/10 until shot.width*9/10 step 2) colors.add(shot.getPixel(x,y))
                        }
                        return colors.size>8
                    }
                    hasText(shot.height/16,shot.height/6) && hasText(shot.height/5,shot.height*2/3)
                } finally {
                    shot.recycle()
                }
            }
        } finally {
            capture(7)
        }
        ui.onNodeWithText("プレビューを閉じる").performClick()
        ready()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        ui.onNodeWithContentDescription("戻る").performClick()
        ready()
        tap("tasks")
        ui.onNodeWithTag("complete").assertIsOn()
        ui.runOnIdle {
            assertEquals("",model.error)
            model.selectWindow()
        }
        ready()
        ui.runOnIdle {
            assertEquals(2,model.windows.size)
            assertEquals("",model.workspace)
            model.selectWindow(0)
        }
        ready()
        ui.runOnIdle {
            assertTrue(model.workspace.isNotEmpty())
            val config=Connection(model="78m3bwh",token="3k9xb64")
            model.connections.write("f71am6",config)
            assertEquals(config,model.connections.read("f71am6"))
            assertNull(model.connections.read("y7q352"))
            model.connections.write("f71am6",null)
            model.authentication=model.profile to true
            model.verified(true)
            model.background()
        }
        ready()
        ui.onNodeWithTag("unlock").assertExists()
        ui.onNodeWithTag("complete").assertDoesNotExist()
        ui.runOnIdle {
            model.authentication=model.profile to false
            model.verified(true)
        }
        ready()
        ui.onNodeWithTag("complete").assertIsOn()
        ui.onNodeWithContentDescription("プロファイル").performClick()
        ui.onNodeWithText("画面ロックを設定").performClick()
        ready()
        ui.onNodeWithText("今すぐロック").performScrollTo().assertIsNotEnabled()
        ui.onNodeWithText("保存").performClick()
        ready()
        tap("add")
        ui.onNodeWithTag("input-title").performTextInput("名前はまだ無い。")
        ui.runOnIdle {
            model.authentication=model.profile to true
            model.verified(true)
            model.background()
        }
        ready()
        ui.onNodeWithTag("input-title").assertDoesNotExist()
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        ui.runOnIdle {
            model.authentication=model.profile to false
            model.verified(true)
        }
        ready()
        ui.onNodeWithTag("input-title").assertTextContains("名前はまだ無い。")
    }
}
