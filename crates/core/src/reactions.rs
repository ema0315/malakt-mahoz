use malakt_words::mark;

pub const GROUPS: &[(&str, &[&str])] = &[
    (
        mark!("よく使う"),
        &["👍", "❤️", "😂", "🎉", "🙏", "👀", "✅", "🔥", "💯", "😊"],
    ),
    (
        mark!("顔"),
        &[
            "😀", "😃", "😄", "😁", "😆", "😅", "🤣", "🙂", "🙃", "😉", "😇", "🥰", "😍", "🤩",
            "😘", "😋", "😛", "😜", "🤪", "😝", "🤗", "🤭", "🤫", "🤔", "🤐", "🤨", "😐", "😑",
            "😶", "😏", "😒", "🙄", "😬", "😌", "😔", "😪", "😴", "😷", "🤒", "🤕", "🤢", "🥵",
            "🥶", "😵", "🤯", "🥳", "😎", "🤓", "🧐", "😕", "😟", "🙁", "😮", "😯", "😲", "😳",
            "🥺", "😢", "😭", "😱", "😖", "😣", "😞", "😓", "😩", "😫", "😤", "😡", "😠", "🤬",
            "😈", "💀", "🤡", "👻", "👽", "🤖", "😺", "😸", "😹", "😻",
        ],
    ),
    (
        mark!("手"),
        &[
            "👎", "👌", "✌️", "🤞", "🤟", "🤘", "🤙", "👈", "👉", "👆", "👇", "☝️", "✋", "🤚",
            "🖐️", "🖖", "👋", "👏", "🙌", "👐", "🤲", "🤝", "✊", "👊", "🤛", "🤜", "💪", "✍️",
            "🙆", "🙇",
        ],
    ),
    (
        mark!("ハート"),
        &[
            "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "❣️", "💕", "💞", "💓", "💗",
            "💖", "💘", "💝",
        ],
    ),
    (
        mark!("記号"),
        &[
            "✔️", "☑️", "❌", "❎", "⭕", "❗", "❓", "‼️", "⁉️", "⚠️", "🚫", "⛔", "💤", "💢",
            "💥", "💦", "💨", "💫", "💬", "💭", "✨", "⭐", "🌟", "⚡", "🆗", "🆕", "🆙", "🔝",
            "🔴", "🟢",
        ],
    ),
    (
        mark!("もの"),
        &[
            "🎊", "🎈", "🎁", "🏆", "🥇", "🎯", "🚀", "💡", "📌", "📎", "📝", "📅", "⏰", "⌛",
            "🔔", "🔑", "🔒", "💰", "📈", "📉", "🛠️", "⚙️", "🧠", "👑", "💎", "📣", "🍀", "🌈",
            "☀️", "🌙",
        ],
    ),
    (
        mark!("食べ物と動物"),
        &[
            "☕", "🍵", "🍺", "🍻", "🍰", "🍣", "🍜", "🍙", "🍎", "🍓", "🐶", "🐱", "🐼", "🐧",
            "🐸", "🐢", "🦄", "🐝", "🌸", "🌻",
        ],
    ),
];

