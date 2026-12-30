package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp

val Mobile.tutorial get() = base.obj("tutorial")

fun Mobile.startTutorial() {
    tutorialOffered = false
    tutorialAim = true
    act("tutorial", "step" to "start")
    window.menu = false
    window.go(Place("list", "all"))
}

fun Mobile.closeTutorial() {
    tutorialOffered = false
    tutorialAim = false
    act("tutorial", "step" to "close")
}

fun Mobile.tutorialSent() {
    if (tutorial.text("bot").isNotEmpty()) act("tutorial", "step" to "sent")
}

@Composable
fun TutorialCard(m: Mobile, modifier: Modifier = Modifier) {
    val typing = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    if (!m.tutorialOffered || !m.tutorial.optBoolean("offered") || m.mirrored || typing) return
    val shape = RoundedCornerShape(Round.lg)
    Box(
        modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
            .padding(start = s(5), end = s(5), bottom = 84.dp),
    ) {
        Column(
            Modifier.rise(Rise.High, Round.lg).clip(shape).background(C.popover).edge(1.dp, C.border, shape).padding(s(3.5f)).testTag("tutorial-card"),
            Arrangement.spacedBy(s(3)),
        ) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2.5f)), Alignment.CenterVertically) {
                AppFace(Look.mark.text("appIcon"), Look.mark.text("appTint"), u(34))
                Txt(tr("チュートリアル"), Modifier.weight(1f), Size.BASE, bold = true)
                Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "tutorial-card-x") { m.closeTutorial() }
            }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
                Btn(tr("閉じる"), fill = Fill.Ghost, tag = "tutorial-dismiss") { m.closeTutorial() }
                Btn(tr("チュートリアルを始める"), modifier = Modifier.weight(1f), fill = Fill.Primary, tag = "tutorial-start", wraps = true) { m.startTutorial() }
            }
        }
    }
}

@Composable
fun TutorialHint(m: Mobile, tag: String, text: String, guide: String = "") {
    val uri = LocalUriHandler.current
    Row(
        Modifier.clip(RoundedCornerShape(Round.lg)).background(C.primary).padding(start = s(3), end = s(1.5f), top = s(1), bottom = s(1)),
        Arrangement.spacedBy(s(3)), Alignment.CenterVertically,
    ) {
        Txt(text, Modifier.testTag(tag).weight(1f, fill = false), color = C.primaryText, bold = true)
        if (guide.isNotEmpty()) Box(Modifier.press("tutorial-guide", tr("手順"), corner = Round.md) { uri.openUri(guide) }) {
            Txt(tr("手順"), color = C.primaryText, bold = true)
        }
        Box(Modifier.press("tutorial-hint-close", tr("閉じる"), corner = Round.md) { m.closeTutorial() }.padding(s(1.5f))) {
            Icon("x", size = s(4), tint = C.primaryText)
        }
    }
}

@Composable
fun TutorialTalk(m: Mobile, talk: Talk) {
    val step = m.tutorial.text("bot")
    val served = Seat(m, talk).served()
    val answered = talk.history.any { it.text("kind") == "bot" }
    val failing = talk.fault.isNotEmpty() && m.tutorial.optBoolean("on") && (step.isNotEmpty() || !answered)
    val guide = if (failing) m.tutorial.obj("guides").text(served.id) else ""
    if (step.isEmpty() && guide.isEmpty()) return
    Box(Modifier.fillMaxWidth().padding(horizontal = s(3), vertical = s(1))) {
        when {
            guide.isNotEmpty() -> TutorialHint(m, "tutorial-trouble", tr("接続できないときは"), guide)
            step == "choose" && !served.ready -> TutorialHint(m, "tutorial-choose", tr("下の欄からサービスを選ぶ"))
            else -> TutorialHint(m, "tutorial-send", tr("何か送ってみる"))
        }
    }
}
