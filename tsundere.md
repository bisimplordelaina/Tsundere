# tsundere

Kiểm tra video MỚI NHẤT của từng tài khoản Douyin qua Lightpanda (CDP/websocket), xuất bảng HTML,
đẩy lên Google Drive và tải video mới.

    cargo build --release
    ./target/release/tsundere link_unique.txt --lp-path ./lightpanda --workers 3 --sort time
    ./target/release/tsundere-tai LINK_VIDEO --no-pause      # tải 1 video về in/

Drive: cần `token.json` (định dạng authorized_user của Google, có refresh_token) cạnh chỗ chạy.
Bản Rust không tự mở trình duyệt xin quyền lần đầu.

Cấu trúc: `src/baka_noi_mang.rs` (client CDP), `thu_gom_tsundere.rs` (bắt phản hồi API), `doc_giup_chu_khong_thich.rs` (đọc danh sách, JSON, trang cá nhân),
`viet_ra_cho_cau_thoi.rs` (bảng HTML), `drive_dau_phai_vi_cau.rs` (Drive REST), `tai_ho_dung_hieu_lam.rs` (tải video), `lam_het_roi_do_ngoc.rs` (quét + tải video mới), `main.rs` (CLI).
`ci/tsundere_trigger.gs` là Google Apps Script (JavaScript, chạy trên Google) nên giữ nguyên.

## link_unique là SECRET

`link_unique.txt` (danh sách link tài khoản) **không được commit** (đã nằm trong `.gitignore`).
- Chạy local: tự tạo `link_unique.txt` cạnh chỗ chạy.
- GitHub Actions: vào *Settings → Secrets and variables → Actions → New repository secret*,
  tên `LINK_UNIQUE`, dán toàn bộ nội dung file (mỗi link một dòng). Workflow sẽ tự ghi ra `link_unique.txt` khi chạy.