pub const NAMES: &[(&str, &str)] = &[
    ("👍", "いいね グッド 親指 賛成 thumbs up like good yes"),
    ("❤️", "ハート 赤 好き 愛 red heart love like"),
    ("😂", "うれし泣き 笑い 涙 face with tears of joy laugh lol"),
    (
        "🎉",
        "クラッカー お祝い おめでとう パーティー party popper tada celebrate congrats",
    ),
    (
        "🙏",
        "お願い 感謝 ありがとう 合掌 folded hands please thanks pray",
    ),
    ("👀", "目 見る 見ています eyes look watching"),
    ("✅", "チェック 完了 済み OK check mark button done"),
    ("🔥", "炎 火 燃える 熱い fire flame hot lit"),
    ("💯", "100点 満点 百 hundred points perfect 100"),
    (
        "😊",
        "にっこり 笑顔 照れ smiling face with smiling eyes blush happy",
    ),
    ("😀", "にっこり 笑顔 grinning face smile happy"),
    (
        "😃",
        "笑顔 大きな目 grinning face with big eyes smile happy",
    ),
    (
        "😄",
        "笑顔 にこにこ grinning face with smiling eyes smile happy",
    ),
    ("😁", "にやり 歯を見せて笑う beaming face grin"),
    ("😆", "大笑い 目を閉じて笑う grinning squinting face laugh"),
    ("😅", "冷や汗 苦笑い あせ grinning face with sweat"),
    (
        "🤣",
        "爆笑 転げ回って笑う rolling on the floor laughing rofl lol",
    ),
    ("🙂", "微笑み 少し笑う slightly smiling face smile"),
    ("🙃", "逆さま 逆さの顔 upside down face"),
    ("😉", "ウインク winking face wink"),
    ("😇", "天使 にっこり smiling face with halo angel innocent"),
    ("🥰", "ハートの顔 大好き smiling face with hearts love"),
    (
        "😍",
        "ハートの目 目がハート smiling face with heart eyes love",
    ),
    ("🤩", "星の目 目が星 すごい star struck wow"),
    ("😘", "投げキス キス face blowing a kiss"),
    ("😋", "おいしい 舌を出す face savoring food yum delicious"),
    ("😛", "舌を出す あっかんべー face with tongue"),
    (
        "😜",
        "ウインクして舌を出す ふざける winking face with tongue",
    ),
    ("🤪", "おどけた顔 ふざける zany face crazy goofy"),
    ("😝", "目を閉じて舌を出す squinting face with tongue"),
    ("🤗", "ハグ 抱きしめる hugging face hug"),
    ("🤭", "口に手 くすくす face with hand over mouth giggle"),
    ("🤫", "しー 静かに 内緒 shushing face quiet secret"),
    ("🤔", "考える 考え中 うーん thinking face hmm"),
    ("🤐", "口にチャック 言わない zipper mouth face"),
    ("🤨", "眉を上げる 疑い face with raised eyebrow suspicious"),
    ("😐", "無表情 真顔 neutral face"),
    ("😑", "無表情 目を閉じる expressionless face"),
    ("😶", "口なし 言葉なし face without mouth silent"),
    ("😏", "にやにや にやけ smirking face smirk"),
    ("😒", "不満 白けた unamused face meh"),
    ("🙄", "目をぐるり あきれる face with rolling eyes"),
    ("😬", "しかめ面 気まずい grimacing face awkward"),
    ("😌", "ほっと 安心 relieved face relief"),
    ("😔", "しょんぼり 落ち込む pensive face sad"),
    ("😪", "眠い 鼻ちょうちん sleepy face"),
    ("😴", "寝る 眠る 睡眠 sleeping face zzz"),
    ("😷", "マスク 風邪 face with medical mask sick"),
    ("🤒", "熱 体温計 病気 face with thermometer sick"),
    ("🤕", "けが 包帯 face with head bandage hurt"),
    ("🤢", "吐き気 気持ち悪い nauseated face sick"),
    ("🥵", "暑い 熱い 汗 hot face"),
    ("🥶", "寒い 冷たい 凍える cold face freezing"),
    ("😵", "目を回す くらくら face with crossed out eyes dizzy"),
    ("🤯", "頭が爆発 衝撃 exploding head mind blown"),
    ("🥳", "パーティー お祝い partying face party celebrate"),
    (
        "😎",
        "サングラス かっこいい smiling face with sunglasses cool",
    ),
    ("🤓", "オタク メガネ nerd face geek"),
    ("🧐", "片眼鏡 じっくり見る face with monocle"),
    ("😕", "困惑 戸惑い confused face"),
    ("😟", "心配 不安 worried face"),
    ("🙁", "少し悲しい しかめ顔 slightly frowning face sad"),
    ("😮", "驚き 口を開ける face with open mouth surprised wow"),
    ("😯", "びっくり 静かな驚き hushed face surprised"),
    ("😲", "驚き 仰天 astonished face shocked"),
    ("😳", "赤面 照れ 恥ずかしい flushed face embarrassed"),
    ("🥺", "お願い うるうる 懇願 pleading face puppy eyes"),
    ("😢", "泣き顔 涙 悲しい crying face sad tear"),
    ("😭", "大泣き 号泣 涙 loudly crying face sob"),
    ("😱", "恐怖 叫び ムンク face screaming in fear scream shock"),
    ("😖", "混乱 困った confounded face"),
    ("😣", "我慢 がんばる persevering face"),
    ("😞", "がっかり 落胆 disappointed face"),
    ("😓", "冷や汗 汗 downcast face with sweat"),
    ("😩", "疲れた うんざり weary face tired"),
    ("😫", "疲れ果てた へとへと tired face exhausted"),
    ("😤", "鼻息 勝ち誇る むっ face with steam from nose triumph"),
    ("😡", "激怒 怒り ふくれっ面 enraged face pouting angry rage"),
    ("😠", "怒り 怒った顔 angry face mad"),
    (
        "🤬",
        "罵る ののしる 怒り face with symbols on mouth swearing cursing",
    ),
    ("😈", "悪魔 にやり smiling face with horns devil evil"),
    ("💀", "ドクロ 骸骨 死 skull dead"),
    ("🤡", "ピエロ 道化 clown face"),
    ("👻", "おばけ 幽霊 ghost"),
    ("👽", "宇宙人 エイリアン alien"),
    ("🤖", "ロボット robot bot"),
    ("😺", "猫 ねこ 笑う猫 grinning cat smile"),
    ("😸", "猫 ねこ にやり猫 grinning cat with smiling eyes"),
    ("😹", "猫 ねこ うれし泣き猫 cat with tears of joy"),
    (
        "😻",
        "猫 ねこ ハートの目の猫 smiling cat with heart eyes love",
    ),
    ("👎", "よくないね ダメ 親指下 反対 thumbs down dislike no"),
    ("👌", "OK オーケー 丸 ok hand"),
    ("✌️", "ピース ブイ victory hand peace"),
    ("🤞", "幸運を 指を交差 crossed fingers luck"),
    ("🤟", "愛してる ラブ love you gesture"),
    ("🤘", "ロック メロイック sign of the horns rock"),
    ("🤙", "電話して シャカ call me hand"),
    ("👈", "左 指さし backhand index pointing left"),
    ("👉", "右 指さし backhand index pointing right"),
    ("👆", "上 指さし backhand index pointing up"),
    ("👇", "下 指さし backhand index pointing down"),
    ("☝️", "人差し指 上 一 index pointing up"),
    ("✋", "手のひら 挙手 ストップ raised hand stop high five"),
    ("🤚", "手の甲 raised back of hand"),
    ("🖐️", "パー 指を広げた手 hand with fingers splayed"),
    ("🖖", "バルカンサリュート vulcan salute"),
    (
        "👋",
        "手を振る バイバイ こんにちは waving hand wave hello bye",
    ),
    ("👏", "拍手 パチパチ clapping hands clap applause"),
    ("🙌", "ばんざい 万歳 両手を上げる raising hands hooray"),
    ("👐", "両手を広げる open hands"),
    ("🤲", "両手のひら お椀 palms up together"),
    ("🤝", "握手 よろしく handshake deal agree"),
    ("✊", "グー こぶし raised fist"),
    ("👊", "パンチ グータッチ oncoming fist punch bump"),
    ("🤛", "左こぶし left facing fist bump"),
    ("🤜", "右こぶし right facing fist bump"),
    ("💪", "力こぶ 筋肉 がんばる flexed biceps strong muscle"),
    ("✍️", "書く メモ writing hand write"),
    ("🙆", "OK 丸 腕で丸 person gesturing ok"),
    (
        "🙇",
        "お辞儀 謝る ごめんなさい 土下座 person bowing sorry thanks",
    ),
    ("🧡", "ハート オレンジ orange heart love"),
    ("💛", "ハート 黄色 yellow heart love"),
    ("💚", "ハート 緑 green heart love"),
    ("💙", "ハート 青 blue heart love"),
    ("💜", "ハート 紫 purple heart love"),
    ("🖤", "ハート 黒 black heart love"),
    ("🤍", "ハート 白 white heart love"),
    ("🤎", "ハート 茶色 brown heart love"),
    ("💔", "ハート 失恋 割れたハート broken heart"),
    ("❣️", "ハート びっくりマーク heart exclamation"),
    ("💕", "ハート 2つのハート two hearts love"),
    ("💞", "ハート 回るハート revolving hearts love"),
    ("💓", "ハート ドキドキ 鼓動 beating heart love"),
    ("💗", "ハート 大きくなるハート growing heart love"),
    ("💖", "ハート キラキラ sparkling heart love"),
    ("💘", "ハート 矢 キューピッド heart with arrow love"),
    ("💝", "ハート リボン プレゼント heart with ribbon gift love"),
    ("✔️", "チェック 完了 check mark done"),
    ("☑️", "チェックボックス 完了 check box with check done"),
    ("❌", "バツ 罰 ダメ 間違い cross mark no wrong"),
    ("❎", "バツ ボタン cross mark button no"),
    ("⭕", "丸 正解 マル hollow red circle ok yes"),
    ("❗", "びっくりマーク 感嘆符 注意 exclamation mark"),
    ("❓", "はてな 疑問符 質問 question mark"),
    ("‼️", "びっくりマーク 2つ double exclamation mark"),
    ("⁉️", "びっくりはてな exclamation question mark"),
    ("⚠️", "注意 警告 warning caution"),
    ("🚫", "禁止 だめ prohibited forbidden no"),
    ("⛔", "進入禁止 止まれ no entry stop"),
    ("💤", "眠い 寝る zzz sleep"),
    ("💢", "怒り ムカッ anger symbol angry"),
    ("💥", "衝突 爆発 ドカン collision boom"),
    ("💦", "汗 しずく 水 sweat droplets"),
    ("💨", "ダッシュ 速い 風 dashing away fast"),
    ("💫", "くらくら 目が回る dizzy"),
    ("💬", "吹き出し 会話 コメント speech balloon comment chat"),
    ("💭", "考え中 考えの吹き出し thought balloon think"),
    ("✨", "キラキラ 輝き sparkles shiny new"),
    ("⭐", "星 スター star"),
    ("🌟", "光る星 キラキラ星 glowing star"),
    ("⚡", "雷 電気 稲妻 high voltage lightning zap"),
    ("🆗", "OK オーケー ok button"),
    ("🆕", "新しい NEW new button"),
    ("🆙", "アップ UP up button"),
    ("🔝", "トップ TOP top arrow"),
    ("🔴", "赤丸 赤 red circle"),
    ("🟢", "緑丸 緑 green circle"),
    ("🎊", "くす玉 お祝い confetti ball celebrate"),
    ("🎈", "風船 balloon party"),
    ("🎁", "プレゼント 贈り物 ギフト wrapped gift present"),
    ("🏆", "トロフィー 優勝 trophy win"),
    ("🥇", "金メダル 1位 一位 1st place medal gold first"),
    ("🎯", "的 ダーツ 命中 目標 direct hit target bullseye goal"),
    ("🚀", "ロケット 打ち上げ rocket launch ship"),
    ("💡", "電球 アイデア ひらめき light bulb idea"),
    ("📌", "画びょう ピン 固定 pushpin pin"),
    ("📎", "クリップ ゼムクリップ 添付 paperclip attach"),
    ("📝", "メモ ノート 書く memo note write"),
    ("📅", "カレンダー 予定 日付 calendar date schedule"),
    ("⏰", "目覚まし時計 アラーム 時間 alarm clock time"),
    ("⌛", "砂時計 待つ 時間 hourglass done wait time"),
    ("🔔", "ベル 通知 鐘 bell notification"),
    ("🔑", "鍵 キー key"),
    ("🔒", "鍵 錠 ロック locked lock"),
    ("💰", "お金 金 袋 money bag"),
    ("📈", "上昇 グラフ 増加 chart increasing up growth"),
    ("📉", "下降 グラフ 減少 chart decreasing down"),
    ("🛠️", "工具 道具 修理 hammer and wrench tools fix"),
    ("⚙️", "歯車 設定 gear settings"),
    ("🧠", "脳 頭 考える brain smart"),
    ("👑", "王冠 王様 crown king"),
    ("💎", "宝石 ダイヤ gem stone diamond"),
    ("📣", "メガホン 応援 お知らせ megaphone announce cheer"),
    ("🍀", "四つ葉 クローバー 幸運 four leaf clover luck"),
    ("🌈", "虹 rainbow"),
    ("☀️", "太陽 晴れ sun sunny"),
    ("🌙", "月 三日月 夜 crescent moon night"),
    ("☕", "コーヒー 喫茶 休憩 hot beverage coffee tea break"),
    ("🍵", "お茶 緑茶 湯のみ teacup without handle tea"),
    ("🍺", "ビール 乾杯 beer mug"),
    ("🍻", "乾杯 ビール clinking beer mugs cheers"),
    ("🍰", "ケーキ ショートケーキ shortcake cake"),
    ("🍣", "寿司 すし sushi"),
    ("🍜", "ラーメン 麺 steaming bowl ramen noodles"),
    ("🍙", "おにぎり おむすび rice ball onigiri"),
    ("🍎", "りんご リンゴ 赤 red apple"),
    ("🍓", "いちご イチゴ strawberry"),
    ("🐶", "犬 いぬ 子犬 dog face puppy"),
    ("🐱", "猫 ねこ 子猫 cat face kitten"),
    ("🐼", "パンダ panda"),
    ("🐧", "ペンギン penguin"),
    ("🐸", "カエル かえる frog"),
    ("🐢", "カメ かめ 亀 turtle slow"),
    ("🦄", "ユニコーン unicorn"),
    ("🐝", "ハチ はち 蜂 ミツバチ honeybee bee"),
    ("🌸", "桜 さくら 花 cherry blossom flower"),
    ("🌻", "ひまわり 向日葵 花 sunflower flower"),
];

