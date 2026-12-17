use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// Truthiness kiểu Python (None/0/"" /[]/{} là false).
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(true, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// int(v) kiểu Python nhưng lỗi -> 0.
pub fn as_int(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().map_or(0, |f| f as i64)),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        _ => 0,
    }
}

pub fn value_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// str(m.get(key) or "")
pub fn sv(m: &Value, key: &str) -> String {
    m.get(key)
        .filter(|v| truthy(v))
        .map(value_str)
        .unwrap_or_default()
}

pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Phần tử đầu tiên không rỗng (hoặc "" nếu không có).
pub fn first_non_empty<'a>(parts: &[&'a str]) -> &'a str {
    parts.iter().copied().find(|p| !p.is_empty()).unwrap_or("")
}

/// Từ khóa nhận biết video Genshin Impact (hashtag/tiêu đề). So khớp không phân biệt hoa thường.
const GENSHIN_KEYS: &[&str] = &[
    "原神", "genshin", "mihoyo", "米哈游", "hoyoverse", "hoyo", "paimon", "提瓦特", "teyvat",
    "蒙德", "璃月", "稻妻", "须弥", "枫丹", "纳塔", "至冬", "空荧", "旅行者", "派蒙",
    "钟离", "雷电将军", "枫原万叶", "万叶", "胡桃", "甘雨", "宵宫", "神里绫华", "神里绫人", "纳西妲",
    "那维莱特", "芙宁娜", "八重神子", "温迪", "魈", "刻晴", "散兵", "流浪者", "迪卢克", "莫娜",
    "夜兰", "阿贝多", "提纳里", "赛诺", "妮露", "林尼", "莱欧斯利", "玛薇卡", "希诺宁", "玛拉妮",
    "基尼奇", "卡齐娜", "恰斯卡", "伊法", "艾梅莉埃", "珊瑚宫心海", "荒泷一斗", "久岐忍", "五郎",
    "达达利亚", "公子", "优菈", "凯亚", "安柏", "诺艾尔", "香菱", "行秋", "重云", "凝光", "北斗",
    "迪奥娜", "罗莎莉亚", "班尼特", "菲谢尔", "砂糖", "云堇", "申鹤", "白术", "闲云", "辛焱",
    "多莉", "柯莱", "迪希雅", "卡维", "艾尔海森", "珐露珊", "瑶瑶", "坎蒂丝", "莱依拉", "鹿野院平藏",
    "奥兹", "夏洛蒂", "夏沃蕾", "娜维娅", "克洛琳德", "阿蕾奇诺", "千织", "嘉明", "闲云",
];

/// Honkai: Star Rail (tên game + tên nhân vật ít bị trùng nghĩa).
const HSR_KEYS: &[&str] = &[
    "崩坏星穹铁道", "星穹铁道", "崩铁", "星铁", "star rail", "starrail", "#hsr", "流萤", "知更鸟", "阮梅",
    "黑天鹅", "卡芙卡", "银狼", "三月七", "丹恒", "姬子", "开拓者", "飞霄", "遐蝶", "阿格莱雅", "缇宝",
    "风堇", "昔涟", "白厄", "万敌", "刻律德菈", "海瑟音", "赛飞儿", "藿藿", "符玄", "镜流", "景元",
];

/// Zenless Zone Zero.
const ZZZ_KEYS: &[&str] = &[
    "绝区零", "zenless", "#zzz", "星见雅", "艾莲", "朱鸢", "仪玄", "叶瞬光", "安比", "妮可", "猫又",
    "耀嘉音", "伊芙琳", "薇薇安", "柏妮思", "绳匠",
];

/// Thư mục Drive cho từng game (Genshin giữ 'sandrone' như cũ).
pub const GAME_FOLDERS: [&str; 3] = ["sandrone", "hsr", "zzz"];

/// Video thuộc game nào -> chỉ số trong GAME_FOLDERS; None = không nhận ra.
/// Ưu tiên tên game ghi rõ, sau đó tên nhân vật, cuối cùng mới tới tag chung (hoyo, mihoyo -> Genshin như cũ).
pub fn detect_game(text: &str) -> Option<usize> {
    let low = text.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| low.contains(*k));
    if has(&["绝区零", "zenless", "#zzz"]) {
        Some(2)
    } else if has(&["星穹铁道", "崩铁", "星铁", "star rail", "starrail", "#hsr"]) {
        Some(1)
    } else if has(&["原神", "genshin"]) {
        Some(0)
    } else if has(ZZZ_KEYS) {
        Some(2)
    } else if has(HSR_KEYS) {
        Some(1)
    } else if has(GENSHIN_KEYS) {
        Some(0)
    } else {
        None
    }
}
