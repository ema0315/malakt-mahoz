import SwiftUI
import MediaPlayer

private struct DigitalClock:View {
    let text:String
    let dots:Bool
    @Environment(\.colorScheme) private var scheme
    var body:some View {
        Canvas { context,size in
            let palette:Color = scheme == .dark ? .white : .black
            let scale = min(size.width/CGFloat(text.count*6),size.height/8)
            let start = (size.width-CGFloat(text.count*6)*scale)/2
            let bitmap:[[Int]] = [[14, 17, 19, 21, 25, 17, 14], [4, 12, 4, 4, 4, 4, 14], [14, 17, 1, 2, 4, 8, 31], [30, 1, 1, 14, 1, 1, 30], [2, 6, 10, 18, 31, 2, 2], [31, 16, 30, 1, 1, 17, 14], [6, 8, 16, 30, 17, 17, 14], [31, 1, 2, 4, 8, 8, 8], [14, 17, 17, 14, 17, 17, 14], [14, 17, 17, 15, 1, 2, 12]]
            let segments = [126,48,109,121,51,91,95,112,127,123]
            let bars:[[CGFloat]] = [[1,0,3,0.7],[4,0.5,0.7,2.8],[4,3.7,0.7,2.8],[1,6.4,3,0.7],[0.3,3.7,0.7,2.8],[0.3,0.5,0.7,2.8],[1,3.2,3,0.7]]
            for (index,c) in text.enumerated() {
                let x=start+CGFloat(index*6)*scale
                func rect(_ col:CGFloat,_ row:CGFloat,_ w:CGFloat,_ h:CGFloat)->CGRect {
                    CGRect(x:x+col*scale,y:(row+0.4)*scale,width:w*scale,height:h*scale)
                }
                if let n=c.wholeNumberValue {
                    if dots {
                        for r in 0..<7 {for j in 0..<5 where bitmap[n][r] & (16 >> j) != 0 {
                            context.fill(Path(ellipseIn:rect(CGFloat(j),CGFloat(r),0.78,0.78)),with:.color(palette))
                        }}
                    } else {
                        for (j,b) in bars.enumerated() where segments[n] & (64 >> j) != 0 {
                            context.fill(Path(roundedRect:rect(b[0],b[1],b[2],b[3]),cornerRadius:scale*0.28),with:.color(palette))
                        }
                    }
                } else {
                    context.fill(Path(ellipseIn:rect(2,5,1,1)),with:.color(palette))
                    if c == ":" {context.fill(Path(ellipseIn:rect(2,2,1,1)),with:.color(palette))}
                }
            }
        }.frame(height:52).accessibilityLabel(text)
    }
}

struct Clocks:View {
    @ObservedObject var m:Mobile
    let focus:Bool
    @State private var editing = false
    @State private var duration = 300
    @Environment(\.accessibilityReduceMotion) var reduced
    private var state:Record { m.clock }
    private var mode:Bool { state.text("mode") != "stopwatch" }
    private var key:String { focus ? "focusFace" : "face" }
    private var face:String { state.text(key) }
    private var time:String { state.text(focus ? "focus":"timer") }
    private var active:Bool { state.flag(focus ? "active":"running") }
    private var run:String { state.text(focus ? "focusRun":"run") }
    private var progress:Double { Double(state.text(focus ? "focusProgress":"progress")) ?? 0 }
    private var color:Color { run == "done" ? .green : .accentColor }
    private var editable:Bool { !focus && !active && mode }