pub const TOOL: &str = "react_to_message";
pub const TURN: &str = "（ユーザーの発言ではなく、リアクションの知らせです。リアクションから、返事が足りない・違っている・分かりにくいと読めるとき（👎 🤔 ❓ 😢 など）だけ、短く答えてください。喜び・お礼・了解のリアクション（👍 ❤️ 😁 🙏 など）には、文章もリアクションも返さず、何も書かずに終えてください。）";
const QUOTED: usize = 30;

pub fn note(reply: &str, emoji: &str) -> String {
    let line = reply.lines().next().unwrap_or_default();
    let mut said: String = line.chars().take(QUOTED).collect();
    if line.chars().count() > QUOTED {
        said.push('…');
    }
    format!("ユーザーが、あなたの返事「{said}」に {emoji} のリアクションを付けました。")
}

pub fn unknown(emoji: &str) -> String {
    format!(
        "{emoji} はリアクションの一覧にありません。使えるのは次の絵文字です: {}",
        all().join(" ")
    )
}

pub fn count() -> usize {
    GROUPS.iter().map(|(_, list)| list.len()).sum()
}

pub fn is_reaction(emoji: &str) -> bool {
    GROUPS.iter().any(|(_, list)| list.contains(&emoji))
}

pub fn all() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, list) in GROUPS {
        for emoji in *list {
            if !out.contains(emoji) {
                out.push(emoji);
            }
        }
    }
    out
}

