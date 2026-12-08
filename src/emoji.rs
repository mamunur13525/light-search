#[derive(Debug, Clone)]
pub struct EmojiEntry {
    pub glyph: &'static str,
    pub name: &'static str,
    pub keywords: &'static str,
}

const EMOJIS: &[EmojiEntry] = &[
    EmojiEntry { glyph: "😀", name: "Grinning Face", keywords: "smile happy grin face" },
    EmojiEntry { glyph: "😃", name: "Smiling Face", keywords: "happy joy smile" },
    EmojiEntry { glyph: "😄", name: "Laughing Smile", keywords: "happy laugh smile" },
    EmojiEntry { glyph: "😁", name: "Beaming Face", keywords: "grin smile teeth" },
    EmojiEntry { glyph: "😂", name: "Tears of Joy", keywords: "laugh cry lol haha" },
    EmojiEntry { glyph: "🤣", name: "Rolling Laughing", keywords: "rofl lmao laugh" },
    EmojiEntry { glyph: "😊", name: "Blushing Smile", keywords: "smile warm happy cute" },
    EmojiEntry { glyph: "😇", name: "Angel Halo", keywords: "innocent angel good" },
    EmojiEntry { glyph: "😉", name: "Wink", keywords: "wink flirt" },
    EmojiEntry { glyph: "😍", name: "Heart Eyes", keywords: "love crush heart eyes" },
    EmojiEntry { glyph: "🥰", name: "Smiling Hearts", keywords: "love adore affectionate" },
    EmojiEntry { glyph: "😘", name: "Blowing Kiss", keywords: "kiss love" },
    EmojiEntry { glyph: "😋", name: "Yum Face", keywords: "food delicious tasty" },
    EmojiEntry { glyph: "😎", name: "Sunglasses Cool", keywords: "cool sunglasses chill" },
    EmojiEntry { glyph: "🤩", name: "Star Struck", keywords: "wow amazed star" },
    EmojiEntry { glyph: "🥳", name: "Party Face", keywords: "party celebrate birthday" },
    EmojiEntry { glyph: "🤔", name: "Thinking Face", keywords: "think hmm idea wonder" },
    EmojiEntry { glyph: "🤨", name: "Raised Eyebrow", keywords: "skeptic doubt sus" },
    EmojiEntry { glyph: "😐", name: "Neutral Face", keywords: "meh blank" },
    EmojiEntry { glyph: "🙄", name: "Eye Roll", keywords: "eyeroll annoyed" },
    EmojiEntry { glyph: "😴", name: "Sleeping", keywords: "sleep tired zzz" },
    EmojiEntry { glyph: "🤯", name: "Mind Blown", keywords: "mindblown shocked boom" },
    EmojiEntry { glyph: "😱", name: "Screaming Fear", keywords: "omg shocked scared" },
    EmojiEntry { glyph: "😢", name: "Crying Face", keywords: "sad tear cry" },
    EmojiEntry { glyph: "😭", name: "Loudly Crying", keywords: "sob sad cry" },
    EmojiEntry { glyph: "😠", name: "Angry Face", keywords: "mad angry" },
    EmojiEntry { glyph: "😡", name: "Rage Face", keywords: "furious angry red" },
    EmojiEntry { glyph: "👍", name: "Thumbs Up", keywords: "yes ok approve like good" },
    EmojiEntry { glyph: "👎", name: "Thumbs Down", keywords: "no dislike bad" },
    EmojiEntry { glyph: "👏", name: "Clapping Hands", keywords: "clap bravo applause" },
    EmojiEntry { glyph: "🙌", name: "Raising Hands", keywords: "hooray celebrate yay" },
    EmojiEntry { glyph: "🙏", name: "Folded Hands", keywords: "please pray thank you thanks" },
    EmojiEntry { glyph: "🤝", name: "Handshake", keywords: "deal agree partner" },
    EmojiEntry { glyph: "👋", name: "Waving Hand", keywords: "hello hi bye wave" },
    EmojiEntry { glyph: "💪", name: "Flexed Biceps", keywords: "strong muscle gym power" },
    EmojiEntry { glyph: "👀", name: "Eyes", keywords: "look watch see eyes" },
    EmojiEntry { glyph: "🧠", name: "Brain", keywords: "smart mind think ai" },
    EmojiEntry { glyph: "❤️", name: "Red Heart", keywords: "love heart like" },
    EmojiEntry { glyph: "🧡", name: "Orange Heart", keywords: "love heart orange" },
    EmojiEntry { glyph: "💛", name: "Yellow Heart", keywords: "love heart yellow" },
    EmojiEntry { glyph: "💚", name: "Green Heart", keywords: "love heart green" },
    EmojiEntry { glyph: "💙", name: "Blue Heart", keywords: "love heart blue" },
    EmojiEntry { glyph: "💜", name: "Purple Heart", keywords: "love heart purple" },
    EmojiEntry { glyph: "💔", name: "Broken Heart", keywords: "sad heartbreak" },
    EmojiEntry { glyph: "💯", name: "Hundred Points", keywords: "100 perfect score" },
    EmojiEntry { glyph: "🔥", name: "Fire", keywords: "fire hot lit flame" },
    EmojiEntry { glyph: "✨", name: "Sparkles", keywords: "sparkle magic clean shiny" },
    EmojiEntry { glyph: "⭐", name: "Star", keywords: "star favorite" },
    EmojiEntry { glyph: "🌟", name: "Glowing Star", keywords: "star shine" },
    EmojiEntry { glyph: "⚡", name: "Lightning Bolt", keywords: "fast zap power energy" },
    EmojiEntry { glyph: "💥", name: "Collision Boom", keywords: "boom crash bang" },
    EmojiEntry { glyph: "🎉", name: "Party Popper", keywords: "party congrats celebrate" },
    EmojiEntry { glyph: "🎊", name: "Confetti Ball", keywords: "celebrate party" },
    EmojiEntry { glyph: "🏆", name: "Trophy", keywords: "win award champion" },
    EmojiEntry { glyph: "🥇", name: "Gold Medal", keywords: "first win medal" },
    EmojiEntry { glyph: "🚀", name: "Rocket", keywords: "launch ship deploy fast space" },
    EmojiEntry { glyph: "✈️", name: "Airplane", keywords: "flight plane travel" },
    EmojiEntry { glyph: "🚗", name: "Car", keywords: "drive auto car" },
    EmojiEntry { glyph: "🏠", name: "House", keywords: "home house" },
    EmojiEntry { glyph: "🌍", name: "Earth Globe", keywords: "world earth global web" },
    EmojiEntry { glyph: "☀️", name: "Sun", keywords: "sunny weather bright" },
    EmojiEntry { glyph: "🌙", name: "Crescent Moon", keywords: "night dark moon" },
    EmojiEntry { glyph: "☁️", name: "Cloud", keywords: "weather cloud" },
    EmojiEntry { glyph: "🌧️", name: "Rain Cloud", keywords: "rain weather" },
    EmojiEntry { glyph: "❄️", name: "Snowflake", keywords: "snow cold winter" },
    EmojiEntry { glyph: "🌈", name: "Rainbow", keywords: "color rainbow" },
    EmojiEntry { glyph: "☕", name: "Coffee", keywords: "coffee tea mug cafe" },
    EmojiEntry { glyph: "🍕", name: "Pizza", keywords: "food pizza" },
    EmojiEntry { glyph: "🍔", name: "Burger", keywords: "food burger" },
    EmojiEntry { glyph: "🍎", name: "Red Apple", keywords: "fruit apple" },
    EmojiEntry { glyph: "🍺", name: "Beer Mug", keywords: "drink beer cheers" },
    EmojiEntry { glyph: "🎵", name: "Musical Note", keywords: "music song audio" },
    EmojiEntry { glyph: "🎧", name: "Headphones", keywords: "music listen audio" },
    EmojiEntry { glyph: "🎮", name: "Game Controller", keywords: "game play gaming" },
    EmojiEntry { glyph: "💻", name: "Laptop", keywords: "computer code dev pc" },
    EmojiEntry { glyph: "🖥️", name: "Desktop Computer", keywords: "pc monitor screen" },
    EmojiEntry { glyph: "⌨️", name: "Keyboard", keywords: "type shortcut keys" },
    EmojiEntry { glyph: "📱", name: "Smartphone", keywords: "phone mobile" },
    EmojiEntry { glyph: "🐧", name: "Penguin", keywords: "linux tux arch cachyos" },
    EmojiEntry { glyph: "🦀", name: "Crab", keywords: "rust ferris crab" },
    EmojiEntry { glyph: "🐛", name: "Bug", keywords: "bug debug error issue" },
    EmojiEntry { glyph: "🔧", name: "Wrench", keywords: "tool fix settings" },
    EmojiEntry { glyph: "⚙️", name: "Gear", keywords: "settings config gear" },
    EmojiEntry { glyph: "🔒", name: "Locked", keywords: "lock security private password" },
    EmojiEntry { glyph: "🔓", name: "Unlocked", keywords: "unlock open" },
    EmojiEntry { glyph: "🔑", name: "Key", keywords: "key password auth" },
    EmojiEntry { glyph: "🔍", name: "Magnifying Glass", keywords: "search find spotlight" },
    EmojiEntry { glyph: "📁", name: "File Folder", keywords: "folder directory files" },
    EmojiEntry { glyph: "📄", name: "Document", keywords: "file page doc" },
    EmojiEntry { glyph: "📝", name: "Memo", keywords: "note write edit" },
    EmojiEntry { glyph: "📌", name: "Pushpin", keywords: "pin bookmark" },
    EmojiEntry { glyph: "📅", name: "Calendar", keywords: "date schedule event" },
    EmojiEntry { glyph: "🕒", name: "Clock", keywords: "time clock watch" },
    EmojiEntry { glyph: "📧", name: "Email", keywords: "mail email message" },
    EmojiEntry { glyph: "🔔", name: "Bell", keywords: "alert notify notification" },
    EmojiEntry { glyph: "💡", name: "Light Bulb", keywords: "idea tip light" },
    EmojiEntry { glyph: "🗑️", name: "Wastebasket", keywords: "trash delete bin" },
    EmojiEntry { glyph: "✅", name: "Check Mark", keywords: "done yes ok check pass" },
    EmojiEntry { glyph: "❌", name: "Cross Mark", keywords: "no error cancel wrong fail" },
    EmojiEntry { glyph: "⚠️", name: "Warning", keywords: "warn alert caution" },
    EmojiEntry { glyph: "ℹ️", name: "Information", keywords: "info help about" },
    EmojiEntry { glyph: "➡️", name: "Right Arrow", keywords: "arrow right next" },
    EmojiEntry { glyph: "⬅️", name: "Left Arrow", keywords: "arrow left back" },
    EmojiEntry { glyph: "⬆️", name: "Up Arrow", keywords: "arrow up" },
    EmojiEntry { glyph: "⬇️", name: "Down Arrow", keywords: "arrow down" },
    EmojiEntry { glyph: "🔁", name: "Repeat", keywords: "loop refresh sync" },
];

pub fn search_emojis(query: &str, limit: usize) -> Vec<&'static EmojiEntry> {
    let raw = query.trim().to_lowercase();
    let clean = raw
        .strip_prefix("emoji ")
        .or_else(|| raw.strip_prefix(':'))
        .unwrap_or(&raw)
        .trim_end_matches(':')
        .trim();

    if clean.is_empty() {
        if raw.starts_with(':') || raw.starts_with("emoji") {
            return EMOJIS.iter().take(limit).collect();
        }
        return Vec::new();
    }

    let mut exact = Vec::new();
    let mut partial = Vec::new();

    for entry in EMOJIS {
        let name_low = entry.name.to_lowercase();
        if name_low == clean || entry.keywords.split_whitespace().any(|k| k == clean) {
            exact.push(entry);
        } else if name_low.contains(clean) || entry.keywords.contains(clean) {
            partial.push(entry);
        }
    }

    exact.extend(partial);
    exact.into_iter().take(limit).collect()
}
