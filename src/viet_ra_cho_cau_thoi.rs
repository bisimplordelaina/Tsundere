//! Ghi bảng kết quả HTML (bấm "Sao chép" cạnh tên tác giả).
use crate::model_chu_ai_them::*;
use crate::do_vo_dung_util::first_non_empty;
use chrono::Local;
use std::collections::HashMap;
use std::path::Path;

const HTML_TEMPLATE: &str = include_str!("template.html");
const NO_RANK: usize = 1_000_000_000;

/// Giống html.escape(s, quote=True) của Python.
pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// 1234567 -> "1,234,567"
fn thousands(n: i64) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Số -> chuỗi, hoặc "-" khi không có.
fn or_dash<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "-".to_string(), |x| x.to_string())
}

struct HtmlRow {
    rank: usize,
    idx: usize,
    name: String,
    posted: String,
    time_rank: Option<usize>,
    like_rank: Option<usize>,
    likes: i64,
    author: String,
}

fn render_row(n: usize, r: &HtmlRow) -> String {
    let rank = or_dash((r.rank < NO_RANK).then_some(r.rank));
    let likes = if r.likes >= 0 { thousands(r.likes) } else { "-".to_string() };
    let author = if r.author.is_empty() { "-" } else { r.author.as_str() };
    format!(
        "<tr><td>{}</td><td><input class=\"nm\" readonly value=\"{}\"><button class=\"cp\" type=\"button\">Sao chép</button></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
        n + 1,
        html_escape(&r.name),
        html_escape(author),
        rank,
        or_dash(r.time_rank),
        likes,
        or_dash(r.like_rank),
        html_escape(&r.posted)
    )
}

fn write_html(path: &Path, rows: &[HtmlRow]) -> std::io::Result<()> {
    let body = rows
        .iter()
        .enumerate()
        .map(|(n, r)| render_row(n, r))
        .collect::<Vec<_>>()
        .join("\n");
    let page = HTML_TEMPLATE
        .replace("__TIME__", &Local::now().format("%d/%m/%Y %H:%M:%S").to_string())
        .replace("__COUNT__", &rows.len().to_string())
        .replace("__ROWS__", &body);
    std::fs::write(path, page)
}

/// Danh sách đã xếp -> bảng hạng (1 = đầu danh sách).
fn rank_map(order: &[(usize, &Row)]) -> HashMap<usize, usize> {
    order.iter().enumerate().map(|(n, (i, _))| (*i, n + 1)).collect()
}

fn posted_text(r: &Row, now_ts: f64) -> String {
    if r.status == ST_OK && r.latest_ts > 0 {
        format!("đăng {} ({})", fmt_dt(r.latest_ts), fmt_ago(now_ts - r.latest_ts as f64))
    } else if r.status.is_empty() {
        "không có giờ đăng".to_string()
    } else {
        format!("không có giờ đăng ({})", r.status)
    }
}

/// Ghi file HTML (cùng tên, đuôi .html). `sort`: default | time | likes | both.
pub fn write_report(path: &Path, items: &[(usize, &Entry, Option<&Row>)], now_ts: f64, sort: &str) -> std::io::Result<()> {
    let ok_items: Vec<(usize, &Row)> = items
        .iter()
        .filter_map(|(i, _e, r)| r.filter(|r| r.status == ST_OK && r.latest_ts > 0).map(|r| (*i, r)))
        .collect();

    // hạng theo giờ đăng (1 = mới đăng nhất) và hạng theo tim (1 = nhiều tim nhất; không có số tim -> không xếp)
    let mut t_order = ok_items.clone();
    t_order.sort_by_key(|&(i, r)| (-r.latest_ts, i));
    let time_rank = rank_map(&t_order);

    let mut l_order: Vec<(usize, &Row)> = ok_items.iter().filter(|x| x.1.likes >= 0).cloned().collect();
    l_order.sort_by_key(|&(i, r)| (-r.likes, -r.latest_ts, i));
    let like_rank = rank_map(&l_order);

    let ranks: HashMap<usize, usize> = match sort {
        "likes" => like_rank.clone(),
        "both" => {
            // điểm = hạng giờ + hạng tim (thấp = tốt); thiếu tim -> hạng tim cuối bảng; bằng điểm -> bài mới hơn trước
            let worst = l_order.len() + 1;
            let score: HashMap<usize, usize> = ok_items
                .iter()
                .map(|(i, _)| (*i, time_rank[i] + like_rank.get(i).copied().unwrap_or(worst)))
                .collect();
            let mut order = ok_items.clone();
            order.sort_by_key(|&(i, _)| (score[&i], time_rank[&i]));
            rank_map(&order)
        }
        // "time" và "default" (bản Lightpanda luôn ở chế độ chỉ giờ đăng): xếp theo giờ đăng mới nhất
        _ => time_rank.clone(),
    };

    let mut rows: Vec<HtmlRow> = items
        .iter()
        .filter_map(|(i, e, r)| r.map(|r| (*i, *e, r)))
        .map(|(i, e, r)| {
            let name = if r.nickname.is_empty() { e.name.trim() } else { r.nickname.trim() };
            let author = first_non_empty(&[r.author.as_str(), r.nickname.as_str(), e.name.as_str()]).trim();
            HtmlRow {
                rank: ranks.get(&i).copied().unwrap_or(NO_RANK),
                idx: i,
                name: name.to_string(),
                posted: posted_text(r, now_ts),
                time_rank: time_rank.get(&i).copied(),
                like_rank: like_rank.get(&i).copied(),
                likes: r.likes,
                author: author.to_string(),
            }
        })
        .collect();
    rows.sort_by_key(|r| (r.rank, r.idx));
    write_html(&path.with_extension("html"), &rows)
}

pub fn save_report(entries: &[Entry], cache: &HashMap<String, Row>, path: &Path, sort: &str) {
    let items: Vec<(usize, &Entry, Option<&Row>)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (i + 1, e, cache.get(&e.url)))
        .collect();
    if let Err(e) = write_report(path, &items, now_epoch(), sort) {
        println!("  [!] Không ghi được {} ({}). Hãy đóng file rồi chạy lại.", path.display(), e);
    }
}