    private func tool(_ symbol:String,_ title:String,_ action:@escaping ()->Void) -> some View {
        Button(action:action) { Image(systemName:symbol).frame(width:38,height:38) }.accessibilityLabel(title).buttonStyle(.plain)
    }
    private var bar:some View {
        HStack(spacing:4) {
            let name = state.rows(key+"s").first(where:{$0.selfID == face})?.text("name") ?? ""
            Label(name,systemImage:focus ? "timer":"alarm").font(.subheadline).lineLimit(1)
            Spacer()
            if !focus {
                tool("hourglass","カウントダウン"){m.tick("countdown")}.background(mode ? Color.secondary.opacity(0.18):.clear,in:Circle())
                tool("timer","ストップウォッチ"){m.tick("stopwatch")}.background(!mode ? Color.secondary.opacity(0.18):.clear,in:Circle())
            }
            Menu {
                ForEach(state.rows(key+"s"),id:\.selfID) { item in
                    Button {m.tick(key,task:item.selfID)} label:{
                        if face==item.selfID { Label(item.text("name"),systemImage:"checkmark") } else { Text(item.text("name")) }
                    }
                }
            } label:{ Image(systemName:"paintpalette").frame(width:38,height:38) }.accessibilityLabel("表示テーマ")
            if focus { tool("gearshape","作業と休憩の設定"){m.edit("focus")} }
        }.padding(.horizontal,10).padding(.vertical,4).floatingGlass()
    }
    @ViewBuilder private var digits:some View {
        if face=="dots" || face=="segments" {DigitalClock(text:time,dots:face=="dots")}
        else if face=="kanji" {
            HStack(alignment:.top) {
                ForEach(state.strings(focus ? "focusKanji":"kanji").reversed(),id:\.self){unit in
                    Text(unit.map(String.init).joined(separator:"\n")).font(.title2)
                }
            }
        } else if face=="flip" {
            HStack(spacing:3) {
                ForEach(Array(time.enumerated()),id:\.offset) { _,c in
                    Text(String(c)).font(.system(size:32,weight:.medium,design:.monospaced))
                        .padding(.vertical,5).padding(.horizontal,3).background(c.isNumber ? Color.secondary.opacity(0.2):.clear,in:RoundedRectangle(cornerRadius:5))
                }
            }
        } else {
            Text(time).font(.system(size:face=="minimal" ? 54 : 42,weight:face=="minimal" ? .light:.regular,design:.monospaced)).lineLimit(1).minimumScaleFactor(0.5)
        }
    }
    private var dial:some View {
        let analog=face=="analog" || face=="roman"
        let seconds=Double(state.text(focus ? "focusSeconds":"seconds")) ?? 0
        return ZStack {
            if face=="ring" || face=="jacket" || analog || face=="tomato" {
                Circle().stroke(Color.secondary.opacity(0.11),lineWidth:8)
                Circle().trim(from:0,to:progress).stroke(face=="tomato" ? .red:color,style:StrokeStyle(lineWidth:8,lineCap:.round))
                    .rotationEffect(.degrees(-90)).animation(reduced ? nil : .linear(duration:0.2),value:progress)
            }
            if face=="jacket" {
                ForEach(1...9,id:\.self) { i in Circle().inset(by:CGFloat(i*9)).stroke(color.opacity(0.12),lineWidth:2) }
            }
            if analog {
                let roman=["XII","I","II","III","IV","V","VI","VII","VIII","IX","X","XI"]
                ForEach(0..<12,id:\.self) { n in
                    let a=Double(n)*Double.pi/6
                    Text(face=="roman" ? roman[n] : String(n==0 ? 12:n)).font(.caption2)
                        .offset(x:99*sin(a),y:-99*cos(a))
                }
                Capsule().fill(color).frame(width:3,height:82).offset(y:-41).rotationEffect(.degrees(seconds*6))
                Capsule().fill(Color.secondary).frame(width:4,height:55).offset(y:-27.5).rotationEffect(.degrees(seconds/10))
            }
            VStack(spacing:8) {
                if face=="hourglass" || face=="tomato" {
                    if face=="tomato" {Text("🍅").font(.largeTitle)} else { Image(systemName:"hourglass").font(.largeTitle).foregroundStyle(color) }
                }
                Text(state.text(focus ? "phase":"status")).font(.subheadline).foregroundStyle(.secondary)
                digits.opacity(run=="paused" ? 0.6:1)
                if focus {
                    HStack(spacing:5) {
                        ForEach(0..<min(20,Int(state.text("rounds")) ?? 4),id:\.self) { n in
                            Circle().fill(n < (Int(state.text("done")) ?? 0) ? color:.clear).overlay(Circle().stroke(.secondary.opacity(0.4))).frame(width:7,height:7)
                        }
                    }
                }
            }.frame(width:analog ? 164:210).padding(.vertical,4).background(analog ? Color(uiColor:.systemBackground).opacity(0.88):.clear,in:RoundedRectangle(cornerRadius:16))
        }.frame(width:230,height:230).contentShape(Rectangle())
        .onTapGesture {if editable {duration=Int(state.text("length")) ?? 300;editing=true}}
        .accessibilityLabel(time)
    }
    private func number(_ title:String,_ factor:Int,_ max:Int)->some View {
        Picker(title,selection:Binding(get:{duration/factor % (max+1)},set:{duration+=($0-duration/factor % (max+1))*factor})) {
            ForEach(0...max,id:\.self){Text("\($0)"+title).tag($0)}
        }.pickerStyle(.wheel)
    }
    private var controls:some View {
        HStack(spacing:18) {
            tool(focus ? "stop":"arrow.counterclockwise",focus ? "終了":"リセット") {m.tick(focus ? "stop":"reset")}
                .disabled(run=="ready")
            tool(active ? "pause.fill":"play",active ? "一時停止":"開始") {
                m.tick(focus ? (active ? "pause":"work") : (active ? "hold":"start"))
            }.font(.title2).floatingGlass(radius:20,interactive:true)
            if focus { tool("forward.end","スキップ"){m.tick("skip")} }
            else if mode { tool("plus","1 分追加"){m.tick("add")} }
            else { Color.clear.frame(width:38,height:38) }
        }
    }
    var body:some View {
        VStack(spacing:18) {
            bar
            dial.padding(.vertical,22)
            if focus {
                Picker("作業",selection:Binding(get:{state.text("task")},set:{m.tick("select",task:$0)})) {
                    Text("タスクなし").tag("")
                    ForEach(m.home.rows("tasks"),id:\.selfID){Text($0.text("title")).tag($0.selfID)}
                }.labelsHidden()
            } else {
                HStack(spacing:4) {
                    ForEach([1,3,5,10,30],id:\.self) { minutes in
                        let chosen=run=="ready" && state.text("length")==String(minutes*60)
                        Button("\(minutes) 分"){m.tick("length",length:minutes*60)}
                            .font(.subheadline).padding(.horizontal,7).padding(.vertical,6)
                            .background(chosen ? color:.clear,in:RoundedRectangle(cornerRadius:7))
                            .foregroundStyle(chosen ? Color.white:Color.primary)
                            .overlay(RoundedRectangle(cornerRadius:7).stroke(Color.secondary.opacity(0.26)))
                    }
                }.opacity(editable ? 1:0).disabled(!editable)
            }
            controls
            if focus {
                HStack {
                    tool("backward.end","前の曲"){MPMusicPlayerController.systemMusicPlayer.skipToPreviousItem()}
                    tool("music.note","再生・一時停止"){
                        let player=MPMusicPlayerController.systemMusicPlayer
                        if player.playbackState == .playing {player.pause()} else {player.play()}
                    }
                    tool("forward.end","次の曲"){MPMusicPlayerController.systemMusicPlayer.skipToNextItem()}
                }.font(.caption)
            }
        }.buttonStyle(.plain).frame(maxWidth:.infinity).padding(.vertical,12)
        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
        .sheet(isPresented:$editing) {
            VStack {
                Text("時間を変える").font(.headline)
                HStack { number("時間",3600,99);number("分",60,59);number("秒",1,59) }
                Button("時間を設定"){m.tick("length",length:duration);editing=false}.buttonStyle(.borderedProminent).disabled(duration==0)
            }.presentationDetents([.medium])
        }
    }
}