pub fn name(emoji: &str) -> Option<&'static str> {
    NAMES
        .iter()
        .find(|(e, _)| *e == emoji)
        .map(|(_, words)| *words)
}

pub fn search(query: &str) -> Vec<&'static str> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|word| crate::glyph::katakana(&word.to_lowercase()))
        .collect();
    if words.is_empty() {
        return all();
    }
    let mut found: Vec<(bool, &'static str)> = Vec::new();
    for (group, list) in GROUPS {
        for emoji in *list {
            if found.iter().any(|(_, e)| e == emoji) {
                continue;
            }
            let text = crate::glyph::katakana(&format!(
                "{} {group} {}",
                name(emoji).unwrap_or_default().to_lowercase(),
                malakt_words::tell(group).to_lowercase()
            ));
            let starts_a_token = |word: &String| {
                text.split_whitespace()
                    .any(|token| token.starts_with(word.as_str()))
            };
            let found_in_text = |word: &String| {
                if word.is_ascii() {
                    starts_a_token(word)
                } else {
                    text.contains(word.as_str())
                }
            };
            if !words.iter().all(found_in_text) {
                continue;
            }
            let starts = words.iter().all(starts_a_token);
            found.push((!starts, emoji));
        }
    }
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().map(|(_, emoji)| emoji).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_two_hundred_reactions_without_repeats() {
        let all = all();
        assert_eq!(all.len(), count(), "同じ絵文字が 2 を見たしかも");
        assert!((180..=220).contains(&all.len()), "{}", all.len());
        assert!(is_reaction("👍"));
        assert!(!is_reaction("a"));
    }
    #[test]
    fn every_reaction_has_a_name() {
        for emoji in all() {
            assert!(name(emoji).is_some(), "{emoji}");
        }
        assert_eq!(NAMES.len(), count());
    }

    #[test]
    fn finds_reactions_by_japanese_and_english_names() {
        assert_eq!(search(""), all());
        assert_eq!(search("  "), all());
        let word = |emoji: &str, at: usize| {
            name(emoji)
                .and_then(|words| words.split_whitespace().nth(at))
                .unwrap_or_default()
                .to_owned()
        };
        let hiragana = word("🐱", 1);
        let katakana = crate::glyph::katakana(&hiragana);
        assert_ne!(hiragana, katakana);
        let cats = ["😺", "😸", "😹", "😻", "🐱"];
        for query in [
            "猫".to_owned(),
            hiragana,
            katakana,
            "cat".into(),
            "CAT".into(),
        ] {
            let found = search(&query);
            for cat in cats {
                assert!(found.contains(&cat), "{query}: {found:?}");
            }
            assert!(!found.contains(&"🐶"), "{query}: {found:?}");
            assert!(!found.contains(&"🔔"), "{query}: {found:?}");
        }
        assert_eq!(search("thumbs up"), ["👍"]);
        assert_eq!(search(&word("👍", 0)), ["👍"]);
        let hearts = search(&word("❤️", 0));
        assert!(
            hearts.contains(&"❤️") && hearts.contains(&"💔"),
            "{hearts:?}"
        );
        assert!(search("泣").contains(&"😭"));
        assert_eq!(search("up")[0], "👍");
        assert!(search("q7xk2mvp").is_empty());
    }

    #[test]
    fn in_english_reactions_are_found_by_japanese_and_by_the_english_group() {
        for query in ["猫", "ねこ", "cat", "ハート", "泣"] {
            let found = malakt_words::within(malakt_words::Lang::En, || search(query));
            assert_eq!(found, search(query), "{query}");
        }
        for (group, list) in GROUPS {
            malakt_words::within(malakt_words::Lang::En, || {
                let title = malakt_words::tell(group);
                assert!(title.is_ascii(), "{title}");
                let found = search(title);
                assert!(list.iter().all(|emoji| found.contains(emoji)), "{title}");
            });
        }
    }

    #[test]
    fn every_reaction_has_japanese_and_english_search_words() {
        for (emoji, words) in NAMES {
            let english = |word: &str| word.bytes().any(|b| b.is_ascii_lowercase());
            assert!(words.split(' ').any(english), "{emoji}");
            assert!(words.split(' ').any(|word| !word.is_ascii()), "{emoji}");
        }
    }

    #[test]
    fn a_reply_is_cut_with_an_ellipsis_only_past_thirty_characters() {
        let text = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。";
        let thirty: String = text.chars().take(30).collect();
        assert!(note(&thirty, "👍").contains(&format!("「{thirty}」")));
        let longer: String = text.chars().take(31).collect();
        assert!(note(&longer, "👍").contains(&format!("「{thirty}…」")));
    }
}
