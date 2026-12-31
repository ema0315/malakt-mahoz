import UIKit
import XCTest

final class FingerTest: XCTestCase {
    override class func setUp() {
        super.setUp()
        let asked = NSSelectorFromString("_supportsAnimationsIdleNotifications")
        guard let process = NSClassFromString("XCUIApplicationProcess"), let method = class_getInstanceMethod(process, asked) else {
            print("FINGER animations are waited for by XCTest")
            return
        }
        typealias Asked = @convention(c) (AnyObject, Selector) -> Bool
        let original = unsafeBitCast(method_getImplementation(method), to: Asked.self)
        let answer: @convention(block) (NSObject) -> Bool = { other in
            if other.responds(to: NSSelectorFromString("bundleID")), other.value(forKey: "bundleID") as? String == "app.malakt.mobile" { return false }
            return original(other, asked)
        }
        method_setImplementation(method, imp_implementationWithBlock(answer))
        print("FINGER animations of the app are not waited for by XCTest")
    }

    @MainActor private var app: XCUIApplication { XCUIApplication(bundleIdentifier: "app.malakt.mobile") }

    @MainActor private func thing(_ tag: String) -> XCUIElement { app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@", tag)).firstMatch }

    @MainActor private var tasks: XCUIElementQuery { app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'task:'")) }

    @MainActor private func pressable(_ found: XCUIElement) -> Bool {
        guard found.exists else { return false }
        let at = found.frame
        return at.midX.isFinite && at.midY.isFinite && app.frame.intersects(at) && found.isHittable
    }

    @MainActor private func stop(_ name: String) -> XCUIElement {
        let system = app.tabBars.firstMatch.buttons[name]
        if system.exists && pressable(system) { return system }
        return drawn(name).allElementsBoundByIndex.first { pressable($0) } ?? system
    }

    @MainActor private func drawn(_ name: String) -> XCUIElementQuery {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'dock:' AND label == %@", name))
    }

    @MainActor private func dockOverKeyboard() -> Bool {
        let stops = [app.tabBars.firstMatch.buttons["タスク"]] + drawn("タスク").allElementsBoundByIndex
        return stops.contains { $0.exists && $0.frame.minY < keyboard.frame.minY && pressable($0) }
    }

    @MainActor private var dock: XCUIElement { stop("タスク") }

    @MainActor private var keyboard: XCUIElement { app.keyboards.firstMatch }

    @MainActor private func say(_ text: String) { print(String(format: "FINGER %.2f %@", ProcessInfo.processInfo.systemUptime, text)) }

    @MainActor private static var flaws = 0

    @MainActor private func picture(_ label: String) {
        Self.flaws += 1
        let spots = ["header", "filter:status", "list-search", "quick-add"].map { tag in "\(tag) \(thing(tag).exists ? "\(thing(tag).frame)" : "none")" }
        say("layout of \(label): keyboard \(keyboard.exists), \(spots.joined(separator: ", "))")
        guard let folder = ProcessInfo.processInfo.environment["MALAKT_SHOTS"] else { return }
        let file = URL(fileURLWithPath: folder).appendingPathComponent("flaw-\(ProcessInfo.processInfo.processIdentifier)-\(Self.flaws).png")
        say("picture \(file.lastPathComponent) of \(label)")
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: file)
    }

    @MainActor @discardableResult
    private func wait(_ label: String, _ seconds: TimeInterval = 12, _ passed: () -> Bool) -> Bool {
        let end = Date(timeIntervalSinceNow: seconds)
        repeat {
            if passed() {
                say("ok \(label)")
                return true
            }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        } while Date() < end
        picture(label)
        for line in app.debugDescription.split(separator: "\n").prefix(140) { say("tree \(line)") }
        XCTFail(label)
        return false
    }

    @MainActor private func touch(_ tag: String) {
        if (tag == "設定" || tag == "通知") && !thing(tag).exists { touch("app-menu") }
        if ["pane:", "pane-", "terminal-menu"].contains(where: { tag.hasPrefix($0) }) && tag != "pane-list" && !thing(tag).exists && thing("pane-list").exists { touch("pane-list") }
        let found = thing(tag)
        settled("see \(tag)", found)
        if found.exists { found.tap() }
    }

    @MainActor private func settled(_ label: String, _ found: XCUIElement) {
        var last = CGRect.null
        var shown: Date?
        wait(label) {
            guard found.exists, found.frame.midX.isFinite, pressable(found) else {
                shown = nil
                return false
            }
            let now = found.frame
            let since = shown ?? Date()
            defer {
                last = now
                shown = since
            }
            return now == last || Date().timeIntervalSince(since) > 1
        }
    }

    @MainActor private func pressAt(_ tag: String) {
        let found = thing(tag)
        var last = CGRect.null
        wait("\(tag) on the screen") {
            guard found.exists else { return false }
            let now = found.frame
            defer { last = now }
            return now == last && app.frame.contains(now)
        }
        if found.exists { found.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }
    }

    @MainActor private static var met = false

    @MainActor private func meet() -> Bool {
        Self.met = true
        let promo = thing("ai-promo-never")
        let end = Date(timeIntervalSinceNow: 40)
        while !promo.exists, !thing("first-look-done").exists {
            if Date() > end { return false }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        if promo.exists {
            touch("ai-promo-never")
            wait("closed promo") { !thing("ai-promo-cancel").exists }
        }
        return thing("first-look-done").waitForExistence(timeout: 10)
    }

    @MainActor private func start() {
        touch("first-look-done")
        wait("closed first look") { !thing("first-look-done").exists }
        if thing("tutorial-dismiss").waitForExistence(timeout: 5) {
            touch("tutorial-dismiss")
            wait("closed the offer of the tutorial") { !thing("tutorial-dismiss").exists }
        }
    }

    @MainActor private func launch() {
        app.launch()
        guard !Self.met, meet() else { return }
        start()
    }

    @MainActor private func choose(_ name: String) {
        let next = stop(name)
        settled("see the stop \(name)", next)
        if next.exists { next.tap() }
    }

    @MainActor private func drag(_ from: CGVector, _ to: CGVector, _ speed: XCUIGestureVelocity = .default) {
        let start = app.coordinate(withNormalizedOffset: from)
        start.press(forDuration: 0.02, thenDragTo: app.coordinate(withNormalizedOffset: to), withVelocity: speed, thenHoldForDuration: 0)
    }

    @MainActor private func up() { drag(CGVector(dx: 0.5, dy: 0.7), CGVector(dx: 0.5, dy: 0.25)) }

    @MainActor private func down() { drag(CGVector(dx: 0.5, dy: 0.3), CGVector(dx: 0.5, dy: 0.75)) }

    @MainActor private func upTheList() { drag(CGVector(dx: 0.5, dy: 0.65), CGVector(dx: 0.5, dy: 0.2)) }

    @MainActor private func top() {
        for _ in 0..<16 {
            let row = tasks.firstMatch
            let was = row.exists ? "\(row.label) \(row.frame.minY)" : ""
            down()
            if row.exists && "\(row.label) \(row.frame.minY)" == was { return }
        }
    }

    @MainActor private func slidIn(_ thing: XCUIElement) -> Bool { thing.exists && thing.frame.width > 0 && thing.frame.maxX <= app.frame.maxX }

    @MainActor private func fromTheEdge() { drag(CGVector(dx: 0.004, dy: 0.5), CGVector(dx: 0.8, dy: 0.5)) }

    @MainActor private func pullRight(at height: CGFloat = 0.5) { drag(CGVector(dx: 0.3, dy: height), CGVector(dx: 0.9, dy: height + 0.02)) }

    @MainActor private func pullLeft() { drag(CGVector(dx: 0.7, dy: 0.5), CGVector(dx: 0.1, dy: 0.52)) }

    @MainActor private func write(_ tag: String, _ text: String) {
        touch(tag)
        wait("keyboard for \(tag)") { keyboard.exists }
        thing(tag).typeText(text)
    }

    @MainActor private func erase(_ tag: String) {
        let left = (thing(tag).value as? String)?.count ?? 0
        guard left > 0 else { return }
        thing(tag).coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.8)).tap()
        wait("keyboard to erase \(tag)") { keyboard.exists }
        thing(tag).typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: left))
    }

    @MainActor private func reach() -> String {
        let close = thing("dialog-close")
        let page = thing("page-nav:Ai")
        let theme = thing("setting:Themes")
        return "close \(close.exists && pressable(close)), page \(page.exists && pressable(page)), themes at \(theme.exists ? theme.frame.minY : -1)"
    }

    @MainActor private func lastWords() -> CGFloat {
        let said = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'said-'"))
        return said.allElementsBoundByIndex.map { $0.frame.maxY }.max() ?? 0
    }

    @MainActor private func aboveKeyboard(_ tag: String) {
        if !wait("\(tag) above the keyboard", 12, { keyboard.exists && thing(tag).frame.maxY <= keyboard.frame.minY + 1 }) {
            thing(tag).tap()
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 2))
            say("second press of \(tag): keyboard \(keyboard.exists), focus \(thing(tag).value(forKey: "hasKeyboardFocus") ?? "none")")
            if !keyboard.exists, thing("model").exists {
                let before = app.buttons.count
                thing("model").tap()
                RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
                say("press beside \(tag): buttons \(before) then \(app.buttons.count)")
            }
        }
        wait("no dock over the keyboard") { !dockOverKeyboard() }
    }

    @MainActor
    func testFirstLookRollsToTheLastThemeAboveTheStart() {
        continueAfterFailure = true
        app.launch()
        guard wait("first look of a new app", 1, { meet() }) else { return }
        let done = thing("first-look-done")
        let last = thing("theme:editor-light")
        wait("themes") { thing("theme:standard").exists && pressable(done) }
        let stood = done.frame
        let first = thing("theme:standard").frame
        let beside = thing("theme:sky").frame
        XCTAssertEqual(beside.minY, first.minY, accuracy: 1, "themes are not side by side")
        XCTAssertEqual(beside.width, first.width, accuracy: 1, "themes differ in width")
        XCTAssertGreaterThan(beside.minX, first.maxX - 1, "themes overlap")
        XCTAssertFalse(last.exists && last.frame.maxY <= stood.minY, "nothing to roll in the first look")
        for _ in 0..<6 where !(last.exists && last.frame.maxY <= stood.minY) {
            let from = done.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -60))
            from.press(forDuration: 0.02, thenDragTo: from.withOffset(CGVector(dx: 0, dy: -200)), withVelocity: .default, thenHoldForDuration: 0)
            XCTAssert(pressable(done), "start out of reach while the themes roll")
        }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        wait("last theme above the start") { last.exists && pressable(last) && last.frame.maxY <= stood.minY }
        XCTAssertEqual(done.frame.minY, stood.minY, accuracy: 1, "start moved with the themes")
        start()
    }

    @MainActor private func ready() -> Bool {
        continueAfterFailure = true
        launch()
        return wait("dock", 40) { dock.exists && pressable(dock) }
    }

    @MainActor private func add(_ name: String) {
        let add = thing("fab").frame
        XCTAssert(add.width > 0 && add.width < 80 && add.height < 80, "shadow read as a part of the button \(add)")
        touch("fab")
        write("title-input", name)
        aboveKeyboard("title-input")
        pressAt("detail-close")
        wait("closed task") { !thing("title-input").exists && pressable(dock) }
    }

    @MainActor private func openList() {
        choose("その他")
        touch("すべてのタスク")
        wait("list") { thing("list-search").exists }
    }

    @MainActor
    func testScreensFollowTheFingerInATask() {
        guard ready() else { return }
        add("吾輩は猫である。")
        openList()
        wait("tasks of the list") { tasks.firstMatch.exists }
        let row = tasks.firstMatch
        wait("first row") { row.exists && pressable(row) }
        let name = app.staticTexts["吾輩は猫である。"].firstMatch
        wait("name of the task kept by the close") { name.exists && pressable(name) }
        (name.exists ? name : row).tap()
        let close = thing("detail-close")
        wait("task") { slidIn(close) }
        say("close button of the task hittable \(close.exists && pressable(close))")
        if close.exists { close.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }
        wait("task closed by the button") { !close.exists && row.exists && pressable(row) }
        (name.exists ? name : row).tap()
        wait("task again") { slidIn(close) }
        up()
        up()
        down()
        fromTheEdge()
        wait("task closed from the edge") { !thing("detail-close").exists }
    }

    @MainActor private func lastRowAboveTheDock() -> Bool {
        let last = thing("quick-submit")
        return last.exists && pressable(last) && last.frame.maxY <= dock.frame.minY
    }

    @MainActor
    func testScreensFollowTheFingerInTheList() {
        guard ready() else { return }
        add("名前はまだ無い。")
        openList()
        wait("tasks of the list") { tasks.firstMatch.exists }
        let line = thing("quick-add")
        for _ in 0..<12 where !line.exists { upTheList() }
        for _ in 0..<4 where line.exists && line.frame.maxY > dock.frame.minY - 8 { drag(CGVector(dx: 0.5, dy: 0.6), CGVector(dx: 0.5, dy: 0.45), .slow) }
        wait("quick-add above the dock") { line.exists && line.frame.maxY <= dock.frame.minY }
        touch("quick-add")
        aboveKeyboard("quick-add")
        for word in ["q7xk2mvp", "m5zx82", "k92cvb", "r7a5s4", "p4yn8c", "v5ft4z", "h74ma9", "d5jg7r", "w8dk3r", "x8c2nq", "t4hb9x", "c7ge82"] {
            thing("quick-add").typeText(word + "\n")
            wait("added \(word)") { app.staticTexts[word].exists || app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", word)).firstMatch.exists }
        }
        aboveKeyboard("quick-add")
        down()
        wait("keyboard put away by the scroll") { !keyboard.exists }
        upTheList()
        upTheList()
        touch("quick-add")
        aboveKeyboard("quick-add")
        down()
        wait("keyboard put away by the scroll again") { !keyboard.exists }
        top()

        let row = tasks.firstMatch
        wait("first row") { row.exists && pressable(row) }
        let before = row.frame.minY
        drag(CGVector(dx: 0.5, dy: 0.6), CGVector(dx: 0.5, dy: 0.4), .slow)
        wait("list follows the finger") { !row.exists || row.frame.minY < before - 60 }
        upTheList()
        upTheList()
        upTheList()
        for _ in 0..<12 where !lastRowAboveTheDock() { upTheList() }
        wait("last row above the dock") { lastRowAboveTheDock() }
        top()
        wait("list back at the top") { row.exists && abs(row.frame.minY - before) < 2 }
    }

    @MainActor
    func testTheInputOfTheTutorialUnderALongListIsUsedByTheFinger() {
        guard ready() else { return }
        openList()
        let line = thing("quick-add")
        for _ in 0..<12 where !line.exists || line.frame.maxY > dock.frame.minY - 8 { upTheList() }
        wait("line of the list") { line.exists }
        touch("quick-add")
        aboveKeyboard("quick-add")
        for word in ["n4vd8q", "b7xk2m", "c9tz5w", "f3hj6r", "g8mp4s", "j2wd7n", "k5rc9v", "l6ys3b", "p8qf2x", "r4nh7t", "s9kb5d", "t3vm8g", "w7cz4j", "x2gp6h"] {
            thing("quick-add").typeText(word + "\n")
            wait("added \(word)") { app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", word)).firstMatch.exists }
        }
        down()
        wait("keyboard put away by the scroll") { !keyboard.exists }
        top()
        choose("その他")
        let tutorial = thing("チュートリアル")
        for _ in 0..<4 where !(tutorial.exists && tutorial.frame.maxY <= dock.frame.minY) { upTheList() }
        pressAt("チュートリアル")
        let close = thing("tutorial-hint-close")
        wait("input of the tutorial above the dock") { close.exists && pressable(close) && line.exists && line.frame.maxY <= dock.frame.minY }
        touch("quick-add")
        aboveKeyboard("quick-add")
        thing("quick-add").typeText("z5mn9k\n")
        wait("added by the line of the tutorial") { app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", "z5mn9k")).firstMatch.exists }
        down()
        wait("keyboard put away after the tutorial") { !keyboard.exists }
        if close.exists && pressable(close) { close.tap() }
    }

    @MainActor
    func testScreensFollowTheFingerInTheMenu() {
        guard ready() else { return }
        openList()
        let aboveRows: CGFloat = 0.15
        drag(CGVector(dx: 0.3, dy: aboveRows), CGVector(dx: 0.38, dy: aboveRows), .slow)
        wait("list back after a short pull") { thing("list-search").exists && pressable(thing("list-search")) }
        pullRight(at: aboveRows)
        wait("page before the list") { !thing("list-search").exists }
        pullLeft()
        wait("list again") { thing("list-search").exists && pressable(thing("list-search")) }
        fromTheEdge()
        wait("page before the list from the edge") { !thing("list-search").exists }
        fromTheEdge()
        wait("menu from the edge") { thing("ホーム").exists && pressable(thing("ホーム")) }
        pullLeft()
        wait("menu pulled back") { !thing("window-new").exists }
        pullRight()
        wait("menu from the middle") { thing("window:0").exists && pressable(thing("window:0")) }
        up()
        down()
        touch("window-new")
        touch("menu:ホーム")
        wait("second window") { thing("tab:1").exists }
        touch("メニュー")
        touch("window:0")
        wait("menu closed by the choice") { !thing("window-new").exists }
        touch("メニュー")
        touch("window-close:1")
        wait("one window") { !thing("tab:1").exists }
        touch("ホーム")
    }

    @MainActor
    func testScreensFollowTheFingerInAChat() {
        guard ready() else { return }
        choose("bot")
        wait("bot") { thing("message").exists }
        write("message", "名前はまだ無い。")
        aboveKeyboard("message")
        down()
        wait("keyboard put away by the chat") { !keyboard.exists }
        wait("dock after the keyboard") { dock.exists && pressable(dock) }
        touch("message")
        aboveKeyboard("message")
        thing("message").typeText("吾輩は猫である。")
        wait("words after the second press") { (thing("message").value as? String)?.contains("吾輩は猫である。") == true }
        down()
        wait("keyboard put away again") { !keyboard.exists && pressable(dock) }

        let folds: [@MainActor () -> Void] = [{ self.pullLeft() }, { self.thing("会話の一覧").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() }, { self.thing("chats-shade").coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap() }]
        for fold in folds {
            touch("会話の一覧")
            wait("list of chats") { thing("chats-shade").exists }
            fold()
            wait("list of chats folded") { !thing("chats-shade").exists && thing("message").exists }
        }

        stop("bot").press(forDuration: 0.2, thenDragTo: stop("タスク"))
        wait("page of the tasks") { !thing("message").exists }
    }

    @MainActor
    func testScreensFollowTheFingerInTheSettings() {
        guard ready() else { return }
        choose("タスク")
        touch("設定")
        wait("settings") { thing("dialog-title").exists }
        for move in [up, up, down] {
            move()
            let bars = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Vertical scroll bar'")).allElementsBoundByIndex
            say("settings \(thing("dialog-title").exists ? "open" : "closed"), bars \(bars.map { "\($0.value ?? "")" }), \(reach())")
            if thing("setting:Themes").exists, thing("setting:Themes").frame.minY > 300 {
                for side in [0.3, 0.9] {
                    drag(CGVector(dx: side, dy: 0.6), CGVector(dx: side, dy: 0.3))
                    say("settings dragged at \(side), \(reach())")
                }
            }
        }
        touch("page-nav:Ai")
        wait("key of the settings") { thing("key").exists }
        if !pressable(thing("key")) { drag(CGVector(dx: 0.6, dy: 0.6), CGVector(dx: 0.6, dy: 0.4)) }
        touch("key")
        wait("keyboard in the settings") { keyboard.exists }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 3))
        aboveKeyboard("key")
        wait("key below the search of the settings") { thing("key").frame.minY >= thing("設定を検索").frame.maxY }
        down()
        wait("keyboard put away by the settings") { !keyboard.exists }
        touch("dialog-close")
        wait("closed settings by the button") { !thing("dialog-title").exists }
        touch("設定")
        wait("settings again") { thing("dialog-title").exists }
        let title = thing("dialog-title").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        title.press(forDuration: 0.02, thenDragTo: title.withOffset(CGVector(dx: 0, dy: 320)), withVelocity: .default, thenHoldForDuration: 0)
        wait("closed settings") { !thing("dialog-title").exists && pressable(dock) }
    }

    @MainActor
    func testTheSearchOfArtifactsStaysAboveTheKeyboard() {
        guard ready() else { return }
        openList()
        touch("メニュー")
        touch("アーティファクト")
        write("artifact-search", "q7xk2mvp")
        aboveKeyboard("artifact-search")
        wait("words in the search") { (thing("artifact-search").value as? String)?.contains("q7xk2mvp") == true }
        touch("dialog-close")
        wait("closed artifacts") { !thing("artifact-search").exists }
        wait("keyboard put away") { !keyboard.exists }
    }

    @MainActor
    func testTheDialogWithWordsStaysUnderTheFinger() {
        guard ready() else { return }
        choose("タスク")
        touch("設定")
        wait("settings") { thing("dialog-title").exists }
        touch("page-nav:Plugins")
        touch("plugin-add")
        touch("menu:URL")
        write("plugin-url", "q7xk2mvp")
        let head = thing("plugin-url").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).withOffset(CGVector(dx: 0, dy: -60))
        head.press(forDuration: 0.02, thenDragTo: head.withOffset(CGVector(dx: 0, dy: 320)), withVelocity: .default, thenHoldForDuration: 0)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        wait("dialog with words stays") { thing("plugin-url").exists && (thing("plugin-url").value as? String)?.contains("q7xk2mvp") == true }
        touch("plugin-url-cancel")
        wait("closed by the button") { !thing("plugin-url").exists }
        touch("dialog-close")
        wait("closed settings") { !thing("dialog-title").exists }
    }

    @MainActor
    func testTheArrangedSettingsOpenAndScrollUnderTheFinger() {
        guard ready() else { return }
        choose("タスク")
        touch("設定")
        wait("settings") { thing("dialog-title").exists }
        touch("page-nav:General")
        rollTo(thing("setting:Cards"), [down, down, down, down, down, down])
        let folded = app.buttons["詳細を畳む"].firstMatch
        rollTo(folded)
        folded.tap()
        let more = thing("more:Display")
        rollTo(more)
        more.tap()
        wait("folded row of the settings") { thing("setting:Density").exists }
        let shown = thing("setting:Density").frame.minY
        up()
        wait("settings rolled after unfolding") { !thing("setting:Density").exists || thing("setting:Density").frame.minY < shown }
        let compact = app.buttons["詰める"].firstMatch
        rollTo(compact)
        compact.tap()
        wait("compact settings") { !thing("more:Display").exists }
        rollTo(thing("note:ChatTime"))
        touch("note:ChatTime")
        wait("note of the time of a message") { app.staticTexts["会話の発言に乗せたとき"].exists }
        touch("dialog-close")
        wait("closed settings") { !thing("dialog-title").exists }
    }

    @MainActor private func rollTo(_ element: XCUIElement, _ moves: [@MainActor () -> Void]? = nil) {
        for move in moves ?? [up, up, up, down, down, down, down, down, down, up, up, up] {
            if element.exists && pressable(element) { return }
            move()
        }
        wait("see after rolling") { element.exists && pressable(element) }
    }

    @MainActor
    func testSkillsRollAndAreCalledByTheFinger() {
        guard ready() else { return }
        choose("bot")
        wait("message of the bot") { thing("message").exists }
        erase("message")
        write("message", "/")
        wait("skills to call") { thing("calls").exists }
        thing("calls").swipeUp()
        let rows = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'call:'"))
        wait("a skill under the finger") { rows.allElementsBoundByIndex.contains { pressable($0) } }
        rows.allElementsBoundByIndex.last { pressable($0) }?.tap()
        wait("called skill in the message") { (thing("message").value as? String)?.hasSuffix(" ") == true }
        thing("message").typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: (thing("message").value as? String)?.count ?? 0))
    }

    @MainActor private var row: [String] {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'dock:bot:'")).allElementsBoundByIndex.map(\.label)
    }

    @MainActor private var order: [String] {
        ["dock:tasks", "dock:bots", "dock:more"].filter { thing($0).exists }.sorted { thing($0).frame.midX < thing($1).frame.midX }
    }

    @MainActor
    func testStopsMoveUnderTheFinger() {
        continueAfterFailure = true
        launch()
        guard wait("dock", 40, { dock.exists && pressable(dock) }) else { return }
        let plus = thing("fab").frame
        stop("bot").press(forDuration: 1.2)
        guard wait("stops to sort", 12, { thing("dock-off:dock:tasks").exists && thing("dock-done").exists }) else { return }
        wait("page behind the sorting") { !thing("message").exists }
        XCTAssertEqual(thing("dock-done").frame.minX, plus.minX, accuracy: 1, "same place for the button")
        XCTAssertEqual(order, ["dock:tasks", "dock:bots", "dock:more"], "order before")

        let from = thing("dock:tasks").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        let far = thing("dock:bots").frame.midX - thing("dock:tasks").frame.midX
        from.press(forDuration: 0.3, thenDragTo: from.withOffset(CGVector(dx: far, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.3)
        wait("moved by the finger") { order == ["dock:bots", "dock:tasks", "dock:more"] }

        for (side, moved) in [(-far, ["dock:tasks", "dock:bots", "dock:more"]), (far, ["dock:bots", "dock:tasks", "dock:more"])] {
            let held = thing("dock:tasks").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            held.press(forDuration: 0.3, thenDragTo: held.withOffset(CGVector(dx: side, dy: -200)), withVelocity: .slow, thenHoldForDuration: 0.3)
            wait("moved by the finger above the dock") { order == moved }
        }

        touch("dock-off:dock:bots")
        touch("confirm")
        wait("taken off") { order == ["dock:tasks", "dock:more"] }
        touch("dock-add")
        touch("menu:bot")
        wait("put back") { order == ["dock:tasks", "dock:bots", "dock:more"] }
        touch("dock-done")
        wait("sorted") { !thing("dock-done").exists && thing("fab").exists }

        let start = stop("bot").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(forDuration: 1.2, thenDragTo: start.withOffset(CGVector(dx: -far, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.3)
        wait("moved by the finger that held it") { order == ["dock:bots", "dock:tasks", "dock:more"] }
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4)).tap()
        wait("sorted by a press beside the dock") { !thing("dock-done").exists }

        app.terminate()
        launch()
        wait("same order after opening again", 40) { dock.exists && stop("bot").frame.midX < dock.frame.midX }
        choose("bot")
        wait("bot from the moved stop") { thing("message").exists }
        stop("bot").press(forDuration: 1.2)
        touch("dock-off:dock:bots")
        touch("confirm")
        touch("dock-add")
        touch("menu:bot")
        touch("dock-done")
        wait("usual order again") { stop("bot").exists && stop("bot").frame.midX > dock.frame.midX }
    }

    @MainActor
    func testTheNextMessageIsTakenByTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_CHAT"] = "1"
        app.launchEnvironment["MALAKT_FINGER_NEXT"] = "とんと見当がつかぬ。"
        app.launch()
        guard wait("long chat", 120, { thing("list-search").exists && pressable(dock) }) else { return }
        choose("bot")
        wait("end of the long chat") { thing("message").exists && !thing("to-bottom").exists }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        let field = thing("message")
        let from = field.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5))
        from.press(forDuration: 0.02, thenDragTo: from.withOffset(CGVector(dx: 180, dy: 0)), withVelocity: .default, thenHoldForDuration: 0)
        wait("next message taken") { (thing("message").value as? String)?.contains("とんと見当がつかぬ。") == true }
        thing("message").coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.8)).tap()
        wait("keyboard for the taken message") { keyboard.exists }
        thing("message").typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 20))
        wait("next message in the row over the keyboard") { thing("next-draft").exists && pressable(thing("next-draft")) }
        touch("next-draft")
        wait("next message taken from the row") { (thing("message").value as? String) == "とんと見当がつかぬ。" }
    }

    @MainActor
    func testTheEndOfALongChatIsReachedByTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_CHAT"] = "1"
        app.launch()
        guard wait("long chat", 120, { thing("list-search").exists && pressable(dock) }) else { return }
        choose("bot")
        wait("end of the long chat") { thing("message").exists && !thing("to-bottom").exists }
        say("last words at \(lastWords()) over \(thing("message").frame.minY)")
        down()
        wait("button away from the end") { thing("to-bottom").exists && pressable(thing("to-bottom")) }
        say("button to the end \(thing("to-bottom").frame)")
        for _ in 0..<6 where thing("to-bottom").exists {
            drag(CGVector(dx: 0.25, dy: 0.6), CGVector(dx: 0.25, dy: 0.2))
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        }
        wait("no button at the end reached by the finger") { !thing("to-bottom").exists }
        touch("message")
        aboveKeyboard("message")
        say("last words with the keyboard at \(lastWords()) over \(thing("message").frame.minY)")
        wait("end of the chat over the keyboard") {
            let last = lastWords()
            return last > 0 && last <= thing("message").frame.minY + 8 && !thing("to-bottom").exists
        }
        down()
        wait("keyboard put away while reading above") { !keyboard.exists && thing("to-bottom").exists }
        touch("message")
        aboveKeyboard("message")
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        XCTAssert(thing("to-bottom").exists, "place kept while the keyboard opens")

        down()
        wait("keyboard put away before the thread") { !keyboard.exists }
        let said = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == 'said-bot'"))
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        var row: XCUIElement?
        wait("an answer to hold") {
            let top = thing("会話の一覧").frame.maxY
            let bottom = thing("message").frame.minY
            let button = thing("to-bottom").frame
            row = said.allElementsBoundByIndex.last { $0.frame.minY >= top && $0.frame.maxY <= bottom && !$0.frame.intersects(button) }
            return row != nil
        }
        say("answer held at \(row?.frame ?? .zero)")
        row?.press(forDuration: 1.2)
        say("menu after holding \(app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'menu:'")).allElementsBoundByIndex.map(\.identifier))")
        touch("menu:スレッド")
        wait("thread") { thing("thread-close").exists && thing("thread-close").frame.minX < 30 }
        pullRight()
        wait("thread closed by the finger") { !thing("thread-close").exists }
    }

    @MainActor
    func testTheTerminalOfAPcFollowsTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_TERMINAL"] = "1"
        app.launch()
        let screen = thing("pc-screen")
        let words = { screen.value as? String ?? "" }
        let sent = { (key: String) in words().replacingOccurrences(of: "\n", with: "").components(separatedBy: "[\(key)]").count - 1 }
        guard wait("terminal of the PC", 120, { screen.exists && words().hasSuffix("$") }) else { return }
        let at = { (x: CGFloat, y: CGFloat) in screen.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y)) }
        at(100, 200).tap()
        guard wait("keyboard of the PC", 12, { keyboard.exists }) else { return }
        app.typeText("q7xk2mvp w3")
        wait("typed words") { words().hasSuffix("$ q7xk2mvp w3") }
        at(55, 14).doubleTap()
        guard wait("word picked by a double tap", 12, { thing("pick:copy").exists }) else { return }
        at(92, 30).press(forDuration: 0.1, thenDragTo: at(180, 30), withVelocity: .slow, thenHoldForDuration: 0.2)
        touch("pick:copy")
        wait("copy closed") { !thing("pick:copy").exists }
        thing("key:paste").tap()
        wait("words copied up to the dragged handle") { words().hasSuffix("w3q7xk2mvp w3") }
        UIPasteboard.general.string = "w8dk3r"
        at(205, 14).tap()
        let paste = app.menuItems.matching(NSPredicate(format: "label IN %@", ["ペースト", "Paste"])).firstMatch
        guard wait("paste by one tap on the cursor", 12, { paste.exists }) else { return }
        paste.tap()
        wait("words of another app pasted without being asked") { words().hasSuffix("w3w8dk3r") }

        thing("key:tab").tap()
        wait("Tab by a tap") { sent("tab") == 1 }
        thing("key:left").press(forDuration: 1.5)
        if !wait("arrow repeated while held", 12, { sent("left") > 3 }) { XCTFail("screen after holding the arrow: \(words())") }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        let held = sent("left")
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        XCTAssertEqual(sent("left"), held, "arrow that stops with the finger")

        app.typeText("\nseq 90\n")
        wait("long answer") { words().contains("\n90\n") }
        let from = at(screen.frame.width / 2, screen.frame.height * 0.2)
        from.press(forDuration: 0.02, thenDragTo: at(screen.frame.width / 2, screen.frame.height * 0.7), withVelocity: .default, thenHoldForDuration: 0)
        wait("past lines under the finger") { !words().contains("\n90\n") }

        let zoom = { Int(screen.label.dropFirst("zoom ".count)) ?? 0 }
        XCTAssertEqual(zoom(), 100)
        screen.pinch(withScale: 2, velocity: 2)
        wait("letters spread by two fingers") { zoom() > 120 }
        let spread = zoom()
        screen.pinch(withScale: 0.4, velocity: -2)
        wait("letters pinched by two fingers") { zoom() < spread }
    }

    @MainActor
    func testTheModelListOfAPcFollowsTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_PICKER"] = "1"
        app.launch()
        guard wait("bot of the PC", 120, { thing("model").exists && thing("model").label.contains("n3v8qd") }) else { return }
        touch("model")
        touch("sheet-models")
        let row = thing("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6")
        guard wait("long model name", 30, { row.exists }) else { return }
        let before = row.frame.minX
        let height = row.frame.midY / app.frame.height
        drag(CGVector(dx: 0.8, dy: height), CGVector(dx: 0.2, dy: height), .slow)
        wait("rest of the long name under the finger") { row.frame.minX < before - 50 }
    }

    @MainActor
    func testTheLastEntryOfTheModelSheetIsReachedByTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_PICKER"] = "recommended"
        app.launch()
        guard wait("bot with a service", 120, { thing("model").exists }) else { return }
        touch("model")
        let rows = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'model:'"))
        guard wait("recommended models", 30, { Set(rows.allElementsBoundByIndex.map(\.identifier)).count > 4 }) else { return }
        up()
        touch("sheet-models")
        wait("other models opened from the last entry") { thing("sheet-back").exists }
    }

    @MainActor
    func testTheUsageOfAPcPutsTheKeyboardAway() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_PICKER"] = "1"
        app.launch()
        guard wait("bot of the PC", 120, { thing("model").exists && thing("model").label.contains("n3v8qd") }) else { return }
        touch("message")
        guard wait("keyboard before the usage", 12, { keyboard.exists }) else { return }
        touch("usage")
        wait("keyboard put away by the usage") { !keyboard.exists }
        touch("usage-close")
        wait("usage closed") { !thing("usage-close").exists }
    }

    @MainActor
    func testTheNoticeIsFlickedAwayByTheFinger() {
        continueAfterFailure = true
        let app = self.app
        app.launchEnvironment["MALAKT_FINGER_NOTICES"] = "1"
        app.launch()
        guard wait("home", 120, { thing("app-menu").exists && pressable(dock) }) else { return }
        touch("通知")
        let rows = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'notice:'"))
        guard wait("two notices", 20, { rows.count == 2 && pressable(rows.firstMatch) }) else { return }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        let row = rows.firstMatch
        let tag = row.identifier
        let beside = row.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.5)).withOffset(CGVector(dx: 8, dy: 0))
        beside.press(forDuration: 0.02, thenDragTo: beside.withOffset(CGVector(dx: -220, dy: 0)), withVelocity: .default, thenHoldForDuration: 0)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        XCTAssert(rows.count == 2, "row kept after a drag beside it")
        let from = row.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.5))
        from.press(forDuration: 0.02, thenDragTo: from.withOffset(CGVector(dx: -40, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.3)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        XCTAssert(rows.count == 2, "row kept after a short drag")
        from.press(forDuration: 0.02, thenDragTo: from.withOffset(CGVector(dx: -220, dy: 0)), withVelocity: .default, thenHoldForDuration: 0)
        wait("notice flicked away") { !thing(tag).exists && rows.count == 1 }
        touch("dialog-close")
        touch("通知")
        wait("notice still away") { rows.count == 1 && !thing(tag).exists }
    }

    @MainActor
    func testTheChoiceFollowsTheFingerOverALongName() {
        continueAfterFailure = true
        launch()
        guard wait("dock", 40, { dock.exists && pressable(dock) }) else { return }
        choose("bot")
        wait("bot") { thing("message").exists }
        let name = "q7xk2mvp9dr4w8nz"
        touch("fab")
        wait("keyboard for the name") { keyboard.exists }
        app.typeText(name + "\n")
        wait("named bot") { !keyboard.exists && pressable(thing("fab")) }
        touch("bot-pill")
        touch("menu:下のタブに表示")
        wait("closed menu") { !thing("menu:下のタブに表示").exists }
        let stops = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'dock:'"))
        let long = stops.matching(NSPredicate(format: "label == %@", name)).firstMatch
        guard wait("long name in the dock", 12, { long.exists && pressable(long) }) else { return }
        let frames = stops.allElementsBoundByIndex.map(\.frame).sorted { $0.minX < $1.minX }
        for (left, right) in zip(frames, frames.dropFirst()) { XCTAssertLessThanOrEqual(left.maxX, right.minX + 1, "stops overlap") }

        let middle = CGVector(dx: 0.5, dy: 0.5)
        let tasks = thing("dock:tasks").coordinate(withNormalizedOffset: middle)
        long.coordinate(withNormalizedOffset: middle).press(forDuration: 0.02, thenDragTo: tasks, withVelocity: .default, thenHoldForDuration: 0)
        wait("tasks by the slide") { thing("dock:tasks").isSelected && !thing("message").exists }
        tasks.press(forDuration: 0.02, thenDragTo: long.coordinate(withNormalizedOffset: middle), withVelocity: .default, thenHoldForDuration: 0)
        wait("bot by the slide") { long.isSelected && thing("message").exists }
        XCTAssertFalse(thing("dock-done").exists, "a slide started the sorting")
    }

    @MainActor
    func testTheRowOfBotsRolls() {
        continueAfterFailure = true
        launch()
        guard wait("dock", 40, { dock.exists && pressable(dock) }) else { return }
        choose("bot")
        wait("bot") { thing("message").exists }
        let names = ["q7xk2m", "w8dk3r", "n4vz7p", "h2yt9c"]
        for name in names {
            touch("fab")
            wait("keyboard for the name") { keyboard.exists }
            app.typeText(name + "\n")
            wait("named bot") { !keyboard.exists && pressable(thing("fab")) }
            touch("bot-pill")
            touch("menu:下のタブに表示")
            wait("closed menu") { !thing("menu:下のタブに表示").exists }
            for button in app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'dock:bot:'")).allElementsBoundByIndex {
                XCTAssert(button.frame.width < 80 && button.frame.height < 80, "shadow read as a part of the stop \(button.frame)")
            }
        }
        let tasks = thing("dock:tasks")
        guard wait("row of the bots", 12, { tasks.exists && row.count == names.count }) else { return }
        let before = row
        for (label, name) in zip(before, names) { XCTAssertTrue(label.contains(name), "order of the bots") }

        let first = thing("dock:bots")
        wait("first stop out of the row") { first.frame.midX < tasks.frame.maxX }
        let from = tasks.coordinate(withNormalizedOffset: CGVector(dx: 1.4, dy: 0.5))
        for _ in 0..<4 where first.frame.minX < tasks.frame.maxX - 1 {
            from.press(forDuration: 0.02, thenDragTo: from.withOffset(CGVector(dx: 110, dy: 0)), withVelocity: .default, thenHoldForDuration: 0)
        }
        wait("first stop back in the row") { first.frame.minX >= tasks.frame.maxX - 1 }
        first.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        wait("bot without a stop") { first.isSelected }

        app.terminate()
        launch()
        wait("same row after opening again", 40) { row == before }
    }

    @MainActor private var noticeOK: XCUIElement {
        let outside = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.buttons["OK"].firstMatch
        return outside.exists ? outside : app.alerts.buttons["OK"].firstMatch
    }

    @MainActor private var noticed: Bool {
        let ok = noticeOK
        return ok.exists && ok.isHittable
    }

    @MainActor private func changesTheHomeScreen(_ name: String, _ press: () -> Void) {
        press()
        guard wait("notice of \(name)", 20, { noticed }) else { return }
        noticeOK.tap()
        wait("app in front after \(name)", 20) { !noticed && app.state == .runningForeground && pressable(thing("color:teal")) }
    }

    @MainActor
    func testTheChosenIconIsWornOnTheHomeScreen() {
        continueAfterFailure = false
        launch()
        wait("dock", 40) { dock.exists && pressable(dock) }
        touch("設定")
        wait("settings") { thing("dialog-title").exists }
        let opener = thing("app-icon")
        say("settings \(reach())")
        for _ in 0..<25 where !(opener.exists && pressable(opener)) { drag(CGVector(dx: 0.6, dy: 0.7), CGVector(dx: 0.6, dy: 0.45), .slow) }
        say("settings \(reach())")
        XCTAssert(thing("dialog-title").exists, "settings stay open while they scroll")
        touch("app-icon")
        let icons = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'app-icon:' AND identifier != 'app-icon:'"))
        wait("icons") { icons.firstMatch.exists && pressable(icons.firstMatch) }

        changesTheHomeScreen("the icon") { icons.firstMatch.tap() }
        changesTheHomeScreen("the color") { touch("color:teal") }
        touch("color:teal")
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 3))
        wait("no notice for the same icon") { !noticed }
        XCUIDevice.shared.press(.home)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 3))
        app.activate()
        wait("app in front again") { app.state == .runningForeground }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 1))
        changesTheHomeScreen("the standard icon") { touch("app-icon:") }
    }
}
